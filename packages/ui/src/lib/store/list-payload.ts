import type { ThreadSummary } from '@boite/contracts';
import { STARTUP_LIST_BYTES, type KeptSince, type StartupList } from '../thread-snapshots';
import { unanswered } from './optimistic';

const encoder = new TextEncoder();
const FULL = 8;
const DAY_MS = 24 * 60 * 60 * 1000;
/** Whether rows read whole at `whole` have lived on their changes alone for a day: one gone wrong would stay so without another whole read. */
export const wholeAgain = (whole: number): boolean => !(Math.abs(Date.now() - whole) < DAY_MS);
const encode = (value: unknown): Uint8Array => encoder.encode(JSON.stringify(value));

/** `{…head,"threads":[…],"history":[…]}`, from the bytes of each row. */
function join(head: object, lists: Record<string, Uint8Array[]>): Uint8Array<ArrayBuffer> {
  const comma = encoder.encode(',');
  const parts = [encode(head).subarray(0, -1)];
  for (const [name, rows] of Object.entries(lists)) parts.push(encoder.encode(`,"${name}":[`), ...rows.flatMap((row, at) => at ? [comma, row] : [row]), encoder.encode(']'));
  parts.push(encoder.encode('}'));
  const plain = new Uint8Array(parts.reduce((total, part) => total + part.byteLength, 0));
  let at = 0;
  for (const part of parts) { plain.set(part, at); at += part.byteLength; }
  return plain;
}

/**
 * The bytes of a copy within `budget`: the open conversation and its parents, then the agents `agentsOf` names for it,
 * whole or not at all, then the other rows, pinned and recent first, so a long list never leaves the composer's field
 * without its chips, then the archived `history`. A conversation the rows do not hold (a page the copy keeps that the
 * list has not named yet) is not open in the copy, and its agents are asked for without it. Each row read is a step: a
 * list of thousands is written between frames (`idleWork`). `since` stays with the copy only when it holds the list as
 * the machine has it: each row, and no edit still waiting for its answer, of a row an archive took off the list too.
 */
export function* listPayload<A>(head: Omit<StartupList, 'open' | 'threads' | 'history' | 'agents' | 'since'>, rows: readonly ThreadSummary[], open: string | null, history: Iterable<ThreadSummary>,
  agentsOf: (openKept: boolean) => A | undefined, since?: KeptSince, budget = STARTUP_LIST_BYTES): Generator<void, { plain: Uint8Array<ArrayBuffer>; open: string | null; agents?: A }> {
  const byId = new Map(rows.filter(row => !row.incognito && !row.incognitoParent).map(row => [row.id, row]));
  // The newest visible groups first, for when a very large journal exceeds the device budget.
  const recent = [...byId.values()].filter(row => !row.archived).map(row => ({ row, at: row.updatedAt })).sort((a, b) => b.at - a.at);
  let whole = byId.size === rows.length && !rows.some(unanswered);
  let left = budget - encode({ ...head, open, since, threads: [], history: [] }).byteLength;
  /** Rows in a row that did not fit: past a few, the copy is full, and reading thousands more would keep none. */
  let refused = 0;
  const threads = new Map<string, Uint8Array>(), archived = new Map<string, Uint8Array>();
  function* read(row: ThreadSummary, kept: Map<string, Uint8Array>): Generator<void, void> {
    if (unanswered(row)) whole = false;
    // What a conversation costs right now is nothing of another day's.
    const bytes = encode({ ...row, load: null });
    if (bytes.byteLength + 1 > left) refused += 1;
    else { refused = 0; left -= bytes.byteLength + 1; kept.set(row.id, bytes); }
    yield;
  }
  const tried = new Set<string>();
  function* withParents(start: ThreadSummary | undefined): Generator<void, void> {
    for (let row = start; row && !tried.has(row.id); row = byId.get(row.parentThreadId ?? '')) {
      tried.add(row.id);
      yield* read(row, threads);
    }
  }
  if (open !== null) yield* withParents(byId.get(open));
  const shown = open !== null && threads.has(open) ? open : null;
  const asked = agentsOf(shown !== null);
  const agentBytes = asked === undefined ? 0 : encode(asked).byteLength + ',"agents":'.length;
  const agents = agentBytes <= left ? asked : undefined;
  if (agents !== undefined) left -= agentBytes;
  for (const row of byId.values()) if (row.pinned) yield* withParents(row);
  for (const { row } of recent) if (refused < FULL) yield* withParents(row);
  refused = 0;
  for (const row of history) if (refused < FULL) yield* read(row, archived);
  whole &&= recent.every(({ row }) => threads.has(row.id));
  const plain = join({ ...head, open: shown, ...(agents === undefined ? {} : { agents }), ...(whole && since ? { since } : {}) },
    { threads: rows.flatMap(row => threads.get(row.id) ?? []), history: [...archived.values()] });
  return { plain, open: shown, ...(agents === undefined ? {} : { agents }) };
}
