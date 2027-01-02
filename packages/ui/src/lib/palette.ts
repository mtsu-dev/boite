/*
 * The command palette's list: threads across every project and the app's own
 * commands, ranked against what is typed. Pure, so the ranking is a unit
 * test and the component only draws.
 */

import { originalSearchRange, type SearchRange } from '@boite/contracts';
import { ThreadMatcher, mergeSearchRanges, type MatchHint, type SearchText } from './palette-search';
import type { Place } from './palette-threads.svelte';

export type PaletteKind = 'thread' | 'mention' | 'project' | 'file' | 'machine' | 'command';

export interface PaletteItem {
  id: string;
  kind: PaletteKind;
  label: string;
  /** The project name for a thread, the shortcut for a command. */
  hint?: string;
  /** A slash row's shortcut, drawn as a key cap at the row's end; its `hint` stays the argument written after the name. */
  keys?: string;
  /** Extra words a query may hit. */
  keywords?: string;
  /** The second line a list may draw under the label. The palette draws none; the slash menu does. */
  description?: string;
  /** The heading a row sits under: a thread's group (`ThreadGroup`) or `bots`. Rows without one group by kind. */
  section?: string;
  /** When the row was last used: the order inside a thread group, most recent first. */
  at?: number;
  /** A colour theme's own ground and accent, drawn as its swatch. */
  swatch?: { ground: string; accent: string };
  /** The row is what is in use now, such as the colour theme: it carries a check. */
  current?: boolean;
  fields?: readonly SearchText[];
  titleRanges?: SearchRange[];
  matchHint?: MatchHint;
  /** A query that matched a folder or a command alias outside the visible label. */
  matchedText?: string;
  /** What the row draws beside its words, asked only of the rows drawn. */
  place?(): Place | null;
}

/** A text a query word may land on, and what landing there costs against the label. */
export interface SearchField {
  text: string;
  penalty?: number;
}

/** Default row limit for ranking and for sections without their own cap. */
export const PALETTE_LIMIT = 40;

function fold(text: string): string {
  return text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
}

const WORD_BREAK = /[\s\-_/.:]/;

function isWordStart(hay: string, at: number): boolean {
  return at === 0 || WORD_BREAK.test(hay.charAt(at - 1));
}

/** The next place `char` sits at a word start, at or after `from`; -1 when nowhere. */
function nextWordStart(hay: string, char: string, from: number): number {
  let at = hay.indexOf(char, from);
  while (at >= 0 && !isWordStart(hay, at)) at = hay.indexOf(char, at + 1);
  return at;
}

/**
 * How well `text` answers `query`, higher is better, null is no match. A
 * prefix beats a word start, a word start beats a substring, a substring
 * beats an abbreviation: letters in order where each one either starts a word
 * or follows the previous hit directly (`pts` for "Port the scheduler", `ftt`
 * for "Finish the trace tab"). Letters merely found somewhere in order do not
 * count, that rule matched half the list on four letters.
 */
export function scoreMatch(query: string, text: string, ranges?: SearchRange[]): number | null {
  const needle = fold(query.trim());
  if (needle.length === 0) return 0;
  const hay = fold(text);
  if (hay.startsWith(needle)) {
    ranges?.push(originalSearchRange(text, hay, 0, needle.length));
    return 100;
  }
  // Several words: each one must land on its own, the weakest decides.
  if (/\s/.test(needle)) {
    let worst = 100;
    for (const word of needle.split(/\s+/)) {
      const score = scoreMatch(word, hay);
      if (score === null) return null;
      worst = Math.min(worst, score);
    }
    return worst;
  }
  const at = hay.indexOf(needle);
  if (at >= 0) {
    ranges?.push(originalSearchRange(text, hay, at, at + needle.length));
    return (isWordStart(hay, at) ? 80 : 60) - Math.min(at, 20);
  }
  let gaps = 0;
  let last = -1;
  for (const char of needle) {
    let found = -1;
    if (last >= 0 && hay.charAt(last + 1) === char) found = last + 1;
    else {
      found = nextWordStart(hay, char, last + 1);
      if (found < 0) return null;
      if (last >= 0) gaps += 1;
    }
    ranges?.push(originalSearchRange(text, hay, found, found + char.length));
    last = found;
  }
  return Math.max(1, 30 - gaps * 3 - Math.min(last, 10));
}

/**
 * How well a row with these fields answers `query`, null when it does not. The
 * whole query may land on one field ("port the" on a title); otherwise every
 * word lands on its own field, the weakest decides, so "boite m2" finds the
 * project boite on the machine m2 and "trace boite" a thread of boite.
 */
