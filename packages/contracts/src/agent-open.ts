/**
 * A mochi's open list: `OPEN.md` beside MEMORY.md in its brain, one line per
 * thing it follows (in progress, waiting for the user, waiting on something
 * else), each with a short stable id. MEMORY.md stays the map; what changes
 * every day lives here, and a closed item leaves for `memories-archive.md`.
 *
 * The line format, its parsing and every change are shared by the core
 * (`agents/open-items.ts`) and the in-memory client, so both write the same
 * file and refuse the same way:
 *
 *   - [k3f9] waits user: Confirm the sidebar mockup | opened 2026-12-03 | changed 2026-12-04 | due 2026-12-10 | blocked by: their answer | see: PR #1320 | stale
 *
 * `due` is optional, a calendar day; a line without it reads as before.
 *
 * A line that is no item (the heading, a note the user wrote) is kept where it
 * is; a field the format does not know stays in the item's text.
 */

import type { Usage } from './usage';

/** The file of the brain that holds the list. */
export const AGENT_OPEN_FILE = 'OPEN.md';
/** What OPEN.md may hold, in characters; at most `AGENT_OPEN_CONTEXT_MAX` of it goes in the context block. */
export const AGENT_OPEN_MAX = 8_000;
/** The items one list holds. */
export const AGENT_OPEN_ITEMS_MAX = 40;
/** An item's text, and each of its other fields, in characters. */
export const AGENT_OPEN_TEXT_MAX = 300;
export const AGENT_OPEN_FIELD_MAX = 200;
/** An item unchanged this many days is marked stale by the nightly tidy, for the mochi to ask whether it still holds. */
export const AGENT_OPEN_STALE_DAYS = 14;
/** The tidy notes, and backups, a mochi keeps: one a night. */
export const AGENT_TIDY_KEPT = 7;

export const AGENT_OPEN_STATES = ['doing', 'waits user', 'waits other'] as const;
export type AgentOpenState = typeof AGENT_OPEN_STATES[number];

export interface AgentOpenItem {
  /** Short and stable: the item keeps it until it is closed. */
  id: string;
  state: AgentOpenState;
  text: string;
  /** YYYY-MM-DD, '' on a line written by hand without it. */
  opened: string;
  changed: string;
  /** YYYY-MM-DD, a real calendar day: when it should be settled. Absent when none. */
  due?: string;
  blockedBy?: string;
  /** Where it is followed: a thread, a pull request, a file or a URL. */
  see?: string;
  /** Unchanged for `AGENT_OPEN_STALE_DAYS`: the mochi asks whether it still holds. */
  stale?: true;
}

/** `agents.open.list`: the list as it stands, or what waits for the user alone with `waiting`. */
export interface AgentOpenList {
  path: string;
  /** False until the first item: a brain without OPEN.md has no list yet. */
  exists: boolean;
  items: AgentOpenItem[];
  /** Every item of the list, `waiting` or not. */
  count: number;
  /** The items that wait for the user. */
  waiting: number;
}

/** One night's tidy of a mochi's memory, newest first in `agents.tidy.notes`. */
export interface AgentTidyNote {
  at: number;
  status: 'done' | 'unchanged' | 'error';
  /** What the tidy changed and what it could not settle, then what Boite checked. */
  note: string;
  /** The brain's files it rewrote, relative to the brain: MEMORY.md, OPEN.md, notebooks/<name>.md, memories-archive.md. */
  files: string[];
  /** The folder holding each file as it was before, while kept (`AGENT_TIDY_KEPT` nights). */
  backup: string | null;
  /** When `agents.tidy.undo` put the files back. */
  undoneAt?: number;
  /** What its turn cost, as the driver reported it; absent when it did not start. */
  usage?: Usage;
}

const ITEM = /^- \[([a-z0-9]{3,12})\] (doing|waits user|waits other): (.*)$/;
const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** Whether `value` is a calendar day as YYYY-MM-DD: 2026-02-30 is not. */
export function isOpenDay(value: string): boolean {
  if (!DAY.test(value)) return false;
  const [year, month, day] = value.split('-').map(Number) as [number, number, number];
  const date = new Date(Date.UTC(year, month - 1, day));
  return date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
}

/** The refusal of a due that is no calendar day. */
export const AGENT_OPEN_DUE_REFUSAL = 'due: expected a calendar day YYYY-MM-DD, such as 2026-12-24';

