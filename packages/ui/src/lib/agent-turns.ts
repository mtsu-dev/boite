import { SvelteMap } from 'svelte/reactivity';
import { beganByItself, isMessageOnTheWay, queueOrder, wakeAnswer, type AgentStatus, type Message, type MessagePart, type Turn } from '@boite/contracts';
import { pairPermissions, runSummary, standsAlone, thinkingShown, type CompactionPart, type ToolPart } from './tool-groups';
import { marksQuiet } from './answer-text';
import { drawnPart, placeParts } from './drawn-parts';
import { planOf } from './plan';
import { userRunOf } from './user-run';
import { fill, strings } from './strings';
import { elapsed } from './format';
import { AgentsView } from './agents.svelte';
import type { Store } from './store.svelte';

/**
 * How a thread reads like a message app: a turn shows what the agent says, and
 * its steps (the calls, the reasoning, what it wrote between them) wait behind
 * the line under the answer ("Worked for 51s"), which opens them in place. A
 * call that made a page or a picture stays in an ordinary thread: what it made
 * is the point. A turn at work leaves out nothing: all its sentences stay, its
 * steps are counted between them (`LiveWork`), and its line lays each of them
 * out. A persistent agent's shows the sentence it is on alone, and nothing until
 * it ends when nobody asked for that turn, since it may have nothing to say.
 * Such a turn then folds whole to one "Checked: <what it checked>" line, and those that
 * follow one another share one line with their count.
 */

/** The id a fold row takes in the timeline: the prefix, then its turn. */
export const FOLD_PREFIX = 'fold:';

export interface TurnFold {
  turnId: string;
  /** `worked`: the steps of a turn that shows its answer. `quiet`: the whole of a wake that needed nothing. */
  kind: 'worked' | 'quiet';
  /** The calls the turn made, in words once it ended: "Read 1 file and ran 4 commands" (`runSummary`). */
  readonly words: string;
  /** What a quiet wake says it checked, after `[quiet]`; empty when it said nothing. */
  reason: string;
  open: boolean;
  /** Quiet wakes in a row folded to this one line: their turns in order. Its `turnId` is the series key, not a turn. `same`: they all say the same. */
  series?: { turnIds: string[]; lastAt: number; same: boolean };
}

/** The key a series of quiet wakes opens under, from its first turn. */
export const SERIES_PREFIX = 'quiet-series:';

/** Remember all members of an expanded series together. Paging can drop either end. */
const openedTurns = new SvelteMap<string, readonly string[]>();
/** How the steps of the turns that `keepOpen` left as they were show. */
const keptSteps = new SvelteMap<string, 'counted' | 'flat'>();
type Opened = Pick<ReadonlySet<string>, 'has'>;

/** How long a turn worked, in the one duration style (`40s`, `3m 00s`, `1h 05m`), never under a second. */
export function workedTime(ms: number): string {
  return elapsed(Math.max(1000, ms));
}

/** The words of a quiet wake's row: "Checked: <reason>", or how many times it checked and what the last one said. */
export function foldText(fold: TurnFold): string {
  const t = strings.chat.fold;
  const { reason } = fold;
  if (!fold.series) return reason ? fill(t.quietWith, { reason }) : t.quiet;
  const count = String(fold.series.turnIds.length);
  return reason ? fill(fold.series.same ? t.quietSeriesWith : t.quietSeriesLast, { count, reason }) : fill(t.quietSeries, { count });
}

const settled = (turn: Pick<Turn, 'status'>) => turn.status === 'done' || turn.status === 'stopped' || turn.status === 'error';
/** A turn at work that shows all it does: a persistent agent's shows its words alone, and what Boite runs by itself has a line of its own. */
const showsWork = (turn: Turn, mochi: boolean) => !mochi && turn.status !== 'queued' && !settled(turn) && turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive';
const isCall = (part: MessagePart): part is ToolPart => part.type === 'tool' && planOf(part.name, part.input) === null;
/** A call, the reasoning before it or the answer to what it asked. A proposed plan is its own card. */
const isStep = (part: MessagePart) => part.type === 'thinking' || part.type === 'permission' || isCall(part);
/** Plain words; a text that carries a notice (a move, a thread started), a proof or an alert is not. */
const isWords = (part: MessagePart): part is Extract<MessagePart, { type: 'text' }> =>
  part.type === 'text' && !part.moved && !part.newConversation && !part.started && !part.startedBy && !part.activity && !part.proof && !part.backgroundLost;