export function scoreFields(query: string, fields: readonly SearchField[]): number | null {
  const best = (needle: string): number | null => {
    let top: number | null = null;
    for (const field of fields) {
      const score = scoreMatch(needle, field.text);
      if (score !== null) top = Math.max(top ?? -Infinity, score - (field.penalty ?? 0));
    }
    return top;
  };
  const whole = best(query);
  const words = fold(query.trim()).split(/\s+/).filter(Boolean);
  if (words.length < 2) return whole;
  let worst: number | null = Infinity;
  for (const word of words) {
    const score = best(word);
    if (score === null) { worst = null; break; }
    worst = Math.min(worst, score);
  }
  if (worst === null) return whole;
  return Math.max(whole ?? -Infinity, worst);
}

/** A row's fields: its label, then its keywords, then its hint, each a little weaker. */
function itemFields(item: PaletteItem): SearchField[] {
  return [
    { text: item.label },
    ...(item.keywords === undefined ? [] : [{ text: item.keywords, penalty: 5 }]),
    ...(item.hint === undefined ? [] : [{ text: item.hint, penalty: 10 }])
  ];
}

/** Trace the same word starts that ranked a project or command, including abbreviations. */
function showMatch(query: string, item: PaletteItem): PaletteItem {
  const title: SearchRange[] = [];
  const hidden = new Set<string>();
  const fields = itemFields(item);
  for (const word of query.trim().split(/\s+/)) {
    let best = -Infinity;
    let hit: { field: SearchField; ranges: SearchRange[] } | undefined;
    for (const field of fields) {
      const ranges: SearchRange[] = [];
      const score = scoreMatch(word, field.text, ranges);
      if (score === null || score - (field.penalty ?? 0) <= best) continue;
      best = score - (field.penalty ?? 0);
      hit = { field, ranges };
    }
    if (!hit) continue;
    if (hit.field === fields[0]) title.push(...hit.ranges);
    else if (hit.field.text === item.keywords) {
      for (const match of hit.field.text.matchAll(/\S+/g)) {
        if (hit.ranges.some(range => range.start < match.index + match[0].length && range.end > match.index)) hidden.add(match[0]);
      }
    } else hidden.add(hit.field.text);
  }
  return { ...item, titleRanges: mergeSearchRanges(title), matchedText: [...hidden].join(' ') || undefined };
}

/**
 * The rows to draw for `query`: every item that matches, best first, ties in
 * the order given. With nothing typed, the items come back as given, cut at
 * the limit, which is where the caller puts its recents.
 */
export function rankItems(query: string, items: PaletteItem[], limit = PALETTE_LIMIT): PaletteItem[] {
  if (query.trim().length === 0) return items.slice(0, limit);
  const scored: { item: PaletteItem; score: number; order: number }[] = [];
  items.forEach((item, order) => {
    const score = scoreFields(query, itemFields(item));
    if (score !== null && score >= 0) scored.push({ item, score, order });
  });
  scored.sort((a, b) => b.score - a.score || a.order - b.order);
  return scored.slice(0, limit).map((entry) => entry.item);
}

/** Where a thread stands, in the order the palette lists them: asking the user, at work, the rest by recency (`finished`, headed Recent), done, archived. */
export type ThreadGroup = 'needs' | 'running' | 'finished' | 'done' | 'archived';
/** Bots and team chats have no project and keep a heading of their own, after the projects. */
export const BOTS_SECTION = 'bots';
/** The colour themes, under the commands: a query reaches them, the resting list stays short. */
export const THEME_SECTION = 'theme';
/** Every heading the palette draws, in its one order, typed or not. */
export const SECTION_ORDER: readonly string[] = ['needs', 'running', 'finished', 'done', 'archived', 'project', 'machine', BOTS_SECTION, 'command', THEME_SECTION, 'file'];

/**
 * A thread's group. Done wins over archived, since the core keeps a thread marked done among its archived ones with
 * the date it was done; archived wins over what it is doing. `state` is the row's state as every list
 * reads it (lib/thread-state.ts): one that waits for the user's answer or approval needs them, as the list's
 * "Needs you" says; at work covers a turn under way, a queued one and work left in the background; a turn its agent
 * ended unread wears Done in the lists, so it stands under Done here too; a failure and a thread at rest go under
 * Recent.
 */
export function threadGroup(thread: { archived?: boolean; doneAt?: number | null }, state: string | null): ThreadGroup {
  if (thread.doneAt != null) return 'done';
  if (thread.archived) return 'archived';
  if (state === 'done') return 'done';
  if (state === 'waiting') return 'needs';
  return state === null || state === 'error' || state === 'interrupted' ? 'finished' : 'running';
}

/** The most rows a heading holds with nothing typed: the list opens short. Archived threads, projects, files, machines and colour themes wait for a query. */
export const RESTING_ROWS: Readonly<Record<string, number>> = { needs: 8, running: 8, finished: 6, done: 3, archived: 0, project: 0, file: 0, machine: 0, [BOTS_SECTION]: 3, command: 50, [THEME_SECTION]: 0 };
/** The most rows a heading holds under a query, so no group pushes the ones after it out of reach. */
export const MATCHED_ROWS: Readonly<Record<string, number>> = { needs: 8, running: 8, finished: 8, done: 6, archived: 6, project: 6, file: 6, machine: 6, [BOTS_SECTION]: 6, [THEME_SECTION]: 8 };

