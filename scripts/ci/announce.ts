/**
 * Checks and extends the announcements file the app reads
 * (docs/internals/announcements.md), with the validator every core uses.
 *
 *   bun scripts/ci/announce.ts check <file>
 *   bun scripts/ci/announce.ts add <file> --title <en> --body <en> [--id <id>]
 *     [--title-fr <fr> --body-fr <fr>] [--channels stable,nightly] [--url https://...]
 *     [--expires <ISO date>] [--min-version <v>] [--max-version <v>] [--at <ISO date>]
 *
 * `check` fails on any problem, a dropped item included: what is pushed is
 * read whole by every app. `add` appends one item, checks the result, writes
 * it and prints the new id alone. `--body` reads `\n` as a line break, since a
 * workflow input is one line.
 *
 * It imports the contract's file alone, which has no run-time import, so the
 * publishing workflow runs it from a sparse checkout without installing.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import {
  ANNOUNCEMENT_CHANNELS, ANNOUNCEMENT_LIMITS, ANNOUNCEMENTS_VERSION, checkAnnouncements,
  type Announcement, type AnnouncementChannel,
} from '../../packages/contracts/src/announcements.ts';

export class AnnounceError extends Error {}

/** `2026-12-04-boite-2-1-is-out`: the day and the English title, in the id's alphabet and length. */
export function announcementId(at: string, title: string): string {
  const day = at.slice(0, 10);
  const slug = title.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
  const id = `${day}-${slug}`.slice(0, ANNOUNCEMENT_LIMITS.id).replace(/-+$/, '');
  return id;
}

/** The problems of a whole file: every one, a dropped item included. */
export function fileProblems(text: string, name: string): string[] {
  return checkAnnouncements(text, name).problems;
}

export interface NewAnnouncement {
  id?: string;
  at?: string;
  title: string;
  body: string;
  titleFr?: string;
  bodyFr?: string;
  channels?: string;
  url?: string;
  expires?: string;
  minVersion?: string;
  maxVersion?: string;
}

const blank = (value: string | undefined): value is undefined => value === undefined || value.trim() === '';
const lines = (value: string): string => value.replace(/\\n/g, '\n');

/** The file with one item appended, checked; throws naming each problem. */
export function appendAnnouncement(text: string, entry: NewAnnouncement, name: string, now = new Date()): { text: string; id: string } {
  const before = fileProblems(text, name);
  if (before.length > 0) throw new AnnounceError(before.join('\n'));
  const file = JSON.parse(text) as { version: number; items: Announcement[] };
  const at = blank(entry.at) ? now.toISOString().replace(/\.\d{3}Z$/, 'Z') : entry.at.trim();
  if (blank(entry.title) || blank(entry.body)) throw new AnnounceError('--title and --body are required: the English title and body');
  if (blank(entry.titleFr) !== blank(entry.bodyFr)) throw new AnnounceError('--title-fr and --body-fr go together: give both or neither');
  const id = blank(entry.id) ? announcementId(at, entry.title) : entry.id.trim();
  const channels = blank(entry.channels) ? undefined : entry.channels.split(',').map(channel => channel.trim()).filter(Boolean);
  // Both channels is the same as none: the field stays out.
  const both = channels !== undefined && ANNOUNCEMENT_CHANNELS.every(channel => channels.includes(channel)) && channels.length === ANNOUNCEMENT_CHANNELS.length;
  const item: Announcement = {
    id,
    at,
    ...(channels === undefined || both ? {} : { channels: channels as AnnouncementChannel[] }),
    ...(blank(entry.minVersion) ? {} : { minVersion: entry.minVersion.trim() }),
    ...(blank(entry.maxVersion) ? {} : { maxVersion: entry.maxVersion.trim() }),
    ...(blank(entry.expires) ? {} : { expires: entry.expires.trim() }),
    ...(blank(entry.url) ? {} : { url: entry.url.trim() }),
    text: {
      en: { title: entry.title.trim(), body: lines(entry.body).trim() },
      ...(blank(entry.titleFr) ? {} : { fr: { title: entry.titleFr.trim(), body: lines(entry.bodyFr!).trim() } }),
    },
  };
  const next = { version: ANNOUNCEMENTS_VERSION, items: [...file.items, item] };
  const written = `${JSON.stringify(next, null, 2)}\n`;
  const after = fileProblems(written, name);
  if (after.length > 0) throw new AnnounceError(after.join('\n'));
  return { text: written, id };
}

const FLAGS: Record<string, keyof NewAnnouncement> = {
  '--id': 'id', '--at': 'at', '--title': 'title', '--body': 'body', '--title-fr': 'titleFr', '--body-fr': 'bodyFr',
  '--channels': 'channels', '--url': 'url', '--expires': 'expires', '--min-version': 'minVersion', '--max-version': 'maxVersion',
};

export function parseFlags(args: readonly string[]): NewAnnouncement {
  const entry: Partial<Record<keyof NewAnnouncement, string>> = {};
  for (let index = 0; index < args.length; index += 2) {
    const key = FLAGS[args[index]!];
    if (!key) throw new AnnounceError(`unknown flag ${args[index]}; expected one of ${Object.keys(FLAGS).join(', ')}`);
    if (args[index + 1] === undefined) throw new AnnounceError(`${args[index]} needs a value`);
    entry[key] = args[index + 1];
  }
  return entry as NewAnnouncement;
}

function main(args: string[]): number {
  const [command, file, ...rest] = args;
  if ((command !== 'check' && command !== 'add') || !file) {
    console.error('usage: bun scripts/ci/announce.ts check <file> | add <file> --title <en> --body <en> [flags]');
    return 2;
  }
  try {
    const text = readFileSync(file, 'utf8');
    if (command === 'check') {
      const problems = fileProblems(text, file);
      for (const problem of problems) console.error(problem);
      if (problems.length > 0) return 1;
      console.error(`${file}: ${checkAnnouncements(text, file).items.length} items, all valid`);
      return 0;
    }
    const { text: next, id } = appendAnnouncement(text, parseFlags(rest), file);
    writeFileSync(file, next);
    console.log(id);
    return 0;
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    return 1;
  }
}

if (import.meta.main) process.exit(main(process.argv.slice(2)));
