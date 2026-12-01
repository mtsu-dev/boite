import { createHash } from 'node:crypto';
import { constants } from 'node:fs';
import { lstat, open, readFile, readlink, realpath } from 'node:fs/promises';
import { dirname, isAbsolute, relative, resolve, sep } from 'node:path';
import type { CheckoutGit } from '../checkout-recovery.ts';
import { refused } from '../errors.ts';

export interface ImportedPatch {
  path: string;
  staged: boolean;
  names: string[];
  before: string;
  after?: string;
}

export const applyArgs = (staged: boolean) => ['apply', '--whitespace=nowarn', ...(staged ? ['--index'] : [])];

export async function changedNames(path: string, git: CheckoutGit): Promise<string[]> {
  const patch = await readFile(path, 'utf8');
  if (/^(?:rename|copy) (?:from|to) /m.test(patch)) throw refused('A move patch must describe renames as a deletion and an addition');
  const result = await git(['apply', '--numstat', '-z', '--', path]);
  if (result.code !== 0) throw refused(`Cannot read move patch paths: ${result.stderr.trim()}`);
  const names = result.stdout.split('\0').filter(Boolean).map(row => /^\S+\t\S+\t([\s\S]+)$/.exec(row)?.[1]);
  if (!names.length || !names.every((name): name is string => !!name && !isAbsolute(name)
    && !name.includes('\ufffd') && name.split('/').every(part => part && part !== '.' && part !== '..' && !/[\\:]/.test(part)))) {
    throw refused('A move patch must name files inside the checkout');
  }
  return [...new Set(names)].sort();
}

function missing(error: unknown): boolean {
  return ['ENOENT', 'ENOTDIR'].includes((error as NodeJS.ErrnoException).code ?? '');
}

async function fileState(root: string, name: string): Promise<string | null> {
  const path = resolve(root, name);
  const info = await lstat(path, { bigint: true }).catch(error => { if (!missing(error)) throw error; return null; });
  if (!info) return null;
  const parent = relative(root, await realpath(dirname(path)));
  if (isAbsolute(parent) || parent === '..' || parent.startsWith(`..${sep}`)) throw refused(`Move patch path leaves its checkout: ${name}`);
  if (info.isDirectory()) return 'directory';
  const hash = createHash('sha256');
  if (info.isSymbolicLink()) return `link:${hash.update(await readlink(path, { encoding: 'buffer' })).digest('hex')}`;
  if (!info.isFile()) throw refused(`Move patch path is not a regular file: ${name}`);
  const file = await open(path, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0));
  try {
    const before = await file.stat({ bigint: true });
    if (!before.isFile() || before.ino !== info.ino || before.dev !== info.dev) throw refused(`Move patch path changed: ${name}`);
    const bytes = Buffer.allocUnsafe(64 * 1024);
    for (;;) {
      const { bytesRead } = await file.read(bytes, 0, bytes.length, null);
      if (!bytesRead) break;
      hash.update(bytes.subarray(0, bytesRead));
    }
    const after = await lstat(path, { bigint: true });
    if (after.ino !== before.ino || after.dev !== before.dev || after.mode !== before.mode
      || after.size !== before.size || after.mtimeNs !== before.mtimeNs || after.ctimeNs !== before.ctimeNs) {
      throw refused(`Move patch path changed: ${name}`);
    }
    return `file:${after.mode}:${hash.digest('hex')}`;
  } finally { await file.close(); }
}

/** Match both the exact working bytes and staging entries of this patch's paths. */
export async function patchState(checkout: string, names: string[], git: CheckoutGit): Promise<string> {
  const directory = await realpath(checkout);
  const hash = createHash('sha256');
  // Keep the command line bounded on Windows, even for patches with many names.
  const index = await git(['ls-files', '--stage', '-z']);
  if (index.code !== 0) throw refused(`Cannot read move checkout index: ${index.stderr.trim()}`);
  const included = new Set(names);
  const staged = index.stdout.split('\0').filter(entry => included.has(entry.slice(entry.indexOf('\t') + 1)));
  hash.update(JSON.stringify(staged));
  for (const name of names) hash.update(JSON.stringify([name, await fileState(directory, name)]));
  return hash.digest('hex');
}
