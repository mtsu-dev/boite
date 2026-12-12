/**
 * Announcements: short messages from the Boite team (news, a release, a
 * warning) that every app shows behind one button with an unread dot
 * (docs/internals/announcements.md). The team publishes one public JSON file
 * on the `announcements` branch of the repository; each core fetches it,
 * keeps the items that apply to its build and remembers which ones were read.
 *
 * The validator below is the only one: the core reads the fetched file with
 * it, and `scripts/ci/announce.ts` checks the file before the publishing
 * workflow pushes it. This file imports nothing at run time, so that script
 * runs from a sparse checkout without installing the workspace.
 */

import type { BuildKind } from './experiments';
import type { Timestamp } from './ids';
import type { PolicyKey } from './policy';

// The contracts build has no DOM or Node types; both exist in every runtime that loads this file.
declare const URL: new (value: string) => { protocol: string };
declare const TextEncoder: new () => { encode(value: string): { length: number } };

/** Where every core reads the list, unless `BOITE_ANNOUNCEMENTS_URL` names another file. */
export const ANNOUNCEMENTS_URL = 'https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json';
/** The format this build reads; a file of another version is refused whole. */
export const ANNOUNCEMENTS_VERSION = 1;
/** The bounds of the file and of each item, in bytes for the file and characters for the texts. */
export const ANNOUNCEMENT_LIMITS = { fileBytes: 256 * 1024, items: 100, id: 80, title: 120, body: 4000, url: 2000, markRead: 200 } as const;
export const ANNOUNCEMENT_CHANNELS = ['stable', 'nightly'] as const;
export type AnnouncementChannel = (typeof ANNOUNCEMENT_CHANNELS)[number];

export interface AnnouncementText {
  title: string;
  /** Plain text; a line break is a line break. Never HTML or Markdown. */
  body: string;
}

export interface Announcement {
  /** Unique in the file: the date and a slug of the title, `2026-12-04-release`. */
  id: string;
  /** When it was published, an ISO date; the list is newest first. */
  at: string;
  /** The update channels it is for; absent means both. */
  channels?: AnnouncementChannel[];
  /** The oldest and newest version it is for, inclusive, in semver order (a prerelease comes before its release). */
  minVersion?: string;
  maxVersion?: string;
  /** An ISO date after which no app shows it. */
  expires?: string;
  /** One https link the app opens in the system browser. */
  url?: string;
  /** English is required; another language the app speaks falls back to English when absent. */
  text: { en: AnnouncementText } & Record<string, AnnouncementText>;
}

export interface AnnouncementsFile {
  version: typeof ANNOUNCEMENTS_VERSION;
  items: Announcement[];
}

/** An item as a client lists it, with whether this core's owner or one of its devices read it. */
export interface ListedAnnouncement extends Announcement {
  read: boolean;
}

export interface VersionSection {
  heading: string;
  changes: string[];
}

/** Plain text bundled with the core. An empty set of changes produces no note. */
export interface VersionNote {
  version: string;
  at: string;
  text: { en: VersionSection[] };
}

export interface ListedVersionNote extends VersionNote {
  current: boolean;
  read: boolean;
}

export const versionNoteId = (version: string): string => `version:${version}`;

export interface AnnouncementsState {
  /** Notes from installed versions, newest first. Only the current build may be unread. */
  versions?: ListedVersionNote[];
  /** The items that apply to this build (channel, version bounds, not expired), newest first. */
  items: ListedAnnouncement[];
  /** When the list was last fetched successfully; null before the first success. */
  fetchedAt: Timestamp | null;
  /** Why the last fetch failed, or null when it succeeded. The cached list stays. */
  error: string | null;
  /** The admin policy forbids update checks, so nothing is fetched: the key and the refusal's text. */
  blocked: { policy: PolicyKey; message: string } | null;
}

export interface AnnouncementsRpcMethods {
  /**
   * The list for this build. The first call starts the first fetch; the core
   * then fetches at most every 6 hours while a client that asked is connected.
   * Answers at once with the cached list; `announcements.changed` follows a fetch.
   */
  'announcements.list': { params: Record<string, never>; result: AnnouncementsState };
  /** Only a known version and an interface language. The core supplies the text and model. */
  'announcements.translate': { params: { version: string; locale: 'fr' }; result: VersionSection[] };
  /** Marks these ids read; ids of no listed item are ignored. */
  'announcements.markRead': { params: { ids: string[]; undo?: boolean }; result: AnnouncementsState };
}

export interface AnnouncementsRpcEvents {
  /** The list or its read state changed. */
  'announcements.changed': AnnouncementsState;
}

/** What `checkAnnouncements` keeps of a file, and why it dropped the rest. */
export interface AnnouncementsCheck {
  /** The items that passed, in file order. */
  items: Announcement[];
  /** One line per problem, naming the field and the value expected. */
  problems: string[];
  /** The file itself is unusable (not JSON, too large, wrong version): no item is kept. */
  fatal: boolean;
}

