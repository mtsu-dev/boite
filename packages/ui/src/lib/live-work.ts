import type { MessagePart } from '@boite/contracts';
import { docksByComposer } from './one-status';
import { pairPermissions, standsAlone, thinkingShown, type ThinkingStep } from './tool-groups';

/*
 * What a turn at work shows under its last sentence: the steps it took since
 * are counted, but for what it thinks and what it is at. The last thing it did
 * holds its place until the next one begins, so nothing comes and goes there.
 */

/** How much of a new thought makes a line of it. Until then the one before it stays. */
const LINE = 60;
/** More than two lines hold in any window. */
const MOST = 600;
/** What a paragraph that says nothing is made of. */
const BARE = /[\s*#]*/y;

/** The steps of a message since the last thing it said. */
export interface Since {
  steps: readonly number[];
  /** The last call among them with a row of its own, which is none of them: -1 with none. */
  own: number;
}

export const NO_STEPS: Since = { steps: [], own: -1 };

/** The runs of a message as its row draws them (`MessageRuns`). */
export type Runs = readonly { kind: string; index?: number; indices?: readonly number[] }[];

/** What a turn at work is at, by index in its message; -1 where there is none. */
export interface Now {
  /** The call that runs, else the last step; none when that has a row of its own. */
  does: number;
  /** The answer that call was given when it asked. */
  answered: number;
  /** How many calls run beside it. */
  besides: number;
  /** What waits for the user: the permissions and the calls they are for, which one card draws. */
  asks: readonly number[];
  /** The steps no count holds: those above, the last thought and all that runs. */
  apart: ReadonlySet<number>;
}

/** Whether a part shows. What waits for the user has a card of its own. */
export function partShows(part: MessagePart): boolean {
  switch (part.type) {
    case 'text': return /\S/.test(part.text);
    case 'thinking': return part.finishedAt == null || thinkingShown(part, false);
    case 'question': return (part.answer ?? null) !== null || !docksByComposer(part);
    case 'permission': return part.decision !== null;
    case 'window_consent': return (part.answer ?? null) !== null;
    default: return true;
  }
}

/**
 * What a message did since the last thing it said, from its `runs`
 * (`partRuns`). A call that stands on a row of its own is none of its steps.
 */
export function stepsSince(runs: Runs, parts: readonly MessagePart[], groupChanges: boolean): Since {
  let { steps, own } = NO_STEPS;
  for (let at = runs.length - 1; at >= 0; at -= 1) {
    const { index, indices } = runs[at]!;
    if (index !== undefined) {
      const part = parts[index];
      if (part && partShows(part)) break;
    } else if (indices) {
      if (ownRow(parts, indices, groupChanges)) own = Math.max(own, ...indices);
      else steps = steps.length ? [...indices, ...steps] : indices;
    }
  }
  return { steps, own };
}

/** Whether a run is one call on a row of its own (`standsAlone`), maybe with what was asked for it. */
export function ownRow(parts: readonly MessagePart[], indices: readonly number[], groupChanges: boolean): boolean {
  return indices.some(index => { const part = parts[index]; return part?.type === 'tool' && standsAlone(part, groupChanges); });
}

/**
 * The last thing a thought said whole, in the few words two lines hold: its
 * last paragraph once it is `over` or long enough, else the one before it.
 * Empty when it has no words. Only the end of the text is read.
 */
export function gist(thought: ThinkingStep, over: boolean): string {
  // A page brings a long one as its first words, and a title read from its last.
  if (thought.textDeferred && thought.title) return plain(thought.title);
  const { text } = thought;
  let begun = '';
  for (let end = text.length; end > 0;) {
    const cut = text.lastIndexOf('\n\n', end - 2);
    const start = cut < 0 ? 0 : cut + 2;
    BARE.lastIndex = start;
    BARE.exec(text);
    if (BARE.lastIndex < end) {
      const says = plain(text.slice(BARE.lastIndex, Math.min(end, BARE.lastIndex + MOST)));
      if (over || begun || end - start >= LINE) return says;
      begun = says;
    }
    end = cut;
  }
  return begun || plain(thought.title ?? '');
}

const plain = (words: string) => words.replace(/\*\*|`/g, '').replace(/[\s*#]+$/, '').replace(/^[\s*#]+/, '').replace(/\s+/g, ' ');

/** Which of the steps `since` says what the turn thinks: its last thought, or the one before while the last has hardly begun. -1 with none. `writing`: the one being written. */
export function thoughtOf(parts: readonly MessagePart[], since: readonly number[], writing: number): number {
  let begun = -1;
  for (let at = since.length - 1; at >= 0; at -= 1) {
    const index = since[at]!, part = parts[index];
    if (part?.type !== 'thinking') continue;
    const says = gist(part, index !== writing);
    if (!says) continue;
    // Its last words can be fewer than those before them: all it wrote decides, so that it never gives its place back.
    if (begun >= 0 || index !== writing || part.text.trim().length >= LINE) return index;
    begun = index;
  }
  return begun;
}

/** What the turn is at, from what it did since its last words, the thought being written (`writing`) and what it thinks (`thought`). */
export function nowOf(parts: readonly MessagePart[], { steps: since, own }: Since, writing: number, thought: number): Now {
  const asked = askedFor(parts, since);
  const waits = (index: number | undefined) => { const part = index === undefined ? undefined : parts[index]; return part?.type === 'permission' && part.decision === null; };
  const apart = new Set<number>(), asks: number[] = [];
  let last = -1, running = -1, calls = 0;
  for (const index of since) {
    const part = parts[index];
    if (part?.type === 'permission' ? waits(index) : waits(asked.get(index))) { asks.push(index); apart.add(index); continue; }
    if (!part || part.type === 'permission' || part.type === 'compaction' || part.type === 'thinking' && !thinkingShown(part, index === writing)) continue;
    if (part.type === 'tool' && part.status === 'running') {
      calls += 1;
      running = index;
      apart.add(index);
    }
    // What came before a call on a row of its own would stand under it.
    if (index > own) last = index;
  }
  if (writing >= 0) apart.add(writing);
  const does = running >= 0 ? running : last;
  for (const index of [does, thought]) if (index >= 0) apart.add(index);
  // A call goes with the answer it was given.
  for (const [call, permission] of asked) if (apart.has(call)) apart.add(permission);
  return { does, answered: asked.get(does) ?? -1, besides: Math.max(0, calls - 1), asks, apart };
}

/** The permission each call among `since` was asked under. */
function askedFor(parts: readonly MessagePart[], since: readonly number[]): ReadonlyMap<number, number> {
  if (!since.some(index => parts[index]?.type === 'permission')) return NONE_ASKED;
  return new Map([...pairPermissions(since.map(index => parts[index]!))].map(([permission, call]) => [since[call]!, since[permission]!]));
}

const NONE_ASKED: ReadonlyMap<number, number> = new Map();
