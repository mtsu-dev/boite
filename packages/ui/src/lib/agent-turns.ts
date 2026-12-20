import { SvelteMap } from 'svelte/reactivity';
import { continuesRequest, queueOrder, wakeAnswer, type AgentStatus, type Message, type MessagePart, type Turn } from '@boite/contracts';
import { runSummary, type CompactionPart, type ToolPart } from './tool-groups';
import { userRunOf } from './user-run';
import { fill, strings } from './strings';
import { elapsed } from './format';
import { AgentsView } from './agents.svelte';
import type { Store } from './store.svelte';

/**
 * How a persistent agent's thread reads like a message app: a finished turn
 * shows its answer, its steps (the calls, the reasoning and the narration
 * between them) folded away, the count on the quiet line under the answer
 * ("2 min · 4 steps"), and a wake that had nothing for the user folds whole
 * to one "Checked: <what it checked>" line. Quiet wakes that follow one another
 * with nothing between them and the same reason fold to one line with their
 * count. A running turn stays open and live. A click on the count or the line
 * opens the turn as it ran, or the series to one line per wake.
 */

/** The id a fold row takes in the timeline: the prefix, then its turn. */
export const FOLD_PREFIX = 'fold:';

export interface TurnFold {
  turnId: string;
  /** `worked`: the steps above an answer. `quiet`: the whole of a wake that needed nothing. */
  kind: 'worked' | 'quiet';
  /** The calls the turn made. */
  steps: number;
  /** The same calls in words, "Read 1 file and ran 4 commands" (`runSummary`), never a bare count. */
  words: string;
  /** How long it ran, when both ends are known. */
  ms: number | null;
  /** What a quiet wake says it checked, after `[quiet]`; empty when it said nothing. */
  reason: string;
  open: boolean;
  /** Identical quiet wakes in a row folded to this one line: their turns in order. Its `turnId` is the series key, not a turn. */
  series?: { turnIds: string[]; lastAt: number };
}

/** The key a series of identical quiet wakes opens under, from its first turn. */
export const SERIES_PREFIX = 'quiet-series:';

/** Remember all members of an expanded series together. Paging can drop either end. */
const openedTurns = new SvelteMap<string, readonly string[]>();
type Opened = Pick<ReadonlySet<string>, 'has'>;

/** How long a turn worked, in the one duration style (`40s`, `3m 00s`, `1h 05m`), never under a second. */
export function workedTime(ms: number): string {
  return elapsed(Math.max(1000, ms));
}

/** The row's words: "Worked 3m 00s · Ran 4 commands", or "Checked: <reason> · Read 2 files", the work it did first. */
export function foldText(fold: TurnFold): string {
  const t = strings.chat.fold;
  const steps = fold.words ? [fold.words] : [];
  if (fold.series) {
    const count = String(fold.series.turnIds.length);
    return fold.reason ? fill(t.quietSeriesWith, { count, reason: fold.reason }) : fill(t.quietSeries, { count });
  }
  if (fold.kind === 'quiet') return [fold.reason ? fill(t.quietWith, { reason: fold.reason }) : t.quiet, ...steps].join(' · ');
  return [fold.ms === null ? t.workedBare : fill(t.worked, { time: workedTime(fold.ms) }), ...steps].join(' · ');
}

const settled = (turn: Pick<Turn, 'status'>) => turn.status === 'done' || turn.status === 'stopped' || turn.status === 'error';
const isStep = (part: MessagePart) => part.type === 'tool' || part.type === 'thinking';
/** Narration is a plain text part; one that carries a notice (a move, a thread started) is not. */
const narration = (part: MessagePart) => part.type === 'text' && !part.moved && !part.newConversation && !part.started && !part.startedBy && !part.activity;

/** Older cores could mark a turn quiet even when it also contained news.
 * Keep alerts and rejected markers in full, including text before a tool. */
function wakeFold(turn: Turn, messages: readonly Message[]): string | null | false {
  const operation = turn.execution?.operation;
  if (operation !== 'routine' && operation !== 'event') return null;
  if (turn.execution?.checkFailed) return false;
  const answer = wakeAnswer(messages);
  if (answer.kind === 'quiet' && turn.quiet && turn.status === 'done') return answer.reason;
  if (turn.quiet || answer.kind === 'quiet' || answer.kind === 'attention') return false;
  return null;
}