const ID = /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/;
const ISO_DATE = /^\d{4}-\d{2}-\d{2}(?:T\d{2}:\d{2}(?::\d{2}(?:\.\d{1,3})?)?(?:Z|[+-]\d{2}:\d{2}))?$/;
const LANGUAGE = /^[a-z]{2}(?:-[A-Z]{2})?$/;
const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/;
/** Control characters other than a line break or a tab, which no text needs. */
const CONTROL = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u2028\u2029]/;
const TITLE_CONTROL = /[\u0000-\u001f\u007f-\u009f\u2028\u2029]/;

/** CI and the on-disk history share the same bounds. Keep only display fields. */
export function versionNote(value: unknown): VersionNote | null {
  const note = value as Partial<VersionNote> | null;
  if (typeof note?.version !== 'string' || !SEMVER.test(note.version) || versionNoteId(note.version).length > ANNOUNCEMENT_LIMITS.id
    || typeof note.at !== 'string' || !ISO_DATE.test(note.at) || !Number.isFinite(Date.parse(note.at))) return null;
  const en = noteSections(note.text?.en);
  return en ? { version: note.version, at: note.at, text: { en } } : null;
}

/** A translation keeps the same headings and line counts, with room for longer words. */
export function noteSections(value: unknown, source?: VersionSection[]): VersionSection[] | null {
  if (!Array.isArray(value) || !value.length || value.length > 8 || (source && value.length !== source.length)) return null;
  const line = (s: unknown, max: number): s is string => typeof s === 'string' && s.length <= max && !!s.trim() && !TITLE_CONTROL.test(s);
  const result: VersionSection[] = [];
  let count = 0;
  for (const [i, section] of value.entries()) {
    if (!line(section?.heading, source ? 80 : 40) || !Array.isArray(section.changes) || !section.changes.length
      || (source && section.changes.length !== source[i]?.changes.length)
      || (count += section.changes.length) > 16 || !section.changes.every((s: unknown) => line(s, source ? 360 : 180))) return null;
    result.push({ heading: section.heading, changes: [...section.changes] });
  }
  return result;
}

const length = (text: string): number => [...text].length;
const shown = (value: unknown): string => {
  if (typeof value === 'string') return JSON.stringify(value.length > 40 ? `${value.slice(0, 40)}...` : value);
  if (Array.isArray(value)) return 'an array';
  if (value === null) return 'null';
  return typeof value === 'object' ? 'an object' : String(value);
};

/** Whether a string is an ISO date (`2026-12-04` or a full timestamp) of a real day. */
export function isAnnouncementDate(value: unknown): value is string {
  if (typeof value !== 'string' || !ISO_DATE.test(value) || !Number.isFinite(Date.parse(value))) return false;
  const day = value.slice(0, 10);
  const date = new Date(day);
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0, 10) === day;
}

function announcementVersion(value: string): RegExpExecArray | null {
  const match = SEMVER.exec(value);
  if (match?.[4]?.split('.').some(part => /^0\d+$/.test(part))) return null;
  return match;
}

/** Semver has no upper bound for numeric components. */
function compareDigits(a: string, b: string): number {
  return Math.sign(a.length - b.length) || (a === b ? 0 : a < b ? -1 : 1);
}

/** Semver precedence of two versions, or null when either is not semver. */
export function compareAnnouncementVersions(a: string, b: string): number | null {
  const left = announcementVersion(a);
  const right = announcementVersion(b);
  if (!left || !right) return null;
  for (let index = 1; index <= 3; index += 1) {
    const difference = compareDigits(left[index]!, right[index]!);
    if (difference !== 0) return difference;
  }
  const [pa, pb] = [left[4], right[4]];
  if (pa === undefined || pb === undefined) return pa === pb ? 0 : pa === undefined ? 1 : -1;
  const [xs, ys] = [pa.split('.'), pb.split('.')];
  for (let index = 0; index < Math.max(xs.length, ys.length); index += 1) {
    const [x, y] = [xs[index], ys[index]];
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    const [nx, ny] = [/^\d+$/.test(x), /^\d+$/.test(y)];
    if (nx && ny && x !== y) return compareDigits(x, y);
    if (nx !== ny) return nx ? -1 : 1;
    if (!nx && x !== y) return x < y ? -1 : 1;
  }
  return 0;
}