/** A field as one line: no line break, and no `|`, which separates the fields. */
export function openField(value: string): string {
  return value.replace(/\s+/g, ' ').replace(/\|/g, '/').trim();
}

/** The item a line holds, or null for any other line. */
export function parseOpenItem(line: string): AgentOpenItem | null {
  const match = ITEM.exec(line.trimEnd());
  if (!match) return null;
  const [, id, state, rest] = match as unknown as [string, string, AgentOpenState, string];
  const [text = '', ...fields] = rest.split(' | ');
  const item: AgentOpenItem = { id, state, text: text.trim(), opened: '', changed: '' };
  const unknown: string[] = [];
  for (const field of fields) {
    const value = field.trim();
    const dated = /^(opened|changed) (\S+)$/.exec(value);
    const due = /^due (\S+)$/.exec(value);
    if (dated && DAY.test(dated[2]!)) item[dated[1] as 'opened' | 'changed'] = dated[2]!;
    else if (due && isOpenDay(due[1]!) && item.due === undefined) item.due = due[1]!;
    else if (value.startsWith('blocked by: ')) item.blockedBy = value.slice('blocked by: '.length).trim();
    else if (value.startsWith('see: ')) item.see = value.slice('see: '.length).trim();
    else if (value === 'stale') item.stale = true;
    else if (value) unknown.push(value);
  }
  if (unknown.length) item.text = [item.text, ...unknown].join(' / ');
  return item;
}

export function openItemLine(item: AgentOpenItem): string {
  return [
    `- [${item.id}] ${item.state}: ${openField(item.text)}`,
    ...(item.opened ? [`opened ${item.opened}`] : []),
    ...(item.changed ? [`changed ${item.changed}`] : []),
    ...(item.due ? [`due ${item.due}`] : []),
    ...(item.blockedBy ? [`blocked by: ${openField(item.blockedBy)}`] : []),
    ...(item.see ? [`see: ${openField(item.see)}`] : []),
    ...(item.stale ? ['stale'] : []),
  ].join(' | ');
}

export function parseOpenItems(file: string): AgentOpenItem[] {
  return file.split('\n').flatMap(line => parseOpenItem(line) ?? []);
}

/** The heading a new OPEN.md starts with. */
export const AGENT_OPEN_HEADER = '# Open items\n\nWhat is in progress or waiting, one line each. Closed items move to memories-archive.md.\n\n';

/** What one item says in a few words, for the messages that name it. */
export function openItemBrief(item: AgentOpenItem): string {
  const text = item.text.length > 80 ? `${item.text.slice(0, 79)}…` : item.text;
  return `[${item.id}] ${item.state}${item.changed ? `, unchanged since ${item.changed}` : ''}: ${text}`;
}

/** The refusal of a full list: what to close or merge, not a dry no. */
export function openFullMessage(path: string, items: readonly AgentOpenItem[], characters: number): string {
  const oldest = [...items].sort((a, b) => (a.changed || a.opened || '0').localeCompare(b.changed || b.opened || '0')).slice(0, 5);
  const stale = items.filter(item => item.stale).length;
  return [
    `${path} holds ${items.length} items and ${characters} characters, past what the list keeps (${AGENT_OPEN_ITEMS_MAX} items, ${AGENT_OPEN_MAX} characters); nothing was written.`,
    `Close what is done or no longer followed (boite mochi open close <id> [how]), or merge related items (boite mochi open update <id> <text covering both>, then close the other).${stale ? ` ${stale} marked stale: ask the user whether they still hold.` : ''}`,
    `Unchanged the longest: ${oldest.map(openItemBrief).join('; ')}`,
  ].join('\n');
}

export type AgentOpenChange =
  | { kind: 'add'; id: string; state: AgentOpenState; text: string; due?: string; blockedBy?: string; see?: string }
  /** A field left out stays; `null` clears `due`, `blockedBy` or `see`. */
  | { kind: 'update'; id: string; state?: AgentOpenState; text?: string; due?: string | null; blockedBy?: string | null; see?: string | null }
  | { kind: 'close'; id: string; reason?: string }
  | { kind: 'stale'; id: string };

export type AgentOpenChanged =
  | { file: string; item: AgentOpenItem; archived?: string }
  | { refused: string; field: 'id' | 'text' | 'due' };