/** A turn's last step: the message holding it, the part, and the message's index in the timeline. */
type Step = { message: Message; index: number; at: number };

/** What the fold rows and the trimmed messages were last time: a row that did not change keeps its object, so the list measures nothing again. */
export class TurnFolds {
  #rows = new Map<string, { key: string; message: Message }>();
  #trimmed = new WeakMap<Message, { key: string; message: Message }>();
  /** The folds of the last build, by row id. */
  folds: ReadonlyMap<string, TurnFold> = new Map();
  /** The compactions a closed fold left out with its steps, by turn: its line carries them instead. */
  compactions: ReadonlyMap<string, CompactionPart[]> = new Map();

  /**
   * `timeline` with each finished turn folded: the steps left out of its
   * messages (the summary line under the answer carries the count), or a
   * quiet wake down to one row alone. The turns in `opened` keep every
   * message. The same array comes back when nothing folds.
   */
  build(timeline: readonly Message[], turns: readonly Turn[], opened: Opened, foldable: (turn: Turn) => boolean = () => true): Message[] {
    const folds = new Map<string, TurnFold>();
    const byTurn = new Map<string, Message[]>();
    for (const message of timeline) {
      const list = byTurn.get(message.turnId);
      if (list) list.push(message); else byTurn.set(message.turnId, [message]);
    }
    for (const turn of turns) {
      const messages = byTurn.get(turn.id);
      if (!messages || !settled(turn) || !foldable(turn)) continue;
      const calls = messages.flatMap(message => message.role === 'assistant' ? message.parts.filter((part): part is ToolPart => part.type === 'tool') : []);
      const steps = calls.length;
      const reason = wakeFold(turn, messages);
      if (reason === false || (reason === null && steps === 0)) continue;
      const ms = turn.startedAt !== null && turn.finishedAt !== null ? Math.max(0, turn.finishedAt - turn.startedAt) : null;
      folds.set(FOLD_PREFIX + turn.id, { turnId: turn.id, kind: reason === null ? 'worked' : 'quiet', steps, words: runSummary(calls), ms, reason: reason ?? '', open: opened.has(turn.id) });
    }
    const seriesOf = folds.size > 1 && Array.from(folds.values()).some(fold => fold.kind === 'quiet')
      ? quietSeries(timeline, turns, folds, opened) : null;
    this.folds = folds;
    const hidden = new Map<string, CompactionPart[]>();
    this.compactions = hidden;
    if (folds.size === 0) return timeline as Message[];
    const hide = (turnId: string, parts: readonly MessagePart[]) => {
      const found = parts.filter((part): part is CompactionPart => part.type === 'compaction');
      if (found.length) hidden.set(turnId, [...(hidden.get(turnId) ?? []), ...found]);
    };

    const out: Message[] = [];
    const placed = new Set<string>();
    /** Where each folded turn's last step sits, its part and its place in the timeline: what comes after it is the answer. */
    const lastStep = new Map<string, Step>();
    timeline.forEach((message, at) => {
      if (message.role !== 'assistant' || !folds.has(FOLD_PREFIX + message.turnId)) return;
      const index = message.parts.findLastIndex(isStep);
      if (index >= 0) lastStep.set(message.turnId, { message, index, at });
    });
    for (const [at, message] of timeline.entries()) {
      const fold = folds.get(FOLD_PREFIX + message.turnId);
      // A command the user ran is theirs, not one of the turn's steps: no fold hides it.
      if (!fold || userRunOf(message)) { out.push(message); continue; }
      const series = seriesOf?.get(fold.turnId);
      if (series) {
        const seriesId = FOLD_PREFIX + series.turnId;
        if (!placed.has(seriesId)) { placed.add(seriesId); out.push(this.#row(seriesId, series, message)); }
        // A folded series hides its wakes whole; opened, each reads as its own row again.
        if (!series.open) { if (message.role === 'assistant') hide(fold.turnId, message.parts); continue; }
      }
      const id = FOLD_PREFIX + fold.turnId;
      // A quiet wake's row comes before its opening line; a worked turn gets no row, its count sits under the answer.
      if (fold.kind === 'quiet' && !placed.has(id)) { placed.add(id); out.push(this.#row(id, fold, message)); }
      if (fold.open) { out.push(message); continue; }
      if (fold.kind === 'quiet' || message.role !== 'assistant') {
        if (fold.kind !== 'quiet') out.push(message); else if (message.role === 'assistant') hide(fold.turnId, message.parts);
        continue;
      }
      const kept = this.#trim(message, at, lastStep.get(fold.turnId));
      if (kept !== message) hide(fold.turnId, message.parts.filter(part => !kept?.parts.includes(part)));
      if (kept) out.push(kept);
    }
    return out;
  }

  #row(id: string, fold: TurnFold, at: Message): Message {
    const key = `${fold.kind}|${fold.words}|${fold.ms}|${fold.reason}|${fold.open}|${at.createdAt}|${fold.series?.turnIds.join(',') ?? ''}|${fold.series?.lastAt ?? ''}`;
    const known = this.#rows.get(id);
    if (known?.key === key) return known.message;
    // The folded row shows the last check's time. Expanded, restore the original day dividers.
    const createdAt = fold.series && !fold.open ? fold.series.lastAt : at.createdAt;
    const message: Message = { id, threadId: at.threadId, turnId: fold.turnId, role: 'system', parts: [], state: 'complete', createdAt };
    this.#rows.set(id, { key, message });
    return message;
  }

  /** The message with its steps left out: the calls, the reasoning and the narration before the last of them. */
  #trim(message: Message, at: number, last: Step | undefined): Message | null {
    // Messages after the one holding the last step are all answer, by their order: two can share a millisecond.
    const cut = last?.message === message ? last.index : last && at < last.at ? message.parts.length : -1;
    // A compaction among the steps goes with them: the summary line carries its mark (`compactions`).
    const parts = message.parts.filter((part, index) => index > cut || !(isStep(part) || narration(part) || part.type === 'compaction'));
    if (parts.length === message.parts.length) return message;
    if (parts.length === 0) return null;
    const key = `${cut}|${parts.length}`;
    const known = this.#trimmed.get(message);
    if (known?.key === key) return known.message;
    const trimmed = { ...message, parts };
    this.#trimmed.set(message, { key, message: trimmed });
    return trimmed;
  }
}

/**
 * Quiet wakes that follow one another in the timeline with the same kind of
 * wake and the same reason, each run of two or more folded to one series row
 * added to `folds`; by member turn. Any message of another turn between
 * them, a command the user ran, or a change of reason or kind ends the run.
 */
function quietSeries(timeline: readonly Message[], turns: readonly Turn[], folds: Map<string, TurnFold>, opened: Opened): Map<string, TurnFold> {
  const operation = new Map(turns.map(turn => [turn.id, turn.execution?.operation]));
  const startedAt = new Map<string, number>();
  type Run = { turnIds: string[]; reason: string; steps: number; key: string };
  const runs: Run[] = [];
  let run: Run | null = null;
  for (const message of timeline) {
    const fold = folds.get(FOLD_PREFIX + message.turnId);
    if (fold?.kind !== 'quiet' || userRunOf(message)) { run = null; continue; }
    if (run?.turnIds.at(-1) === fold.turnId) continue;
    if (startedAt.has(fold.turnId)) { run = null; continue; }
    startedAt.set(fold.turnId, message.createdAt);
    const opening = message.role === 'assistant' ? undefined : message.parts.find(part => part.type === 'text');
    const key: string = JSON.stringify([operation.get(fold.turnId), opening?.displayText, fold.reason]);
    if (!run || run.key !== key) { run = { turnIds: [], reason: fold.reason, steps: 0, key }; runs.push(run); }
    run.turnIds.push(fold.turnId);
    run.steps += fold.steps;
  }
  const byMember = new Map<string, TurnFold>();
  for (const { turnIds, reason, steps } of runs) {
    if (turnIds.length < 2) continue;
    const turnId = SERIES_PREFIX + turnIds[0]!;
    const series: TurnFold = { turnId, kind: 'quiet', steps, words: '', ms: null, reason, open: turnIds.some(id => opened.has(SERIES_PREFIX + id)), series: { turnIds, lastAt: startedAt.get(turnIds.at(-1)!)! } };
    folds.set(FOLD_PREFIX + turnId, series);
    for (const member of turnIds) byMember.set(member, series);
  }
  return byMember;
}

/** An agent's last memory pass, as its status reports it. */
export type MemoryPass = NonNullable<AgentStatus['memory']>;

/**
 * The turn a memory pass followed: the last one that ended before it with an
 * answer the user saw. A quiet wake, a cache ping or a compaction starts none.
 */
export function memoryTurn(turns: readonly Turn[], pass: Pick<MemoryPass, 'at'>): string | null {
  let best: Turn | null = null;
  for (const turn of turns) {
    const operation = turn.execution?.operation;
    if (!settled(turn) || turn.status === 'stopped' || turn.quiet || operation === 'keepalive' || operation === 'compact') continue;
    if (turn.finishedAt === null || turn.finishedAt > pass.at) continue;
    if (!best || turn.finishedAt >= (best.finishedAt ?? 0)) best = turn;
  }
  return best?.id ?? null;
}

/** The last memory pass of the agent whose own thread this is, null before its first; undefined for any other thread. */
export function memoryPassOf(store: Store, threadId: string): MemoryPass | null | undefined {
  if (store.openThread?.id !== threadId || !store.openThread.agentSessionId) return undefined;
  return AgentsView.of(store).snapshot?.status?.find(status => status.threadId === threadId)?.memory ?? null;
}

const NO_COMPACTIONS: ReadonlyMap<string, CompactionPart[]> = new Map();

/**
 * A turn Boite opened to carry on the user's request in an ordinary thread:
 * a pull request it watches changed, a delegated agent or background work
 * wrote back. Another agent's message to a thread at rest opens a request of
 * its own but is a wake all the same. Once settled its steps fold like a bot's,
 * its answer stays.
 */
export function wakeFolds(turn: Turn): boolean {
  return (continuesRequest(turn) || turn.execution?.opensRequest === true) && turn.execution?.operation !== 'compact';
}

/** A compaction Boite ran by itself that went through: housekeeping, said on the line of the turn before it. */
export const quietCompaction = (turn: Pick<Turn, 'status' | 'execution'>) => turn.execution?.operation === 'compact' && turn.execution.automatic === true && turn.status === 'done';

/**
 * `timeline` without the automatic compactions that went through, and what
 * each compacted, by the turn shown before it: that turn's line carries the
 * mark. One with no turn before it in the held page stays where it is.
 */
export function foldCompactions(timeline: Message[], turns: readonly Turn[]): { timeline: Message[]; compactions: ReadonlyMap<string, CompactionPart[]> } {
  if (!turns.some(quietCompaction)) return { timeline, compactions: NO_COMPACTIONS };
  const shown = new Set(timeline.map(message => message.turnId));
  const after = new Map<string, string>();
  let before: string | null = null;
  for (const turn of [...turns].sort(queueOrder)) {
    if (!shown.has(turn.id)) continue;
    if (quietCompaction(turn)) { if (before !== null) after.set(turn.id, before); continue; }
    if (turn.execution?.operation !== 'keepalive') before = turn.id;
  }
  if (after.size === 0) return { timeline, compactions: NO_COMPACTIONS };
  const compactions = new Map<string, CompactionPart[]>();
  const kept: Message[] = [];
  const counted = new Set<string>();
  for (const message of timeline) {
    const owner = after.get(message.turnId);
    if (owner === undefined) { kept.push(message); continue; }
    const parts = message.parts.filter((part): part is CompactionPart => part.type === 'compaction');
    if (parts.length) { compactions.set(owner, [...(compactions.get(owner) ?? []), ...parts]); counted.add(message.turnId); }
  }
  // A compaction whose record holds no counts still says it happened, one mark each.
  for (const [turnId, owner] of after) if (!counted.has(turnId)) compactions.set(owner, [...(compactions.get(owner) ?? []), { type: 'compaction', trigger: 'auto', preTokens: null, postTokens: null }]);
  return { timeline: kept, compactions };
}

/**
 * A thread as it reads. A persistent agent's: its finished turns folded, and
 * the turn its last memory pass followed, whose summary line carries the mark.
 * Any other: the turns Boite opened to carry a request on fold their steps
 * (`wakeFolds`). Both: an automatic compaction that went through is a mark
 * on the line of the turn before it (`foldCompactions`).
 */
export class AgentTimeline {
  #folds = new TurnFolds();
  /** `pass` undefined: not an agent's own thread. */
  build(timeline: Message[], turns: readonly Turn[], pass: MemoryPass | null | undefined): ShapedTimeline {
    const { timeline: kept, compactions: after } = foldCompactions(timeline, turns);
    const shaped = pass === undefined ? this.#folds.build(kept, turns, openedTurns, wakeFolds) : this.#folds.build(kept, turns, openedTurns);
    const compactions = seriesCompactions(joinCompactions(this.#folds.compactions, after), this.#folds.folds);
    return { timeline: shaped, folds: this.#folds.folds, compactions, memoryTurnId: pass ? memoryTurn(turns, pass) : null, pass: pass ?? null };
  }
}

/** A series row carries the compactions of its wakes, in order. */
function seriesCompactions(compactions: ReadonlyMap<string, CompactionPart[]>, folds: ReadonlyMap<string, TurnFold>): ReadonlyMap<string, CompactionPart[]> {
  let joined: Map<string, CompactionPart[]> | null = null;
  for (const fold of folds.values()) {
    if (!fold.series || fold.open) continue;
    const parts = fold.series.turnIds.flatMap(turnId => compactions.get(turnId) ?? []);
    if (parts.length === 0) continue;
    joined ??= new Map(compactions);
    joined.set(fold.turnId, parts);
  }
  return joined ?? compactions;
}

/** A turn's own folded compactions, then the automatic ones that followed it. */
function joinCompactions(own: ReadonlyMap<string, CompactionPart[]>, after: ReadonlyMap<string, CompactionPart[]>): ReadonlyMap<string, CompactionPart[]> {
  if (own.size === 0) return after;
  const joined = new Map(own);
  for (const [turnId, parts] of after) joined.set(turnId, [...(joined.get(turnId) ?? []), ...parts]);
  return joined;
}

export interface ShapedTimeline {
  timeline: Message[];
  folds: ReadonlyMap<string, TurnFold>;
  /** The compactions a turn's line carries: those folded with its steps, then the automatic ones that followed it. */
  compactions: ReadonlyMap<string, CompactionPart[]>;
  /** The turn the last memory pass followed. */
  memoryTurnId: string | null;
  pass: MemoryPass | null;
}

/** Opens a folded turn again, or folds it, for the app session. */
export function toggleTurn(turnId: string, series?: TurnFold['series']): void {
  const keys = series ? series.turnIds.map(id => SERIES_PREFIX + id) : [turnId];
  let closed = false;
  for (const key of keys) {
    const group = openedTurns.get(key);
    if (!group) continue;
    for (const member of group) openedTurns.delete(member);
    closed = true;
  }
  if (!closed) for (const key of keys) openedTurns.set(key, keys);
}

/** What a turn's summary line carries: its folded steps, opened from the line, the compactions that followed it, and in an agent's thread the mark of the memory pass that followed it. */
export function summaryMarks(shaped: ShapedTimeline, turnId: string, openDesk: () => void): { steps?: { count: number; words: string; open: boolean; toggle: () => void }; memory?: { pass: MemoryPass; open: () => void }; compactions?: CompactionPart[] } {
  const fold = shaped.folds.get(FOLD_PREFIX + turnId);
  const compactions = shaped.compactions.get(turnId);
  return {
    ...(compactions ? { compactions } : {}),
    ...(fold?.kind === 'worked' ? { steps: { count: fold.steps, words: fold.words, open: fold.open, toggle: () => toggleTurn(turnId) } } : {}),
    ...(shaped.memoryTurnId === turnId && shaped.pass ? { memory: { pass: shaped.pass, open: openDesk } } : {}),
  };
}