/** The problems of one item, each naming its field under `at` (`items[3]`). */
function itemProblems(raw: unknown, at: string): string[] {
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return [`${at} is ${shown(raw)}; expected an object`];
  const item = raw as Record<string, unknown>;
  const problems: string[] = [];
  const bad = (field: string, expected: string): void => { problems.push(`${at}.${field} is ${shown(item[field])}; expected ${expected}`); };
  if (typeof item.id !== 'string' || !ID.test(item.id) || item.id.length > ANNOUNCEMENT_LIMITS.id) {
    bad('id', `lowercase letters, digits and inner dashes, at most ${ANNOUNCEMENT_LIMITS.id} characters`);
  }
  if (!isAnnouncementDate(item.at)) bad('at', 'an ISO date such as "2026-12-04" or "2026-12-04T09:00:00Z"');
  if (item.channels !== undefined) {
    const channels = item.channels;
    if (!Array.isArray(channels) || channels.length === 0 || channels.some(channel => !(ANNOUNCEMENT_CHANNELS as readonly unknown[]).includes(channel))
      || new Set(channels).size !== channels.length) {
      bad('channels', `a non-empty list of distinct values among ${ANNOUNCEMENT_CHANNELS.map(channel => `"${channel}"`).join(', ')}, or no field for both`);
    }
  }
  for (const field of ['minVersion', 'maxVersion'] as const) {
    if (item[field] !== undefined && (typeof item[field] !== 'string' || announcementVersion(item[field]) === null)) bad(field, 'a semver version such as "2.1.0"');
  }
  if (typeof item.minVersion === 'string' && typeof item.maxVersion === 'string' && (compareAnnouncementVersions(item.minVersion, item.maxVersion) ?? 0) > 0) {
    bad('maxVersion', `a version at or after minVersion ${item.minVersion}`);
  }
  if (item.expires !== undefined && !isAnnouncementDate(item.expires)) bad('expires', 'an ISO date such as "2026-12-31"');
  if (item.url !== undefined && !announcementUrl(item.url)) bad('url', `an https:// address of at most ${ANNOUNCEMENT_LIMITS.url} characters`);
  const text = item.text;
  if (typeof text !== 'object' || text === null || Array.isArray(text)) {
    bad('text', 'an object with an "en" entry: { "en": { "title": "...", "body": "..." } }');
    return problems;
  }
  const texts = text as Record<string, unknown>;
  if (!Object.hasOwn(texts, 'en')) problems.push(`${at}.text.en is missing; expected { "title": "...", "body": "..." } in English`);
  for (const [language, entry] of Object.entries(texts)) {
    const where = `${at}.text.${language}`;
    if (!LANGUAGE.test(language)) { problems.push(`${at}.text has the key ${shown(language)}; expected a language code such as "en" or "fr"`); continue; }
    if (typeof entry !== 'object' || entry === null || Array.isArray(entry)) { problems.push(`${where} is ${shown(entry)}; expected { "title": "...", "body": "..." }`); continue; }
    const { title, body } = entry as Record<string, unknown>;
    if (typeof title !== 'string' || title.trim() === '' || length(title) > ANNOUNCEMENT_LIMITS.title || TITLE_CONTROL.test(title)) {
      problems.push(`${where}.title is ${typeof title === 'string' && length(title) > ANNOUNCEMENT_LIMITS.title ? `${length(title)} characters` : shown(title)}; expected one line of 1 to ${ANNOUNCEMENT_LIMITS.title} characters`);
    }
    if (typeof body !== 'string' || body.trim() === '' || length(body) > ANNOUNCEMENT_LIMITS.body || CONTROL.test(body)) {
      problems.push(`${where}.body is ${typeof body === 'string' && length(body) > ANNOUNCEMENT_LIMITS.body ? `${length(body)} characters` : shown(body)}; expected plain text of 1 to ${ANNOUNCEMENT_LIMITS.body} characters`);
    }
  }
  return problems;
}

/** An https address within the length bound, or false. */
export function announcementUrl(value: unknown): value is string {
  if (typeof value !== 'string' || value.length > ANNOUNCEMENT_LIMITS.url
      || !/^https:\/\/[^/\\]/.test(value) || /[\s\\]/.test(value) || TITLE_CONTROL.test(value)) return false;
  try { return new URL(value).protocol === 'https:'; } catch { return false; }
}

/** Only the fields this build knows, so a newer file's extra fields never reach a client. */
function known(item: Record<string, unknown>): Announcement {
  const texts: Record<string, AnnouncementText> = {};
  for (const [language, entry] of Object.entries(item.text as Record<string, AnnouncementText>)) texts[language] = { title: entry.title, body: entry.body };
  return {
    id: item.id as string,
    at: item.at as string,
    ...(item.channels === undefined ? {} : { channels: [...item.channels as AnnouncementChannel[]] }),
    ...(item.minVersion === undefined ? {} : { minVersion: item.minVersion as string }),
    ...(item.maxVersion === undefined ? {} : { maxVersion: item.maxVersion as string }),
    ...(item.expires === undefined ? {} : { expires: item.expires as string }),
    ...(item.url === undefined ? {} : { url: item.url as string }),
    text: texts as Announcement['text'],
  };
}

