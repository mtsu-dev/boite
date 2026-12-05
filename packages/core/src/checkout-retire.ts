/*
 * The `applied` route of the settled worktree cleanup: only the checkout's
 * tracked files go, in place. Boite writes nothing git owns and moves nothing
 * git names: no lock, no move, no prune, no `git worktree remove`. The
 * registration, its admin folder and the checkout's `.git` file stay where
 * they are, so git never sees a prunable entry, and the worktree keeps its
 * private refs, ORIG_HEAD, index and reflogs. `git restore .` (or
 * `git checkout -- .`) in the folder brings the files back.
 *
 * Each entry is renamed, no link followed, into one trash folder of the
 * attempt inside the checkout, then read there. It goes only while it is the
 * inode that was renamed, has one link, holds no writer (the kernel lease of
 * `excludeRecoveryWriters`) and hashes to the blob the proved commit records
 * at its path. Anything else (an edited or new file, a link where a folder
 * was, another kind of entry) stops the run, and what is in the trash goes
 * back to its name, never over an existing one. Emptied folders go with
 * rmdir only. The retirement is recorded in the journal, not in git: a
 * finished one is left alone by the cleanup and Settings while its folder
 * holds its `.git` file alone, and one cut short puts its trash back.
 */

import { createHash, randomUUID } from 'node:crypto';
import { constants, lstatSync, readdirSync, realpathSync, unlinkSync, type BigIntStats } from 'node:fs';
import { mkdir, open, readdir, readlink, rmdir } from 'node:fs/promises';
import { dirname, join, relative, sep } from 'node:path';
import type { Core } from './core.ts';
import { inside, keyOf } from './checkouts.ts';
import { committedBlobs, type Blob, type CheckoutGit, type CheckoutGitResult } from './checkout-recovery.ts';
import { messageOf } from './errors.ts';
import { excludeRecoveryWriters, restoreRecoveryName } from './platform/recovery-file.ts';

const RETIRED_PREFIX = 'worktree-retired:';
const TRASH_PREFIX = '.boite-retiring-';
const NO_FOLLOW = constants.O_NOFOLLOW ?? 0;
const NO_BLOCK = constants.O_NONBLOCK ?? 0;

/** What a settled retirement proved: the branch, its head and the folder (`lstat` device and inode) it checked. */
export interface RetiredCheckout {
  branch: string;
  head: string;
  folder: { dev: bigint; ino: bigint };
}

/**
 * A retirement as the journal keeps it, by the checkout's real key: `root`
 * its physical path, `trash` the attempt's folder in it, the folder's device
 * and inode in decimal, `done` once only the `.git` file is left.
 */
interface Retirement { projectId: string; path: string; root: string; branch: string; head: string; dev: string; ino: string; attempt: string; trash: string; done: boolean }

/** Attempts running in this process: a recorded one that is not here was cut short. */
const running = new Set<string>();

const retiredKey = (key: string) => `${RETIRED_PREFIX}${key}`;
const failure = (stderr: string): CheckoutGitResult => ({ code: 1, stdout: '', stderr });
const ok: CheckoutGitResult = { code: 0, stdout: '', stderr: '' };

/** The path itself, reached through no link. */
function physical(path: string): boolean {
  try { return keyOf(realpathSync.native(path)) === keyOf(path); }
  catch { return false; }
}

function sameInode(before: BigIntStats, after: BigIntStats | undefined): boolean {
  return after !== undefined && before.ino !== 0n && before.ino === after.ino && before.dev === after.dev;
}

/** Whether the checkout git lists at `path` (real key `key`) is a finished retirement: that folder, with only its `.git` file left. */
export function retiredCheckout(core: Core, key: string, path: string): boolean {
  const record = core.journal.getSetting(retiredKey(key)) as Retirement | undefined;
  if (record?.done !== true) return false;
  const folder = lstatSync(path, { bigint: true, throwIfNoEntry: false });
  if (!folder?.isDirectory() || String(folder.dev) !== record.dev || String(folder.ino) !== record.ino) return false;
  try {
    const names = readdirSync(path);
    return names.length === 1 && names[0] === '.git';
  } catch { return false; }
}