/**
 * The answer that a message begins with to what was asked before the user wrote again: the agent was still writing it
 * when they did, and a core that did not know what an agent has read filed it below their words. A word on a next step
 * is none. `shown` can be trimmed, so its parts are read from `messages`, those of the thread.
 */
export function lateAnswer(messages: readonly Message[], shown: Pick<Message, 'id' | 'turnId'>): string | null {
  const at = messages.findIndex(message => message.id === shown.id);
  const first = messages[at]?.parts.find(part => part.type !== 'text' || part.text.trim() !== '');
  if (!first || !isWords(first) || !isMessageOnTheWay(first.text)) return null;
  const before = messages.slice(0, at).filter(message => message.turnId === shown.turnId && message.role !== 'system' && message.parts.length > 0);
  return before.at(-1)?.role === 'user' && before.some(message => message.role === 'assistant') ? first.text : null;
}

/** Whether a turn a persistent agent began by itself had nothing for the user, and what it says it checked; null when it had. */
function quietReason(turn: Turn, messages: readonly Message[]): string | null {
  // `false`: the core knows of something new that waits for the user. Absent on older turns, whose words say it.
  if (turn.status !== 'done' || turn.quiet === false || turn.execution?.checkFailed || !beganByItself(turn)) return null;
  const answer = wakeAnswer(messages);
  return answer.kind === 'quiet' ? answer.reason : null;
}

/**
 * A line the core filed under a turn that was over: a wake it skipped, an event it dropped, a move. It is news of its
 * own, and a quiet wake hides none of it. A new conversation that the agent began after a wake is not.
 */
const cameAfter = (turn: Turn, message: Message) => message.role === 'system' && turn.finishedAt !== null && message.createdAt >= turn.finishedAt
  && !message.parts.some(part => part.type === 'text' && part.newConversation?.by === 'mochi');

/** What a turn's closed fold leaves out: by message, the parts by index. `opens`: its line lays out steps that are only counted. `notices`: what no quiet row hides. */
interface Shape { reason: string | null; hidden: ReadonlyMap<Message, ReadonlySet<number>>; opens: boolean; notices: readonly Message[]; words: () => string }

/** What the parts a turn's fold leaves out are read from: nothing else changes once it ended. */
interface Seen { turn: readonly unknown[]; messages: readonly Message[]; parts: readonly (readonly MessagePart[])[]; counts: readonly number[]; shape: Shape }

/**
 * The parts of `messages`, a turn's in the order of the timeline, that its
 * closed fold leaves out. A message of the user cuts the turn in stretches: the
 * words that end one answered what was asked before it, so they stay. One at
 * work leaves out no more than the compactions its line carries. Of a live
 * turn's last part only the kind is read, so a streamed word shapes nothing.
 * `apart`: the calls that keep a row of their own.
 */
function hiddenParts(turn: Turn, messages: readonly Message[], mochi: boolean, apart: (part: ToolPart) => boolean): Map<Message, Set<number>> {
  type Place = { message: Message; index: number; part: MessagePart };
  const stretches: Place[][] = [[]];
  for (const message of messages) {
    if (message.role === 'user') { if (stretches.at(-1)!.length) stretches.push([]); continue; }
    if (message.role !== 'assistant') continue;
    message.parts.forEach((part, index) => stretches.at(-1)!.push({ message, index, part }));
  }
  // Until the agent goes on, what it was on when the user wrote is still where the turn stands.
  if (stretches.length > 1 && !stretches.at(-1)!.length) stretches.pop();
  const live = !settled(turn), works = showsWork(turn, mochi);
  // A user who writes to it meanwhile waits for its words. A page can start on what they wrote, past what woke it.
  const silent = live && mochi && beganByItself(turn)
    && !messages.some((message, at) => message.role === 'user' && (at > 0 || message.createdAt > (turn.startedAt ?? Infinity)));
  const hidden = new Map<Message, Set<number>>();
  stretches.forEach((places, at) => {
    const last = at === stretches.length - 1;
    const says = ({ part }: Place, index: number) => isWords(part) && ((live && last && index === places.length - 1) || part.text.trim() !== '');
    const lastCall = places.findLastIndex(place => isCall(place.part));
    let from = places.findIndex((place, index) => index > lastCall && says(place, index));
    // Nothing said since its last call: the sentence that announced it, and the calls since, are where the turn stands.
    if (from < 0) from = last ? Math.max(0, places.findLastIndex(says)) : places.length;
    const working = last && !mochi && turn.status !== 'done';
    const kept = live && mochi ? waitingCalls(places) : null;
    places.forEach((place, index) => {
      const { part, message } = place;
      const before = index < from;
      const leaves = part.type === 'compaction' ? before || (!working && lastCall >= 0)
        : works ? false
        : isStep(part) ? (before || !working) && !kept?.has(part) && !(isCall(part) && apart(part))
        : isWords(part) && (silent || (before && !isMessageOnTheWay(part.text)));
      if (!leaves) return;
      const own = hidden.get(message);
      if (own) own.add(place.index); else hidden.set(message, new Set([place.index]));
    });
  });
  return hidden;
}