/**
 * OPEN.md after one change, `file` being its text ('' when there is none):
 * an item added after the last one, updated or marked stale in place, or
 * closed, which removes its line and gives the dated line `memories-archive.md`
 * gets. Refused past the caps with what to close or merge, or for an id the
 * list does not hold.
 */
export function changeOpenItems(file: string, change: AgentOpenChange, today: string, path = AGENT_OPEN_FILE): AgentOpenChanged {
  const base = file || AGENT_OPEN_HEADER;
  const lines = base.replace(/\n$/, '').split('\n');
  const at = lines.findIndex(line => parseOpenItem(line)?.id === change.id);
  const items = parseOpenItems(base);
  if (change.kind !== 'add' && at < 0) {
    return { refused: `no item ${change.id} in ${path}; boite mochi open lists them${items.length ? `: ${items.map(item => item.id).join(', ')}` : ''}`, field: 'id' };
  }
  if ((change.kind === 'add' || change.kind === 'update') && typeof change.due === 'string' && !isOpenDay(change.due)) {
    return { refused: AGENT_OPEN_DUE_REFUSAL, field: 'due' };
  }
  const fields = (item: AgentOpenItem): AgentOpenItem => {
    const cut = (value: string, max: number) => openField(value).slice(0, max);
    return {
      ...item, text: cut(item.text, AGENT_OPEN_TEXT_MAX),
      ...(item.blockedBy ? { blockedBy: cut(item.blockedBy, AGENT_OPEN_FIELD_MAX) } : {}),
      ...(item.see ? { see: cut(item.see, AGENT_OPEN_FIELD_MAX) } : {}),
    };
  };
  let item: AgentOpenItem;
  let archived: string | undefined;
  if (change.kind === 'add') {
    if (at >= 0) return { refused: `${path} already holds an item ${change.id}`, field: 'id' };
    if (!openField(change.text)) return { refused: 'text: the item needs a text', field: 'text' };
    item = fields({ id: change.id, state: change.state, text: change.text, opened: today, changed: today, ...(change.due ? { due: change.due } : {}), ...(change.blockedBy ? { blockedBy: change.blockedBy } : {}), ...(change.see ? { see: change.see } : {}) });
    const last = lines.reduce((found, line, index) => parseOpenItem(line) ? index : found, -1);
    lines.splice(last < 0 ? lines.length : last + 1, 0, openItemLine(item));
  } else {
    const current = parseOpenItem(lines[at]!)!;
    if (change.kind === 'close') {
      lines.splice(at, 1);
      item = current;
      const reason = change.reason ? openField(change.reason).slice(0, AGENT_OPEN_FIELD_MAX) : '';
      const { stale: _stale, ...kept } = current;
      // Dated by the day it closed, its first date, which `boite mochi recall` reads.
      archived = `- ${today} closed ${openItemLine({ ...kept, changed: '' }).slice(2)}${reason ? ` | closed: ${reason}` : ''}`;
    } else if (change.kind === 'stale') {
      item = { ...current, stale: true };
      lines[at] = openItemLine(item);
    } else {
      const { due, blockedBy, see, stale: _stale, ...rest } = current;
      const nextDue = change.due === undefined ? due : change.due ?? undefined;
      const nextBlocked = change.blockedBy === undefined ? blockedBy : change.blockedBy ?? undefined;
      const nextSee = change.see === undefined ? see : change.see ?? undefined;
      if (change.text !== undefined && !openField(change.text)) return { refused: 'text: the item needs a text', field: 'text' };
      // Any change counts as news: the stale mark goes with it.
      item = fields({ ...rest, ...(change.state ? { state: change.state } : {}), ...(change.text === undefined ? {} : { text: change.text }), changed: today, ...(nextDue ? { due: nextDue } : {}), ...(nextBlocked ? { blockedBy: nextBlocked } : {}), ...(nextSee ? { see: nextSee } : {}) });
      lines[at] = openItemLine(item);
    }
  }
  const next = `${lines.join('\n')}\n`;
  const after = parseOpenItems(next);
  // A change that shrinks the list or keeps it as long is never refused, so a full list can always be tidied.
  if (change.kind !== 'close' && change.kind !== 'stale' && next.length > (file || AGENT_OPEN_HEADER).length
    && (after.length > AGENT_OPEN_ITEMS_MAX || next.length > AGENT_OPEN_MAX)) {
    return { refused: openFullMessage(path, items, base.length), field: 'text' };
  }
  return { file: next, item, ...(archived ? { archived } : {}) };
}
