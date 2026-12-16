import { appendFileSync, existsSync, readdirSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import type { SpliceFrom } from '../types.ts';

/**
 * A session compacted in the background takes what came after its fork as it
 * happened: the source session's transcript entries after the fork entry, tool
 * calls and results whole, are appended to the compacted session's transcript,
 * the first one re-parented onto its last entry and all of them renamed to it.
 * The CLI that resumes the compacted session then reads them as its own
 * history, where a text tail would cut every tool output down to a line.
 *
 * Read before the CLI resumes the copy, with no CLI writing either file: the
 * copy's ended with its compaction, and the source's with the turn or the run a
 * step swap ended (the CLI 2.1.347 wrote the batch's results before that
 * run's result). The note of the hook that ended such a run stays out: it is
 * the swap's, not the work's. Anything unexpected (a file missing, the fork entry not on
 * the source's chain, a tool call without its result) splices nothing, and the
 * caller sends the text tail instead.
 */

interface Entry {
  type: string;
  uuid: string;
  parentUuid: string | null;
  isSidechain?: boolean;
  sessionId?: string;
  message?: { role?: string; content?: unknown };
  attachment?: { type?: string };
}

/** Entry types on a session's chain; the others are the session's metadata. */
const CHAIN = new Set(['user', 'assistant', 'attachment', 'system']);
const SESSION_ID = /^[A-Za-z0-9_-]{1,128}$/;

/** The Claude configuration folder of an account: its `CLAUDE_CONFIG_DIR`, else the user's. */
export function claudeConfigDir(env: Record<string, string | undefined>): string {
  return env['CLAUDE_CONFIG_DIR'] || process.env['CLAUDE_CONFIG_DIR'] || join(homedir(), '.claude');
}

/** The transcript of session `id` under `configDir`: in the folder named after `cwd`, else in any project folder. */
export function transcriptFile(configDir: string, cwd: string, id: string): string | null {
  if (!SESSION_ID.test(id)) return null;
  const projects = join(configDir, 'projects');
  const named = join(projects, cwd.replace(/[^A-Za-z0-9]/g, '-'), `${id}.jsonl`);
  if (existsSync(named)) return named;
  let folders: string[];
  try { folders = readdirSync(projects); } catch { return null; }
  for (const folder of folders) {
    const file = join(projects, folder, `${id}.jsonl`);
    if (existsSync(file)) return file;
  }
  return null;
}

/** `spliceTail` under the account's configuration folder (`DriverCapabilities.spliceTail`); a read or write error splices nothing. */
export function spliceClaudeTail(accountEnv: Record<string, string | undefined>, cwd: string, from: SpliceFrom, into: string): boolean {
  try { return spliceTail(claudeConfigDir(accountEnv), cwd, from, into); } catch { return false; }
}

/**
 * Appends the source's tail to session `into`. True when the compacted
 * session holds the tail, already or now, or there is none; false when
 * nothing was written and the text tail must go instead.
 */
export function spliceTail(configDir: string, cwd: string, from: SpliceFrom, into: string): boolean {
  const sourceFile = transcriptFile(configDir, cwd, from.sessionId);
  const intoFile = transcriptFile(configDir, cwd, into);
  if (sourceFile === null || intoFile === null || sourceFile === intoFile) return false;
  const tail = tailAfter(readFileSync(sourceFile, 'utf8'), from.entry);
  if (tail === null || !paired(tail)) return false;
  if (tail.length === 0) return true;
  const text = readFileSync(intoFile, 'utf8');
  const entries = chainEntries(text, 0);
  if (entries.some(entry => entry.uuid === tail[0]!.uuid)) return true;
  const leaf = entries.findLast(entry => entry.isSidechain !== true);
  if (leaf === undefined) return false;
  // The tail is one chain: each entry hangs on the one before it, the first on the compacted session's last.
  const lines = tail.map((entry, index) => JSON.stringify({ ...entry, parentUuid: index === 0 ? leaf.uuid : tail[index - 1]!.uuid, sessionId: into }));
  appendFileSync(intoFile, `${text.length > 0 && !text.endsWith('\n') ? '\n' : ''}${lines.join('\n')}\n`);
  return true;
}

/** The chain entries after `entry` up to the session's last one, the stop notes left out; null when that chain does not pass through it. */
export function tailAfter(text: string, entry: string): Entry[] | null {
  // Only what follows the fork entry is parsed: a long transcript is mostly before it.
  const at = text.indexOf(`"uuid":"${entry}"`);
  if (at < 0) return null;
  const entries = chainEntries(text, text.lastIndexOf('\n', at) + 1);
  const byId = new Map(entries.map(item => [item.uuid, item]));
  if (!byId.has(entry)) return null;
  const leaf = entries.findLast(item => item.isSidechain !== true);
  const path: Entry[] = [];
  for (let current = leaf; current !== undefined && current.uuid !== entry; current = current.parentUuid === null ? undefined : byId.get(current.parentUuid)) {
    path.push(current);
    if (current.parentUuid === null || !byId.has(current.parentUuid)) return null;
  }
  return path.reverse().filter(item => item.attachment?.type !== 'hook_stopped_continuation');
}

/** Every tool call of the tail has its result there, and every result its call. */
function paired(tail: Entry[]): boolean {
  const calls = new Set<string>();
  const results = new Set<string>();
  for (const entry of tail) {
    const content = entry.message?.content;
    if (!Array.isArray(content)) continue;
    for (const block of content as { type?: string; id?: string; tool_use_id?: string }[]) {
      if (block.type === 'tool_use' && typeof block.id === 'string') calls.add(block.id);
      if (block.type === 'tool_result' && typeof block.tool_use_id === 'string') results.add(block.tool_use_id);
    }
  }
  return calls.size === results.size && [...calls].every(id => results.has(id));
}

/** The chain entries of a transcript from offset `start`, in file order; a line that does not parse is skipped. */
function chainEntries(text: string, start: number): Entry[] {
  const entries: Entry[] = [];
  for (const line of text.slice(start).split('\n')) {
    if (line.length === 0) continue;
    let value: unknown;
    try { value = JSON.parse(line); } catch { continue; }
    if (typeof value !== 'object' || value === null) continue;
    const item = value as Partial<Entry>;
    if (typeof item.type !== 'string' || !CHAIN.has(item.type) || typeof item.uuid !== 'string') continue;
    entries.push({ ...item, parentUuid: typeof item.parentUuid === 'string' ? item.parentUuid : null } as Entry);
  }
  return entries;
}