/** Drops the finished retirements of `projectId` git no longer lists (by real key). */
export function forgetRetirements(core: Core, projectId: string, listed: ReadonlySet<string>): void {
  for (const [key, record] of retirements(core)) {
    if (record.done && record.projectId === projectId && !listed.has(key.slice(RETIRED_PREFIX.length))) core.journal.deleteSetting(key);
  }
}

function retirements(core: Core): [string, Retirement][] {
  const rows = core.journal.db.query('SELECT key FROM settings WHERE key GLOB ?').all(`${RETIRED_PREFIX}*`) as { key: string }[];
  return rows.flatMap(({ key }) => {
    const record = core.journal.getSetting(key) as Retirement | undefined;
    return record === undefined ? [] : [[key, record] as [string, Retirement]];
  });
}

/**
 * Puts back the trash of every retirement cut short (a crash or a stop):
 * each entry goes back to its own name while that name is free. One whose
 * name is taken stays in the trash, which git then shows as untracked, so
 * the worktree stays too. Nothing is deleted here. `only`: one real key.
 */
export async function recoverRetirements(core: Core, only?: string): Promise<void> {
  for (const [key, record] of retirements(core)) {
    if (record.done || running.has(record.attempt) || only !== undefined && key !== retiredKey(only)) continue;
    const kept = await putBack(record.root, record.trash).catch((error: unknown) => [messageOf(error)]);
    if (kept.length > 0) {
      core.log('warn', `kept ${kept.length} file${kept.length === 1 ? '' : 's'} of an interrupted cleanup in ${record.trash}: ${kept.slice(0, 3).join(', ')}`, {
        source: 'worktree-cleanup', event: 'worktrees.kept', data: { projectId: record.projectId, branch: record.branch, reason: 'a name in the checkout is taken' },
      });
    }
    core.journal.deleteSetting(key);
  }
}

/**
 * Every entry of `trash` back to its name in `root`, by an exclusive rename,
 * through folders that are inside `root` and no link; then the emptied trash
 * folders go with rmdir. What stays, by path in the trash.
 */
async function putBack(root: string, trash: string): Promise<string[]> {
  const found = lstatSync(trash, { throwIfNoEntry: false });
  if (found === undefined) return [];
  if (!found.isDirectory() || dirname(trash) !== root || !physical(trash)) return [`${trash} is not the trash folder of ${root}`];
  const kept: string[] = [];
  const walk = async (dir: string): Promise<void> => {
    for (const name of await readdir(dir)) {
      const from = join(dir, name);
      const info = lstatSync(from, { bigint: true, throwIfNoEntry: false });
      if (info === undefined) continue;
      if (info.isDirectory()) {
        await walk(from);
        continue;
      }
      const path = relative(trash, from);
      const to = join(root, path);
      await mkdir(dirname(to), { recursive: true }).catch(() => undefined);
      if (physical(dirname(to)) && inside(keyOf(root), keyOf(dirname(to)))) restoreRecoveryName(from, to);
      if (!sameInode(info, lstatSync(to, { bigint: true, throwIfNoEntry: false })) || lstatSync(from, { throwIfNoEntry: false })) kept.push(path.split(sep).join('/'));
    }
    await rmdir(dir).catch(() => undefined);
  };
  await walk(trash);
  return kept;
}

/**
 * Removes the tracked files of the checkout at `path` in place, and nothing
 * git keeps. `git` only reads (no optional locks, no replacements): the
 * checkout must still be that folder, on `branch` at `head`, with a `.git`
 * file and nothing changed, untracked or ignored. Then every entry is
 * checked against `head`'s files as it goes (see the module note); the
 * first that does not match stops the run and goes back with what is in the
 * trash. On success the folder holds its `.git` file alone.
 */
