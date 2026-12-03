import { createHash } from 'node:crypto';
import { constants } from 'node:fs';
import { lstat, open, readFile, readlink, realpath, rm } from 'node:fs/promises';
import { dirname, isAbsolute, relative, resolve, sep } from 'node:path';
import type { CheckoutGit } from '../checkout-recovery.ts';
import { refused } from '../errors.ts';

/**
 * How a move patch is applied: `true` to the index and files, `false` to the files,
 * `'intent'` to the index as intent-to-add entries, `'raw'` as files with the source's exact bytes.
 */
export type PatchApply = boolean | 'intent' | 'raw';

export interface ImportedPatch {
  path: string;
  staged: PatchApply;
  names: string[];
  before: string;
  after?: string;
}

// Untracked files are written without the destination's line-ending or filter attributes.
// `attr.tree` (Git 2.43+) reads none from the empty tree once that object exists, but Git 2.47
// crashes when it also reads a worktree file, so only the forward apply, which creates every
// file, gets it. Older Git, SHA-256 repositories or .git/info/attributes can still convert,
// which `rawMismatch` reports after the apply.
const EMPTY_TREE = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';
export const RAW_CREATE = ['-c', `attr.tree=${EMPTY_TREE}`];
const RAW = ['-c', 'core.autocrlf=false', '-c', 'core.attributesFile='];

// `git apply --intent-to-add` drops the rest of the index (Git 2.47): intent-to-add entries are
// added with `git add -N` and removed by reversing an index-only patch.
export const applyArgs = (staged: PatchApply) => [
  ...(staged === 'raw' ? RAW : []), 'apply', '--whitespace=nowarn',
  ...(staged === true ? ['--index'] : staged === 'intent' ? ['--cached'] : []),
];

/**
 * The intent-to-add entries behind an unstaged patch, as `git diff --cached --ita-visible-in-index`
 * shows them. An unstaged diff only shows such entries as new files; a new file right after the
 * deletion of the same path is a type change.
 */
export function intentPatch(patch: Buffer): Buffer {
  const sections = patch.toString('latin1').split(/^(?=diff --git )/m);
  const intent: string[] = [];
  for (const [index, section] of sections.entries()) {
    const [header = '', mode = '', blob = ''] = section.split('\n', 3);
    const previous = sections[index - 1]?.split('\n', 2);
    if (!header.startsWith('diff --git ') || !/^new file mode \d{6}$/.test(mode)
      || (previous?.[0] === header && previous[1]!.startsWith('deleted file mode '))) continue;
    const id = /^index 0+\.\.([a-f0-9]{40}|[a-f0-9]{64})$/.exec(blob)?.[1];
    if (!id) throw refused('A move patch must name the full blob of each new file');
    intent.push(`${header}\n${mode}\nindex ${'0'.repeat(id.length)}..${id.length === 40 ? EMPTY_BLOB_SHA1 : EMPTY_BLOB_SHA256}\n`);
  }
  return Buffer.from(intent.join(''), 'latin1');
}

const EMPTY_BLOB_SHA1 = 'e69de29bb2d1d6434b8b29ae775ad8c2e48c5391';
const EMPTY_BLOB_SHA256 = '473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813';

async function inside(root: string, name: string): Promise<string> {
  const path = resolve(root, name);
  const parent = relative(root, await realpath(dirname(path)));
  if (isAbsolute(parent) || parent === '..' || parent.startsWith(`..${sep}`)) throw refused(`Move patch path leaves its checkout: ${name}`);
  return path;
}

/** The first file whose bytes differ from the blob a patch gave it, from `ls-files --stage -z`. */
export async function rawMismatch(checkout: string, staged: string): Promise<string | null> {
  const root = await realpath(checkout);
  for (const entry of staged.split('\0').filter(Boolean)) {
    const match = /^(\d{6}) ([a-f0-9]{40}|[a-f0-9]{64}) 0\t([\s\S]+)$/.exec(entry);
    if (!match) throw refused('Cannot read the untracked files of a move patch');
    const [, , id, name] = match;
    const path = await inside(root, name!).catch(error => { if (!missing(error)) throw error; return null; });
    const info = path && await lstat(path).catch(error => { if (!missing(error)) throw error; return null; });
    if (!path || !info || (!info.isFile() && !info.isSymbolicLink())) return name!;
    const bytes = info.isSymbolicLink() ? await readlink(path, { encoding: 'buffer' }) : await readFile(path);
    const blob = createHash(id!.length === 40 ? 'sha1' : 'sha256').update(`blob ${bytes.length}\0`).update(bytes).digest('hex');
    if (blob !== id) return name!;
  }
  return null;
}

/**
 * Remove the files a patch just created. A reverse apply would read them back through the
 * same attributes that changed them, and the rollback finds the state before the patch.
 */
export async function removeCreated(checkout: string, names: string[]): Promise<void> {
  const root = await realpath(checkout);
  for (const name of names) {
    const path = await inside(root, name).catch(error => { if (!missing(error)) throw error; return null; });
    if (path) await rm(path, { force: true });
  }
}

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
