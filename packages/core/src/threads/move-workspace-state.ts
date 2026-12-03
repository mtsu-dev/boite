import { createHash } from 'node:crypto';
import { constants, lstatSync, unlinkSync, type BigIntStats } from 'node:fs';
import { lstat, mkdir, open, readFile, readlink, realpath, symlink } from 'node:fs/promises';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import type { CheckoutGit } from '../checkout-recovery.ts';
import { refused } from '../errors.ts';
import { excludeRecoveryWriters } from '../platform/recovery-file.ts';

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

// Untracked files are first written in a scratch repository, without the destination's
// line-ending or filter attributes. `attr.tree` (Git 2.43+) reads none from the empty tree once
// that object exists, but Git 2.47 crashes when it also reads a worktree file, so only the forward
// apply, which creates every file, gets it. Older Git can still convert from a transferred
// .gitattributes, which `rawMismatch` reports before anything reaches the checkout.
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
const EMPTY_TREE_SHA256 = '6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321';

/**
 * Split an unstaged patch whose sections `rows` names, in order. A deletion of an empty file the
 * index lacks was an intent-to-add entry whose file is gone: it leaves the file patch and returns
 * as an index-only section of `intentPatch`.
 */
export function absentIntents(patch: Buffer, rows: string[], indexed: Set<string>): { files: Buffer; absent: { name: string; mode: string }[]; intent: Buffer } {
  const sections = patch.toString('latin1').split(/^(?=diff --git )/m).filter(Boolean);
  if (sections.length !== rows.length || !sections.every(section => section.startsWith('diff --git '))) throw refused('Cannot read the sections of a move patch');
  const files: string[] = [];
  const absent: { name: string; mode: string }[] = [];
  const intent: string[] = [];
  for (const [index, section] of sections.entries()) {
    const [header = '', mode = '', blob = ''] = section.split('\n', 3);
    const deleted = /^deleted file mode (\d{6})$/.exec(mode)?.[1];
    const id = /^index ([a-f0-9]{40}|[a-f0-9]{64})\.\.0+$/.exec(blob)?.[1];
    if (deleted && (id === EMPTY_BLOB_SHA1 || id === EMPTY_BLOB_SHA256) && !indexed.has(rows[index]!)) {
      absent.push({ name: rows[index]!, mode: deleted });
      intent.push(`${header}\nnew file mode ${deleted}\nindex ${'0'.repeat(id.length)}..${id}\n`);
    } else files.push(section);
  }
  return { files: Buffer.from(files.join(''), 'latin1'), absent, intent: Buffer.from(intent.join(''), 'latin1') };
}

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
 * Create each file `from` holds under `checkout`, never over an existing path or through a link,
 * and return the state `patchState` reads from each while it keeps these bytes.
 */
export async function copyCreated(from: string, checkout: string, names: string[]): Promise<Map<string, string>> {
  const root = await realpath(checkout);
  const states = new Map<string, string>();
  for (const name of names) {
    const parts = name.split('/');
    let path = root;
    for (const part of parts.slice(0, -1)) {
      path = join(path, part);
      await mkdir(path).catch(error => { if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error; });
      if (!(await lstat(path)).isDirectory()) throw refused(`Move patch path leaves its checkout: ${name}`);
    }
    path = await inside(root, name);
    const source = join(from, name);
    const info = await lstat(source);
    const hash = createHash('sha256');
    if (info.isSymbolicLink()) {
      const target = await readlink(source, { encoding: 'buffer' });
      await symlink(target, path);
      states.set(name, `link:${hash.update(target).digest('hex')}`);
      continue;
    }
    const bytes = await readFile(source);
    const file = await open(path, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | (constants.O_NOFOLLOW ?? 0), info.mode & 0o777);
    try {
      await file.writeFile(bytes);
      states.set(name, `file:${(await file.stat({ bigint: true })).mode}:${hash.update(bytes).digest('hex')}`);
    } finally { await file.close(); }
  }
  return states;
}

/** Every section's path of a patch, in order. */
export async function patchRows(path: string, git: CheckoutGit): Promise<string[]> {
  const result = await git(['apply', '--numstat', '-z', '--', path]);
  if (result.code !== 0) throw refused(`Cannot read move patch paths: ${result.stderr.trim()}`);
  const names = result.stdout.split('\0').filter(Boolean).map(row => /^\S+\t\S+\t([\s\S]+)$/.exec(row)?.[1]);
  if (!names.length || !names.every((name): name is string => !!name && !isAbsolute(name)
    && !name.includes('\ufffd') && name.split('/').every(part => part && part !== '.' && part !== '..' && !/[\\:]/.test(part)))) {
    throw refused('A move patch must name files inside the checkout');
  }
  return names;
}

export async function changedNames(path: string, git: CheckoutGit): Promise<string[]> {
  const patch = await readFile(path, 'utf8');
  if (/^(?:rename|copy) (?:from|to) /m.test(patch)) throw refused('A move patch must describe renames as a deletion and an addition');
  return [...new Set(await patchRows(path, git))].sort();
}

function missing(error: unknown): boolean {
  return ['ENOENT', 'ENOTDIR'].includes((error as NodeJS.ErrnoException).code ?? '');
}

export function stillAt(path: string, before: BigIntStats | undefined): boolean {
  try {
    const now = lstatSync(path, { bigint: true, throwIfNoEntry: false });
    if (!before || !now) return before === now;
    return now.ino === before.ino && now.dev === before.dev && now.mode === before.mode
      && now.size === before.size && now.mtimeNs === before.mtimeNs && now.ctimeNs === before.ctimeNs;
  } catch (error) { return !before && missing(error); }
}