/**
 * Whether the line of a turn at work has steps to lay out: several, or one thought that words came after, which no line
 * stands for any more. A call that has a row of its own (`apart`) is laid out already. No word is read of the thought or the
 * answer it writes: the conversation would be built again at each.
 */
function hasSteps(messages: readonly Message[], apart: (part: ToolPart) => boolean): boolean {
  let steps = 0, thought: Extract<MessagePart, { type: 'thinking' }> | null = null;
  for (const message of messages) {
    if (message.role !== 'assistant') continue;
    for (const part of message.parts) {
      if (part.type === 'thinking') {
        if (part.finishedAt != null && !thinkingShown(part, false)) continue;
        thought = part;
        steps += 1;
      } else if (isCall(part)) steps += apart(part) ? 0 : 1;
      else if (thought && isWords(part) && thinkingShown(thought, false)) return true;
      if (steps > 1) return true;
    }
  }
  return false;
}

/** The permissions that wait for the user, and the calls they are asked for: their card draws both. */
function waitingCalls(places: readonly { message: Message; part: MessagePart }[]): ReadonlySet<MessagePart> | null {
  const waiting = places.filter(({ part }) => part.type === 'permission' && part.decision === null);
  if (!waiting.length) return null;
  const kept = new Set(waiting.map(({ part }) => part));
  for (const message of new Set(waiting.map(place => place.message))) {
    for (const [permission, call] of pairPermissions(message.parts)) if (kept.has(message.parts[permission]!)) kept.add(message.parts[call]!);
  }
  return kept;
}

/** What the fold rows and the trimmed messages were last time: a row that did not change keeps its object, so the list measures nothing again. */
export class TurnFolds {
  #rows = new Map<string, { key: string; message: Message }>();
  #trimmed = new WeakMap<Message, { parts: readonly MessagePart[]; message: Message }>();
  #seen = new Map<string, Seen>();
  /** The folds of the last build, by row id. */
  folds: ReadonlyMap<string, TurnFold> = new Map();
  /** The rows of the last build under which no turn's line stands: the folds, and what the core said after a wake that is folded. */
  lineless: ReadonlySet<string> = new Set();
  /** The compactions a closed fold left out with its steps, by turn: its line carries them instead. */
  compactions: ReadonlyMap<string, CompactionPart[]> = new Map();