/**
 * Reads an announcements file, given as its text or as parsed JSON. A bad
 * file keeps nothing; a bad item is dropped alone, as is the second item of
 * an id, and every problem names its field and the value expected.
 */
export function checkAnnouncements(input: unknown, file = 'announcements.json'): AnnouncementsCheck {
  const fatal = (problem: string): AnnouncementsCheck => ({ items: [], problems: [`${file}: ${problem}`], fatal: true });
  let raw = input;
  if (typeof input === 'string') {
    const bytes = new TextEncoder().encode(input).length;
    if (bytes > ANNOUNCEMENT_LIMITS.fileBytes) return fatal(`the file is ${bytes} bytes; expected at most ${ANNOUNCEMENT_LIMITS.fileBytes}`);
    try { raw = JSON.parse(input); } catch (error) { return fatal(`not JSON (${error instanceof Error ? error.message : String(error)}); expected { "version": 1, "items": [...] }`); }
  }
  if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return fatal(`the file is ${shown(raw)}; expected { "version": 1, "items": [...] }`);
  const top = raw as Record<string, unknown>;
  if (top.version !== ANNOUNCEMENTS_VERSION) return fatal(`version is ${shown(top.version)}; expected ${ANNOUNCEMENTS_VERSION}`);
  if (!Array.isArray(top.items)) return fatal(`items is ${shown(top.items)}; expected an array`);
  if (top.items.length > ANNOUNCEMENT_LIMITS.items) return fatal(`items holds ${top.items.length} entries; expected at most ${ANNOUNCEMENT_LIMITS.items}`);
  const items: Announcement[] = [];
  const problems: string[] = [];
  const ids = new Set<string>();
  top.items.forEach((entry, index) => {
    const at = `items[${index}]`;
    const found = itemProblems(entry, at);
    const id = (entry as { id?: unknown } | null)?.id;
    if (found.length === 0 && ids.has(id as string)) found.push(`${at}.id is ${shown(id)}; expected an id no earlier item has`);
    if (found.length > 0) { problems.push(...found.map(problem => `${file}: ${problem}`)); return; }
    ids.add(id as string);
    items.push(known(entry as Record<string, unknown>));
  });
  return { items, problems, fatal: false };
}

/** The channel a build follows: a Release is on stable, a Nightly on nightly; a Dev build reads both. */
export function announcementChannelsOf(kind: BuildKind): readonly AnnouncementChannel[] {
  return kind === 'release' ? ['stable'] : kind === 'nightly' ? ['nightly'] : ANNOUNCEMENT_CHANNELS;
}

/**
 * Whether an item applies to a build: one of its channels, within its version
 * bounds, before it expires. A bound against a version that is not semver
 * keeps the item out.
 */
export function announcementApplies(item: Announcement, build: { kind: BuildKind; version: string; now: number }): boolean {
  if (item.channels && !announcementChannelsOf(build.kind).some(channel => item.channels!.includes(channel))) return false;
  if (item.minVersion !== undefined && (compareAnnouncementVersions(build.version, item.minVersion) ?? -1) < 0) return false;
  if (item.maxVersion !== undefined && (compareAnnouncementVersions(build.version, item.maxVersion) ?? 1) > 0) return false;
  if (item.expires !== undefined && Date.parse(item.expires) <= build.now) return false;
  return true;
}

/** Newest first, then by id so two items of one day keep one order. */
export function newestAnnouncementsFirst<T extends Announcement>(items: readonly T[]): T[] {
  return [...items].sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

/** What is wrong with `announcements.markRead`'s params, naming the field, or null. */
export function markReadProblem(params: unknown): { message: string; field: string } | null {
  const undo = (params as { undo?: unknown } | null)?.undo;
  if (undo !== undefined && typeof undo !== 'boolean') return { message: 'announcements.markRead: undo must be a boolean', field: 'undo' };
  const ids = (params as { ids?: unknown } | null | undefined)?.ids;
  if (!Array.isArray(ids) || ids.length > ANNOUNCEMENT_LIMITS.markRead) {
    return { message: `announcements.markRead: ids must be an array of at most ${ANNOUNCEMENT_LIMITS.markRead} announcement ids`, field: 'ids' };
  }
  const index = ids.findIndex(id => typeof id !== 'string' || id.length === 0 || id.length > ANNOUNCEMENT_LIMITS.id);
  if (index >= 0) return { message: `announcements.markRead: ids[${index}] must be an announcement id of 1 to ${ANNOUNCEMENT_LIMITS.id} characters`, field: `ids[${index}]` };
  return null;
}

/** The text in `language`, else in English. */
export function announcementText(item: Announcement, language: string): AnnouncementText {
  return item.text[language] ?? item.text.en;
}