/** A thread row that names the conversation which started it. */
function handedOut({ fields }: Ranked): boolean {
  return fields?.some((field) => field.field === 'parent') ?? false;
}

interface Ranked { item: PaletteItem; score: number; order: number; fields: readonly SearchText[] | undefined }

function bestFirst(a: Ranked, b: Ranked): number { return b.score - a.score || a.order - b.order; }

/** At an equal match, a conversation comes before the threads it handed work to (its subagents, a council's members):
 * their prompts are newer than it, and the row to open is the one they report to. */
function threadsFirst(a: Ranked, b: Ranked): number {
  return (a.fields && b.fields ? b.score - a.score || Number(handedOut(a)) - Number(handedOut(b)) : 0)
    || (b.item.at ?? 0) - (a.item.at ?? 0) || a.order - b.order;
}

/** Puts `row` in its place among the `most` first: a heading draws eight of the thousands that match. */
function place(rows: Ranked[], row: Ranked, most: number, compare: (a: Ranked, b: Ranked) => number): void {
  let at = rows.length;
  while (at > 0 && compare(row, rows[at - 1]!) < 0) at--;
  if (at >= most) return;
  rows.splice(at, 0, row);
  if (rows.length > most) rows.pop();
}

/**
 * The palette's list: threads at work, then finished, done and archived ones, then the projects, the bots and the
 * commands. A thread group runs most recent first until a query orders its threads by match quality; a group that
 * only holds near misses, a letter away, comes after the groups that hold the words typed.
 */
export function paletteSections(query: string, items: readonly PaletteItem[], projectScope = false): PaletteSection[] {
  const typed = query.trim().length > 0;
  const caps = typed ? MATCHED_ROWS : RESTING_ROWS;
  const matcher = typed ? new ThreadMatcher(query) : null;
  const sections = new Map<string, { kind: PaletteKind; rows: Ranked[]; total: number }>();
  items.forEach((item, order) => {
    const fields = matcher ? item.fields : undefined;
    const score = !matcher ? 0 : fields ? matcher.score(fields) : scoreFields(query, itemFields(item));
    if (score == null || score < 0) return;
    const id = item.section ?? item.kind;
    const section = sections.get(id) ?? { kind: item.kind, rows: [], total: 0 };
    sections.set(id, section);
    section.total++;
    place(section.rows, { item, score, order, fields }, projectScope ? PALETTE_LIMIT : caps[id] ?? PALETTE_LIMIT, section.kind === 'thread' ? threadsFirst : bestFirst);
  });
  const out: PaletteSection[] = [];
  const guessed = new Set<PaletteSection>();
  for (const id of [...SECTION_ORDER, ...[...sections.keys()].filter((key) => !SECTION_ORDER.includes(key))]) {
    const section = sections.get(id);
    if (!section || section.rows.length === 0) continue;
    const rows = section.rows.map(({ item, fields }) => {
      if (matcher && fields) return { ...item, ...matcher.match(fields) };
      return typed && (item.kind === 'command' || item.kind === 'project') ? showMatch(query, item) : item;
    });
    const drawn = { id, kind: section.kind, items: rows, ...(section.total > rows.length ? { more: section.total - rows.length } : {}) };
    out.push(drawn);
    if (matcher && section.rows.every(({ fields }) => fields && matcher.guessed(fields))) guessed.add(drawn);
  }
  const last = out.findLast((section) => section.kind === 'thread' && !guessed.has(section));
  if (last) {
    const late = out.slice(0, out.indexOf(last)).filter((section) => guessed.has(section));
    for (const section of late) out.splice(out.indexOf(section), 1);
    out.splice(out.indexOf(last) + 1, 0, ...late);
  }
  // A query that is a row's whole name, such as a command's label typed out, puts that row first: Enter runs it.
  const exact = typed ? fold(query.trim()) : '';
  const at = exact ? out.findIndex((section) => section.items.some((item) => fold(item.label) === exact)) : -1;
  if (at > 0 || (at === 0 && fold(out[0]!.items[0]!.label) !== exact)) {
    const [section] = out.splice(at, 1);
    const item = section!.items.find((row) => fold(row.label) === exact)!;
    out.unshift({ ...section!, items: [item, ...section!.items.filter((row) => row !== item)] });
  }
  return out;
}

export interface PaletteSection {
  /** The rows' `section`, or their kind for rows without one. */
  id: string;
  kind: PaletteKind;
  items: PaletteItem[];
  /** The rows the heading's cap left out: its heading counts them, and a query finds them. */
  more?: number;
}