  /**
   * `timeline` with the steps of each turn left out of its messages (the
   * summary line under the answer opens them), and in a persistent agent's
   * thread (`mochi`) each quiet wake down to one row. The turns in `opened`
   * keep every message. `groupChanges` false: the user has each edit on a row
   * of its own. The same array comes back when nothing folds.
   */
  build(timeline: readonly Message[], turns: readonly Turn[], opened: Opened, mochi = true, groupChanges = true): Message[] {
    const folds = new Map<string, TurnFold>();
    const shapes = new Map<string, Shape>();
    const notices = new Set<Message>();
    const byTurn = new Map<string, Message[]>();
    for (const message of timeline) {
      const list = byTurn.get(message.turnId);
      if (list) list.push(message); else byTurn.set(message.turnId, [message]);
    }
    for (const turn of turns) {
      const messages = byTurn.get(turn.id);
      const operation = turn.execution?.operation;
      if (mochi) marksQuiet(turn.id);
      if (!messages || turn.status === 'queued' || operation === 'compact' || operation === 'keepalive') continue;
      const shape = this.#shape(turn, messages, mochi, groupChanges);
      if (shape.reason === null && !shape.opens) continue;
      shapes.set(turn.id, shape);
      for (const notice of shape.notices) notices.add(notice);
      folds.set(FOLD_PREFIX + turn.id, { turnId: turn.id, kind: shape.reason === null ? 'worked' : 'quiet', get words() { return shape.words(); }, reason: shape.reason ?? '', open: opened.has(turn.id) });
    }
    for (const id of this.#seen.keys()) if (!byTurn.has(id)) this.#seen.delete(id);
    const seriesOf = mochi && folds.size > 1 ? quietSeries(timeline, folds, opened, notices) : null;
    this.folds = folds;
    const lineless = new Set(folds.keys());
    this.lineless = lineless;
    const left = new Map<string, CompactionPart[]>();
    this.compactions = left;
    if (folds.size === 0) return timeline as Message[];
    const leave = (turnId: string, parts: readonly MessagePart[]) => {
      const found = parts.filter((part): part is CompactionPart => part.type === 'compaction');
      if (found.length) left.set(turnId, [...(left.get(turnId) ?? []), ...found]);
    };

    const out: Message[] = [];
    const placed = new Set<string>();
    const drawn = new Set<string>();
    for (const message of timeline) {
      const fold = folds.get(FOLD_PREFIX + message.turnId);
      // A command the user ran is theirs, not one of the turn's steps: no fold hides it.
      if (fold && !fold.open && notices.has(message)) lineless.add(message.id);
      if (!fold || userRunOf(message) || notices.has(message)) { drawn.add(message.turnId); out.push(message); continue; }
      const series = seriesOf?.get(fold.turnId);
      if (series) {
        const seriesId = FOLD_PREFIX + series.turnId;
        if (!placed.has(seriesId)) { placed.add(seriesId); out.push(this.#row(seriesId, series, message)); }
        // A folded series hides its wakes whole; opened, each reads as its own row again.
        if (!series.open) { if (message.role === 'assistant') leave(fold.turnId, message.parts); continue; }
      }
      const id = FOLD_PREFIX + fold.turnId;
      // A quiet wake's row comes before its opening line; a worked turn gets no row, its line sits under the answer.
      if (fold.kind === 'quiet' && !placed.has(id)) { placed.add(id); out.push(this.#row(id, fold, message)); }
      if (fold.open) { out.push(message); continue; }
      if (fold.kind === 'quiet') { if (message.role === 'assistant') leave(fold.turnId, message.parts); continue; }
      const hidden = shapes.get(fold.turnId)!.hidden.get(message);
      if (!hidden) { drawn.add(message.turnId); out.push(message); continue; }
      leave(fold.turnId, message.parts.filter((_, index) => hidden.has(index)));
      // A turn that left nothing to read still has its line, which needs a row to sit under.
      const kept = this.#trim(message, hidden, message === byTurn.get(message.turnId)!.at(-1) && !drawn.has(message.turnId));
      if (kept) { drawn.add(message.turnId); out.push(kept); }
    }
    // A turn at work that leaves nothing out draws the messages it was given.
    return same(out, timeline) ? timeline as Message[] : out;
  }

  /** What a turn's fold leaves out, read again only while it runs or when its messages changed. */
  #shape(turn: Turn, messages: readonly Message[], mochi: boolean, groupChanges: boolean): Shape {
    const state = [turn.status, turn.quiet, turn.execution?.operation, turn.execution?.checkFailed, mochi, groupChanges];
    const parts = messages.map(message => message.parts);
    const seen = this.#seen.get(turn.id);
    if (seen && same(seen.turn, state) && same(seen.messages, messages) && same(seen.parts, parts) && parts.every((list, at) => list.length === seen.counts[at])) return seen.shape;
    const reason = mochi || turn.quiet ? quietReason(turn, messages) : null;
    const apart = (part: ToolPart) => !mochi && standsAlone(part, groupChanges);
    const hidden = reason === null ? hiddenParts(turn, messages, mochi, apart) : new Map<Message, Set<number>>();
    const live = !settled(turn);
    // Reasoning with nothing to show is left out like the rest, but it alone opens on nothing.
    const opens = Array.from(hidden).some(([message, indices]) => Array.from(indices).some(index => {
      const part = message.parts[index]!;
      return part.type === 'thinking' ? thinkingShown(part, false) : !isWords(part) || live || part.text.trim() !== '';
    }));
    let words: string | undefined;
    const shape: Shape = {
      reason, hidden: opens || reason !== null ? hidden : new Map(), opens: opens || showsWork(turn, mochi) && hasSteps(messages, apart),
      notices: reason === null ? [] : messages.filter(message => cameAfter(turn, message)),
      words: () => live ? '' : words ??= runSummary(messages.flatMap(message => message.role === 'assistant' ? message.parts.filter(isCall) : [])),
    };
    if (live) this.#seen.delete(turn.id);
    else this.#seen.set(turn.id, { turn: state, messages: [...messages], parts, counts: parts.map(list => list.length), shape });
    return shape;
  }

  #row(id: string, fold: TurnFold, at: Message): Message {
    const key = `${fold.reason}|${fold.open}|${at.createdAt}|${fold.series?.turnIds.join(',') ?? ''}|${fold.series?.lastAt ?? ''}`;
    const known = this.#rows.get(id);
    if (known?.key === key) return known.message;
    // The folded row shows the last check's time. Expanded, restore the original day dividers.
    const createdAt = fold.series && !fold.open ? fold.series.lastAt : at.createdAt;
    const message: Message = { id, threadId: at.threadId, turnId: fold.turnId, role: 'system', parts: [], state: 'complete', createdAt };
    this.#rows.set(id, { key, message });
    return message;
  }

  /** The message without its `hidden` parts, null when nothing is left of it and no `empty` one is asked for. */
  #trim(message: Message, hidden: ReadonlySet<number>, empty: boolean): Message | null {
    const indices: number[] = [];
    message.parts.forEach((_, index) => { if (!hidden.has(index)) indices.push(index); });
    if (indices.length === 0 && !empty) return null;
    const parts = indices.map(index => message.parts[index]!);
    const known = this.#trimmed.get(message);
    const trimmed = known && same(known.parts, parts) && known.message.state === message.state ? known.message : { ...message, parts };
    if (trimmed !== known?.message) this.#trimmed.set(message, { parts, message: trimmed });
    placeParts(trimmed, indices, message.parts.length);
    return trimmed;
  }
}

const same = (a: readonly unknown[], b: readonly unknown[]) => a.length === b.length && a.every((value, index) => value === b[index]);

/**
 * Quiet wakes that follow one another in the timeline, whatever woke each,
 * every run of two or more folded to one series row added to `folds`; by
 * member turn. Any message of another turn between them, or a command the user
 * ran, ends the run.
 */
function quietSeries(timeline: readonly Message[], folds: Map<string, TurnFold>, opened: Opened, notices: ReadonlySet<Message>): Map<string, TurnFold> {
  const startedAt = new Map<string, number>();
  const runs: TurnFold[][] = [];
  let run: TurnFold[] | null = null;
  for (const message of timeline) {
    const fold = folds.get(FOLD_PREFIX + message.turnId);
    if (fold?.kind !== 'quiet' || userRunOf(message) || notices.has(message)) { run = null; continue; }
    if (run?.at(-1) === fold) continue;
    if (startedAt.has(fold.turnId)) { run = null; continue; }
    startedAt.set(fold.turnId, message.createdAt);
    if (!run) runs.push(run = []);
    run.push(fold);
  }
  const byMember = new Map<string, TurnFold>();
  for (const members of runs) {
    if (members.length < 2) continue;
    const turnIds = members.map(member => member.turnId);
    const turnId = SERIES_PREFIX + turnIds[0]!;
    const { reason } = members.at(-1)!;
    const series: TurnFold = { turnId, kind: 'quiet', words: '', reason, open: turnIds.some(id => opened.has(SERIES_PREFIX + id)), series: { turnIds, lastAt: startedAt.get(turnIds.at(-1)!)!, same: members.every(member => member.reason === reason) } };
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
export function memoryTurn(turns: readonly Turn[], pass: Pick<MemoryPass, 'at'>, folds?: ReadonlyMap<string, TurnFold>): string | null {
  let best: Turn | null = null;
  for (const turn of turns) {
    const operation = turn.execution?.operation;
    if (!settled(turn) || turn.status === 'stopped' || turn.quiet || folds?.get(FOLD_PREFIX + turn.id)?.kind === 'quiet' || operation === 'keepalive' || operation === 'compact') continue;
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
 * A thread as it reads: the steps of its turns folded (`TurnFolds`), and an
 * automatic compaction that went through a mark on the line of the turn before
 * it (`foldCompactions`). A persistent agent's also folds its quiet wakes, and
 * marks the turn its last memory pass followed.
 */
export class AgentTimeline {
  #folds = new TurnFolds();
  /** `pass` undefined: not an agent's own thread. `groupChanges` false: each edit has a row of its own there. */
  build(timeline: Message[], turns: readonly Turn[], pass: MemoryPass | null | undefined, groupChanges = true): ShapedTimeline {
    const { timeline: kept, compactions: after } = foldCompactions(timeline, turns);
    const shaped = this.#folds.build(kept, turns, openedTurns, pass !== undefined, groupChanges);
    const compactions = seriesCompactions(joinCompactions(this.#folds.compactions, after), this.#folds.folds);
    return { timeline: shaped, work: turns.findLast(turn => showsWork(turn, pass !== undefined))?.id ?? null, folds: this.#folds.folds, lineless: this.#folds.lineless, compactions, memoryTurnId: pass ? memoryTurn(turns, pass, this.#folds.folds) : null, pass: pass ?? null };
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
  /** The turn at work that shows all it does, null with none. */
  work: string | null;
  folds: ReadonlyMap<string, TurnFold>;
  /** The rows under which no turn's line stands. */
  lineless: ReadonlySet<string>;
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
    for (const member of group) { openedTurns.delete(member); keptSteps.delete(member); }
    closed = true;
  }
  if (!closed) for (const key of keys) openedTurns.set(key, keys);
}

/** Leaves a turn that ends as it was for whoever reads in it, until its line is pressed: folded, or with its steps drawn otherwise, their text would move. */
export function keepOpen(shaped: ShapedTimeline, turnId: string): void {
  const fold = shaped.folds.get(FOLD_PREFIX + turnId);
  if (!fold) return;
  if (!fold.open) toggleTurn(turnId);
  keptSteps.set(turnId, fold.open ? 'flat' : 'counted');
}

/** How the steps of a turn at work show, or of one kept as it was (`keepOpen`): by their count, or each on its line. */
export function stepsShown(shaped: ShapedTimeline, turnId: string): 'counted' | 'flat' | undefined {
  if (shaped.work !== turnId) return keptSteps.get(turnId);
  return shaped.folds.get(FOLD_PREFIX + turnId)?.open ? 'flat' : 'counted';
}

/** The folds `revealPart` opened since the last `foldsAsNow`. */
let revealed = new Set<string>();

/** Folds again, when called, the turns opened since to show what a search found. Those the user opened stay. */
export function foldsAsNow(): () => void {
  const own = revealed = new Set<string>();
  return () => { for (const key of own) openedTurns.delete(key); };
}

/** Opens the fold that leaves part `index` of a message out, or the whole message, so a search or a link can bring it up. False when it is drawn already. */
export function revealPart(shaped: ShapedTimeline, message: Message | undefined, index?: number): boolean {
  const fold = message && shaped.folds.get(FOLD_PREFIX + message.turnId);
  if (!fold) return false;
  const drawn = shaped.timeline.find(other => other.id === message.id);
  if (drawn && (index === undefined || drawnPart(drawn, index) >= 0)) return false;
  const before = new Set(openedTurns.keys());
  for (const entry of shaped.folds.values()) if (entry.series?.turnIds.includes(message.turnId) && !entry.open) toggleTurn(entry.turnId, entry.series);
  if (!fold.open) toggleTurn(message.turnId);
  for (const key of openedTurns.keys()) if (!before.has(key)) revealed.add(key);
  return true;
}

/** What a turn's summary line carries: its folded steps, opened from the line, the compactions that followed it, and in an agent's thread the mark of the memory pass that followed it. */
export function summaryMarks(shaped: ShapedTimeline, turnId: string, openDesk: () => void): { steps?: { words: string; open: boolean; toggle: () => void }; memory?: { pass: MemoryPass; open: () => void }; compactions?: CompactionPart[] } {
  const fold = shaped.folds.get(FOLD_PREFIX + turnId);
  const compactions = shaped.compactions.get(turnId);
  return {
    ...(compactions ? { compactions } : {}),
    ...(fold?.kind === 'worked' ? { steps: { words: fold.words, open: fold.open, toggle: () => toggleTurn(turnId) } } : {}),
    ...(shaped.memoryTurnId === turnId && shaped.pass ? { memory: { pass: shaped.pass, open: openDesk } } : {}),
  };
}