/** Hold the captured inodes against writers until validation and unlink have completed. */
export async function discardCapturedFiles(saved: string, names: string[], matches: () => Promise<boolean>): Promise<boolean> {
  const entries: { path: string; info: BigIntStats; held: () => boolean }[] = [];
  const release: (() => void | Promise<void>)[] = [];
  try {
    const root = await realpath(saved);
    for (const name of names) {
      const path = await inside(root, name);
      const info = lstatSync(path, { bigint: true });
      if (info.isSymbolicLink()) {
        entries.push({ path, info, held: () => true });
      } else if (info.isFile()) {
        const file = await open(path, constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0) | (constants.O_NONBLOCK ?? 0));
        release.push(() => file.close());
        const opened = await file.stat({ bigint: true });
        if (opened.ino !== info.ino || opened.dev !== info.dev || !opened.isFile()) return false;
        const guard = excludeRecoveryWriters(path, file.fd);
        if (guard === null) return false;
        release.push(guard.release);
        entries.push({ path, info, held: guard.held });
      } else return false;
    }
    if (!await matches() || !entries.every(({ path, info, held }) => held() && stillAt(path, info))) return false;
    for (const { path } of entries) unlinkSync(path);
    return true;
  } finally {
    for (const end of release.reverse()) await end();
  }
}

async function fileState(root: string, name: string, observe: (path: string, info?: BigIntStats) => void): Promise<string | null> {
  const path = resolve(root, name);
  const info = await lstat(path, { bigint: true }).catch(error => { if (!missing(error)) throw error; return null; });
  if (!info) { observe(path); return null; }
  observe(path, info);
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

/**
 * Match both the exact working bytes and staging entries of this patch's paths, including which
 * entries are intent-to-add. `legacy` reads a hash recorded before that, which has no `v2:` prefix.
 */
export async function patchState(checkout: string, names: string[], git: CheckoutGit, legacy = false): Promise<string> {
  return (await readPatchState(checkout, names, git, legacy)).digest;
}

export type MoveFileState = readonly [worktree: string | null, staged: string[], intent: boolean];

export async function readPatchState(checkout: string, names: string[], git: CheckoutGit, legacy = false): Promise<{
  digest: string;
  files: Map<string, MoveFileState>;
  stillCurrent: () => boolean;
}> {
  const directory = await realpath(checkout);
  // Keep the command line bounded on Windows, even for patches with many names.
  const index = await git(['ls-files', '--stage', '-z']);
  if (index.code !== 0) throw refused(`Cannot read move checkout index: ${index.stderr.trim()}`);
  const included = new Set(names);
  const staged: string[] = [];
  const byName = new Map<string, string[]>();
  for (const entry of index.stdout.split('\0')) {
    const name = entry.slice(entry.indexOf('\t') + 1);
    if (!included.has(name)) continue;
    staged.push(entry);
    const existing = byName.get(name);
    if (existing) existing.push(entry);
    else byName.set(name, [entry]);
  }
  const intent = legacy ? undefined : await intentEntries(git, staged);
  const intents = new Set(intent);
  const hash = indexHash(staged, intent);
  const files = new Map<string, MoveFileState>();
  const stamps = new Map<string, BigIntStats | undefined>();
  for (const name of names) {
    const state = await fileState(directory, name, (path, info) => stamps.set(path, info));
    hash.update(JSON.stringify([name, state]));
    // A patch names files. A later patch may create a child in place of a deleted file.
    files.set(name, [state === 'directory' ? null : state, byName.get(name) ?? [], intents.has(name)]);
  }
  return { digest: `${legacy ? '' : 'v2:'}${hash.digest('hex')}`, files,
    stillCurrent: () => [...stamps].every(([path, info]) => stillAt(path, info)) };
}

/** Expected state for newly copied untracked files with no entries in the index. */
export function writtenState(names: string[], written: Map<string, string>): string {
  const hash = indexHash([], []);
  for (const name of names) hash.update(JSON.stringify([name, written.get(name) ?? null]));
  return `v2:${hash.digest('hex')}`;
}

function indexHash(staged: string[], intent: string[] | undefined) {
  const hash = createHash('sha256').update(JSON.stringify(staged));
  return intent === undefined ? hash : hash.update(JSON.stringify(intent));
}

/** The intent-to-add entries among `ls-files --stage -z` entries: empty blobs a cached diff leaves out. */
async function intentEntries(git: CheckoutGit, staged: string[]): Promise<string[]> {
  const empty = staged.map(entry => /^\d{6} ([a-f0-9]+) 0\t([\s\S]+)$/.exec(entry))
    .filter(match => match?.[1] === EMPTY_BLOB_SHA1 || match?.[1] === EMPTY_BLOB_SHA256).map(match => match![2]!);
  if (!empty.length) return [];
  const tree = staged[0]!.split(' ')[1]!.length === 40 ? EMPTY_TREE : EMPTY_TREE_SHA256;
  const real = new Set<string>();
  // Batches keep each command line short on Windows.
  for (let start = 0; start < empty.length;) {
    const batch: string[] = [];
    for (let length = 0; start < empty.length && (!batch.length || length + empty[start]!.length < 16_000); start++) {
      length += empty[start]!.length + 1;
      batch.push(empty[start]!);
    }
    const listed = await git(['--literal-pathspecs', 'diff', '--cached', '--name-only', '-z', '--no-color', '--no-renames', '--ita-invisible-in-index', tree, '--', ...batch]);
    if (listed.code !== 0) throw refused(`Cannot read move checkout index: ${listed.stderr.trim()}`);
    for (const name of listed.stdout.split('\0')) real.add(name);
  }
  return empty.filter(name => !real.has(name));
}
