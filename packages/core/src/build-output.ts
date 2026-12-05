/*
 * Ignored files a settled worktree may lose: what a build writes and a build
 * writes again. Only these folders count, each recognised by what stands
 * beside it, so an ignored `.env`, a key, a capture or a note still keeps the
 * worktree:
 *
 * - `node_modules/`, `__pycache__/` and `.venv/` anywhere;
 * - `target/` beside a `Cargo.toml`;
 * - `Library/`, `Temp/`, `obj/` and `Logs/` beside a Unity `ProjectSettings/`;
 * - `bin/` and `obj/` beside a `.csproj`.
 */

import { lstat, readdir } from 'node:fs/promises';
import { join } from 'node:path';

const ANYWHERE = new Set(['node_modules', '__pycache__', '.venv']);
const UNITY = new Set(['Library', 'Temp', 'obj', 'Logs']);
const DOTNET = new Set(['bin', 'obj']);

async function isFile(path: string): Promise<boolean> {
  return (await lstat(path).catch(() => null))?.isFile() ?? false;
}

async function isDirectory(path: string): Promise<boolean> {
  return (await lstat(path).catch(() => null))?.isDirectory() ?? false;
}

async function hasProjectFile(dir: string): Promise<boolean> {
  const names = await readdir(dir).catch(() => [] as string[]);
  for (const name of names) if (name.endsWith('.csproj') && await isFile(join(dir, name))) return true;
  return false;
}

/** Whether `name`, a folder in `parent`, is one a build makes again. */
async function buildFolder(parent: string, name: string): Promise<boolean> {
  if (ANYWHERE.has(name)) return true;
  if (name === 'target' && await isFile(join(parent, 'Cargo.toml'))) return true;
  if (UNITY.has(name) && await isDirectory(join(parent, 'ProjectSettings'))) return true;
  return DOTNET.has(name) && await hasProjectFile(parent);
}

/**
 * Whether an ignored entry of `git status` in `checkout` lies in a build
 * folder: the entry itself, or a folder above it, inside the checkout.
 * `entry` is relative, `/` separated, a folder ending in `/`.
 */
export async function inBuildOutput(checkout: string, entry: string): Promise<boolean> {
  const parts = entry.split('/').filter((part) => part.length > 0);
  // The last part is the entry itself: a folder git reports whole, or a file whose name says nothing.
  const folders = entry.endsWith('/') ? parts.length : parts.length - 1;
  for (let at = 0; at < folders; at += 1) {
    if (await buildFolder(join(checkout, ...parts.slice(0, at)), parts[at]!)) return true;
  }
  // A build folder that is a link to a shared store: removing the link loses nothing.
  if (folders === parts.length || parts.length === 0) return false;
  const link = await lstat(join(checkout, ...parts)).catch(() => null);
  return link?.isSymbolicLink() === true && await buildFolder(join(checkout, ...parts.slice(0, -1)), parts.at(-1)!);
}

/** What `git status --porcelain=v1 -z --untracked-files=normal --ignored=matching` reports, sorted by kind. */
export interface CheckoutLeftovers {
  /** Changed, staged or conflicted tracked files. */
  tracked: string[];
  untracked: string[];
  /** Ignored entries in a build folder. */
  buildOutput: string[];
  /** Every other ignored entry: work a removal would lose. */
  ignored: string[];
}

export async function leftovers(checkout: string, porcelain: string): Promise<CheckoutLeftovers> {
  const found: CheckoutLeftovers = { tracked: [], untracked: [], buildOutput: [], ignored: [] };
  const records = porcelain.split('\0');
  for (let at = 0; at < records.length; at += 1) {
    const record = records[at]!;
    if (record.length < 4) continue;
    const code = record.slice(0, 2);
    const path = record.slice(3);
    if (code === '??') found.untracked.push(path);
    else if (code === '!!') (await inBuildOutput(checkout, path) ? found.buildOutput : found.ignored).push(path);
    else {
      found.tracked.push(path);
      // A rename or copy carries its source as the next record.
      if (code[0] === 'R' || code[0] === 'C') at += 1;
    }
  }
  return found;
}
