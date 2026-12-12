/**
 * The checkpoints of routines run apart (`apart.ts`): one Markdown file per
 * pass in the mochi's brain, `runs/<routine-id>/<YYYY-MM-DD-HHmmss>.md` in
 * UTC. The core writes it from the pass's answer, cut to `CHECKPOINT_MAX`,
 * through the refusals of the other brain files (`brain-files.ts`): no link on
 * the way, and a new file never written over another. The sweep removes the
 * ones older than `CHECKPOINT_KEPT_MS` and those past `CHECKPOINTS_KEPT` of a
 * routine; the last one of each routine always stays, so its next pass reads it.
 */
import { mkdirSync, readdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import type { AgentCheckpoint } from '@boite/contracts';
import { checkBrainPath, createBrainFile, readBrainFile } from './brain-files.ts';

/** What one checkpoint holds at most: the next pass reads it whole. */
export const CHECKPOINT_MAX = 6_000;
/** Checkpoints older than this go at the next sweep, except the last of a routine. */
export const CHECKPOINT_KEPT_MS = 14 * 86_400_000;
/** The most checkpoints a routine keeps, the newest. */
export const CHECKPOINTS_KEPT = 30;
/** The folder of a brain that holds them. */
export const RUNS = 'runs';

const FILE = /^(\d{4})-(\d{2})-(\d{2})-(\d{2})(\d{2})(\d{2})(?:-(\d{1,3}))?\.md$/;
const ROUTINE = /^[A-Za-z0-9_-]{1,160}$/;

/** A checkpoint's file name for a pass that ended at `at`, its `n`th in that second. */
export function checkpointName(at: number, n = 1): string {
  const iso = new Date(at).toISOString();
  return `${iso.slice(0, 10)}-${iso.slice(11, 13)}${iso.slice(14, 16)}${iso.slice(17, 19)}${n > 1 ? `-${n}` : ''}.md`;
}

/** When a checkpoint's pass ended, and its rank in that second, read from its name; null for any other file. */
function parsed(name: string): { at: number; n: number } | null {
  const m = FILE.exec(name);
  if (!m) return null;
  const at = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]), Number(m[4]), Number(m[5]), Number(m[6]));
  return Number.isNaN(at) ? null : { at, n: Number(m[7] ?? 1) };
}

interface CheckpointFile { routineId: string; path: string; at: number; n: number }

/** A routine's checkpoints, newest first; none when its folder is missing. */
function filesOf(root: string, brainPath: string, routineId: string): CheckpointFile[] {
  if (!ROUTINE.test(routineId)) return [];
  const dir = join(brainPath, RUNS, routineId);
  checkBrainPath(root, dir, true);
  let names: string[];
  try { names = readdirSync(dir); } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return [];
    throw error;
  }
  return names.flatMap(name => {
    const time = parsed(name);
    return time ? [{ routineId, path: join(dir, name), ...time }] : [];
  }).sort((a, b) => b.at - a.at || b.n - a.n);
}

/** The routines that have a checkpoint folder in this brain. */
function routinesOf(root: string, brainPath: string): string[] {
  const dir = join(brainPath, RUNS);
  checkBrainPath(root, dir, true);
  try { return readdirSync(dir).filter(name => ROUTINE.test(name)).sort(); } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return [];
    throw error;
  }
}

/** Writes a pass's checkpoint, cut to `CHECKPOINT_MAX`, and returns its path. */
export function writeCheckpoint(root: string, brainPath: string, routineId: string, at: number, text: string): string {
  if (!ROUTINE.test(routineId)) throw new Error(`checkpoint: ${routineId} is no routine id`);
  const dir = join(brainPath, RUNS, routineId);
  checkBrainPath(root, dir, true);
  mkdirSync(dir, { recursive: true });
  // Checked again: a link planted while the folder was made is refused too.
  checkBrainPath(root, dir, true);
  const body = text.length > CHECKPOINT_MAX ? `${text.slice(0, CHECKPOINT_MAX - 40).trimEnd()}\n\n[Cut at ${CHECKPOINT_MAX} characters.]\n` : text;
  for (let n = 1; ; n++) {
    const path = join(dir, checkpointName(at, n));
    try { createBrainFile(root, path, body); return path; } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST' || n >= 99) throw error;
    }
  }
}

/** The outcome a checkpoint's second line names. */
function outcomeOf(text: string): AgentCheckpoint['outcome'] {
  const line = /^Outcome:\s*(\w+)/m.exec(text)?.[1]?.toLowerCase();
  return line === 'quiet' ? 'quiet' : 'finding';
}

/** The text of a routine's last checkpoint, with its path, or null before its first pass. */
export function lastCheckpoint(root: string, brainPath: string, routineId: string): { path: string; text: string } | null {
  const last = filesOf(root, brainPath, routineId)[0];
  return last ? { path: last.path, text: readBrainFile(root, last.path) } : null;
}

/**
 * The checkpoints `agents.checkpoints` answers: with a routine, its last
 * `limit` with their text; without, the last of each routine, without text.
 */
export function listCheckpoints(root: string, brainPath: string, names: ReadonlyMap<string, string>, routineId?: string, limit = 5): AgentCheckpoint[] {
  const describe = (file: CheckpointFile, withText: boolean): AgentCheckpoint => {
    const text = readBrainFile(root, file.path);
    return { routineId: file.routineId, routineName: names.get(file.routineId) ?? null, path: file.path, at: file.at, outcome: outcomeOf(text), ...(withText ? { text } : {}) };
  };
  if (routineId !== undefined) return filesOf(root, brainPath, routineId).slice(0, limit).map(file => describe(file, true));
  return routinesOf(root, brainPath).flatMap(id => filesOf(root, brainPath, id).slice(0, 1)).sort((a, b) => b.at - a.at).map(file => describe(file, false));
}

/** Removes the checkpoints past their age or their count, the last of each routine aside; how many went. */
export function sweepCheckpoints(root: string, brainPath: string, now = Date.now()): number {
  let removed = 0;
  for (const routineId of routinesOf(root, brainPath)) {
    filesOf(root, brainPath, routineId).forEach((file, index) => {
      if (index === 0 || (index < CHECKPOINTS_KEPT && file.at >= now - CHECKPOINT_KEPT_MS)) return;
      checkBrainPath(root, file.path);
      rmSync(file.path, { force: true });
      removed++;
    });
  }
  return removed;
}