export async function retireCheckout(core: Core, projectId: string, path: string, key: string, git: CheckoutGit, settled: RetiredCheckout): Promise<CheckoutGitResult> {
  const folder = lstatSync(path, { bigint: true, throwIfNoEntry: false });
  if (!folder?.isDirectory() || folder.dev !== settled.folder.dev || folder.ino !== settled.folder.ino) return failure(`${path} is no longer the checkout its removal checked`);
  await recoverRetirements(core, key);
  const root = realpathSync.native(path);
  if (!lstatSync(join(root, '.git'), { throwIfNoEntry: false })?.isFile()) return failure(`${path} has no .git file of a linked worktree`);
  const branch = await git(['-C', root, 'symbolic-ref', '-q', 'HEAD']);
  const head = await git(['-C', root, '--no-replace-objects', 'rev-parse', '--verify', 'HEAD^{commit}']);
  if (branch.code !== 0 || head.code !== 0 || branch.stdout.trim() !== `refs/heads/${settled.branch}` || head.stdout.trim() !== settled.head) {
    return failure(`${path} left ${settled.branch} at the commit its removal proved`);
  }
  const status = await git(['-C', root, 'status', '--porcelain=v1', '-z', '--untracked-files=normal', '--ignored=matching']);
  if (status.code !== 0) return status;
  if (status.stdout) return failure('the checkout has uncommitted files, including ignored files');
  const blobs = await committedBlobs(git, settled.head);
  if (blobs.size === 0) return failure(`cannot read the files of ${settled.head}`);
  const attempt = randomUUID();
  const trash = join(root, `${TRASH_PREFIX}${attempt}`);
  const record: Retirement = { projectId, path, root, branch: settled.branch, head: settled.head, dev: String(folder.dev), ino: String(folder.ino), attempt, trash, done: false };
  running.add(attempt);
  // Recorded before the trash exists: a recovery after a crash knows where to look.
  core.journal.setSetting(retiredKey(key), record);
  let why: string | null;
  try {
    await mkdir(trash);
    const folders: string[] = [];
    why = await retireIn(root, root, '', trash, blobs, folders);
    why ??= await removeFolders(folders);
  } catch (error) {
    why = messageOf(error);
  }
  try {
    const kept = await putBack(root, trash);
    if (why === null) {
      const names = readdirSync(root);
      if (names.length !== 1 || names[0] !== '.git') why = 'a file appeared during cleanup';
    }
    if (kept.length > 0) why = `${why ?? 'the cleanup stopped'}; ${kept.slice(0, 3).join(', ')} stay${kept.length === 1 ? 's' : ''} in ${trash}: ${kept.length === 1 ? 'its name is' : 'their names are'} taken`;
    if (why === null) core.journal.setSetting(retiredKey(key), { ...record, done: true });
    else core.journal.deleteSetting(retiredKey(key));
  } finally {
    running.delete(attempt);
  }
  return why === null ? ok : failure(why);
}

/** Retires every entry of `dir` (`rel` from the root), then lists `dir`'s folders after their own, for rmdir. Why it stops, or null. */
async function retireIn(root: string, dir: string, rel: string, trash: string, blobs: Map<string, Blob>, folders: string[]): Promise<string | null> {
  const self = lstatSync(dir, { bigint: true, throwIfNoEntry: false });
  if (!self?.isDirectory() || !physical(dir)) return `${rel || 'the checkout'} is no longer a folder of the checkout`;
  for (const name of await readdir(dir)) {
    if (dir === root && (name === '.git' || join(root, name) === trash)) continue;
    const at = join(dir, name);
    const path = rel === '' ? name : `${rel}/${name}`;
    const info = lstatSync(at, { bigint: true, throwIfNoEntry: false });
    if (info === undefined) continue;
    if (info.isDirectory()) {
      const why = await retireIn(root, at, path, trash, blobs, folders);
      if (why !== null) return why;
      folders.push(at);
      continue;
    }
    const blob = blobs.get(path);
    if (blob === undefined) return `${path} is no file of the commit its removal proved`;
    if (!(info.isFile() || info.isSymbolicLink()) || info.isSymbolicLink() !== (blob.mode === '120000')) return `${path} is not the kind of entry its commit records`;
    const to = join(trash, ...path.split('/'));
    await mkdir(dirname(to), { recursive: true });
    if (!physical(dirname(to)) || !inside(keyOf(trash), keyOf(dirname(to)))) return `cannot set ${path} aside inside the checkout`;
    // Still the folder walked, through no link: the rename takes this checkout's entry.
    if (!physical(dir) || !sameInode(self, lstatSync(dir, { bigint: true, throwIfNoEntry: false }))) return `the folder of ${path} changed`;
    restoreRecoveryName(at, to);
    if (!sameInode(info, lstatSync(to, { bigint: true, throwIfNoEntry: false })) || lstatSync(at, { throwIfNoEntry: false })) return `cannot set ${path} aside`;
    const kept = await discard(to, blob, info);
    if (kept !== null) return `${path} ${kept}`;
  }
  return null;
}

function blobHash(blob: Blob, size: bigint | number) {
  return createHash(blob.oid.length === 40 ? 'sha1' : 'sha256').update(`blob ${size}\0`);
}

/**
 * Unlinks the entry set aside at `to` while it is still `info`'s inode with
 * one link, no writer holds it (a file) and its bytes, or its link target,
 * hash to `blob`. Null once it is gone; otherwise why it stays, in place.
 */
async function discard(to: string, blob: Blob, info: BigIntStats): Promise<string | null> {
  const changed = 'is not as its commit left it';
  if (blob.mode === '120000') {
    const target = await readlink(to, { encoding: 'buffer' });
    const now = lstatSync(to, { bigint: true, throwIfNoEntry: false });
    if (!now?.isSymbolicLink() || !sameInode(info, now) || now.nlink !== 1n || blobHash(blob, target.length).update(target).digest('hex') !== blob.oid) return changed;
    unlinkSync(to);
    return null;
  }
  const file = await open(to, constants.O_RDONLY | NO_FOLLOW | NO_BLOCK);
  try {
    const guard = excludeRecoveryWriters(to, file.fd);
    // macOS has no file lease: no file there can be shown free of writers, so none goes.
    if (guard === null) return 'cannot be shown free of writers on this system';
    try {
      const before = await file.stat({ bigint: true });
      if (!before.isFile() || !sameInode(info, before) || before.nlink !== 1n) return changed;
      const hash = blobHash(blob, before.size);
      const chunk = Buffer.allocUnsafe(64 * 1024);
      let read = 0n;
      for (;;) {
        const { bytesRead } = await file.read(chunk, 0, chunk.length, null);
        if (bytesRead === 0) break;
        read += BigInt(bytesRead);
        hash.update(chunk.subarray(0, bytesRead));
      }
      if (read !== before.size || hash.digest('hex') !== blob.oid || !guard.held()) return changed;
      const after = lstatSync(to, { bigint: true, throwIfNoEntry: false });
      if (!sameInode(before, after) || after!.nlink !== 1n || after!.size !== before.size || after!.mtimeNs !== before.mtimeNs) return changed;
      unlinkSync(to);
      return null;
    } finally { guard.release(); }
  } finally { await file.close(); }
}

/** rmdir of each emptied folder, deepest first. A folder that is not empty again means a file appeared. */
async function removeFolders(folders: string[]): Promise<string | null> {
  for (const folder of folders) {
    try { await rmdir(folder); }
    catch (error) {
      if (['ENOTEMPTY', 'EEXIST', 'ENOTDIR'].includes((error as NodeJS.ErrnoException).code ?? '')) return 'a file appeared during cleanup';
      throw error;
    }
  }
  return null;
}
