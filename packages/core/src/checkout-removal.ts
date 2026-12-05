import { randomUUID } from 'node:crypto';
import { constants, existsSync, fstatSync, lstatSync, mkdtempSync } from 'node:fs';
import { link, lstat, mkdir, open, readdir, readlink, realpath, rename, rmdir, symlink, unlink, writeFile } from 'node:fs/promises';
import { basename, dirname, join, relative, resolve } from 'node:path';
import type { Project, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Core } from './core.ts';
import { inside, keyOf } from './checkouts.ts';
import { finishCheckoutRecovery, type CheckoutGit, type CheckoutGitResult } from './checkout-recovery.ts';
import { messageOf, refused } from './errors.ts';
import { occupiesCheckout } from './threads/occupancy.ts';

/** Resolve aliases, including a vanished folder through its nearest existing parent. */
export async function realKey(path: string): Promise<string> {
  let head = resolve(path);
  const tail: string[] = [];
  for (;;) {
    try { return keyOf(join(await realpath(head), ...tail)); }
    catch {
      const parent = dirname(head);
      if (parent === head) return keyOf(path);
      tail.unshift(basename(head));
      head = parent;
    }
  }
}

interface Occupant { thread: ThreadSummary; draft: boolean }

/** Resolve folders asynchronously, then re-read every occupant in the final synchronous check. */
async function occupancy(core: Core, path: string, retiringThreadId?: ThreadId): Promise<() => Occupant | null | 'moved'> {
  const key = await realKey(path);
  const threads = (): Occupant[] => [
    ...core.threads.list({ includeArchived: true }).map(thread => ({ thread, draft: false })),
    ...core.drafts.threads().map(thread => ({ thread, draft: true })),
  ];
  const keys = new Map<string, string>();
  await Promise.all([...new Set(threads().map(({ thread }) => thread.cwd))].map(async cwd => { keys.set(cwd, await realKey(cwd)); }));
  return () => {
    let holder: Occupant | null = null;
    for (const occupant of threads()) {
      const { thread, draft } = occupant;
      const at = keys.get(thread.cwd);
      if (at === undefined) return 'moved';
      // Only the cleanup's own idle row may relinquish its checkout without archive.
      // Processes, terminals or a resumed turn still hold it, just like any other occupant.
      const retiring = thread.id === retiringThreadId && (thread.status === 'idle' || thread.status === 'error');
      if (holder === null && inside(key, at) && occupiesCheckout(core, draft || retiring ? { ...thread, deleted: true } : thread)) holder = occupant;
    }
    return holder;
  };
}

function refuseOccupied(project: Project, path: string, occupant: Occupant | null): void {
  if (occupant === null) return;
  const holder = occupant.thread;
  const why = occupant.draft ? 'is a draft whose agent still runs there: send it, or discard it and let it stop'
    : holder.archived ? 'is still running there: wait for it to finish' : 'works there: archive it first';
  throw refused(`thread "${holder.title}" (${holder.id}) ${why} (${path})`, {
    projectId: project.id, path, threadId: holder.id, threadTitle: holder.title,
    field: 'path', expected: 'a worktree no live thread uses',
  });
}

export async function assertCheckoutVacant(core: Core, project: Project, path: string): Promise<void> {
  for (;;) {
    const holder = (await occupancy(core, path))();
    if (holder === 'moved') continue;
    refuseOccupied(project, path, holder);
    return;
  }
}

/**
 * No await separates the final occupancy check, `late` and the reservation,
 * held through the actual deletion.
 */
export async function withVacantCheckout<T>(core: Core, project: Project, path: string, remove: () => Promise<T>, aliases: readonly string[] = [], retiringThreadId?: ThreadId, late?: () => string | null): Promise<T> {
  const keys = await Promise.all([path, ...aliases].map(realKey));
  for (;;) {
    const holder = (await occupancy(core, path, retiringThreadId))();
    if (holder === 'moved') continue;
    refuseOccupied(project, path, holder);
    const why = late?.() ?? null;
    if (why !== null) throw refused(why, { projectId: project.id, path });
    core.worktrees.reservations.assertFree(path, 'another checkout removal');
    const release = core.worktrees.reservations.reserve(path, keys);
    try { return await remove(); }
    finally { release(); }
  }
}

/**
 * The `locked` file a retiring removal publishes in `admin`: recorded with
 * `attempt` before it is created, and with its device and inode (decimal)
 * before a byte is written in it. Only that file holding all of
 * `retiredLockText(attempt)` is this attempt's.
 */
interface RetiredLock { path: string; attempt: string; dev?: string; ino?: string }

/** `mark`: the file in `admin` whose hard links are the removal's HEAD and index locks, if it took them. */
interface CheckoutMove { path: string; staged: string; admin: string; commit?: string; mark?: string; lock?: RetiredLock }
const TEMPORARY_PREFIX = '.boite-removing-';
const MOVE_PREFIX = 'checkout-removal:';
const moveKey = async (path: string) => `${MOVE_PREFIX}${keyOf(join(await realKey(dirname(path)), basename(path)))}`;
const savedAt = (staged: string) => join(dirname(staged), 'saved');
const heldPointerAt = (staged: string) => join(dirname(staged), 'git-pointer');

/** An interrupted cleanup must be restored by its owner before the sweep can see it. */
export function stagedForRemoval(path: string): boolean {
  return basename(path) === 'checkout' && basename(dirname(path)).startsWith(TEMPORARY_PREFIX);
}

/** Git's own pointer files and lock reasons are short: a larger one is not theirs. */
const SMALL_FILE = 4096;
/** Zero where the platform has no such flag (Windows): the `lstat` and `fstat` checks still hold. */
const NO_FOLLOW = constants.O_NOFOLLOW ?? 0;
const NO_BLOCK = constants.O_NONBLOCK ?? 0;

/**
 * A regular file's text and identity, read without following a link, without
 * waiting on a pipe and only up to `SMALL_FILE` bytes; null when it is absent,
 * a link, not a regular file, larger, or replaced while it was opened.
 */
async function readSmall(file: string): Promise<{ text: string; dev: bigint; ino: bigint } | null> {
  const before = lstatSync(file, { bigint: true, throwIfNoEntry: false });
  if (!before?.isFile() || before.size > SMALL_FILE) return null;
  const handle = await open(file, constants.O_RDONLY | NO_FOLLOW | NO_BLOCK).catch(() => null);
  if (handle === null) return null;
  try {
    const info = fstatSync(handle.fd, { bigint: true });
    if (!info.isFile() || info.dev !== before.dev || info.ino !== before.ino) return null;
    const buffer = Buffer.alloc(SMALL_FILE + 1);
    const { bytesRead } = await handle.read(buffer, 0, buffer.length, 0);
    return bytesRead > SMALL_FILE ? null : { text: buffer.subarray(0, bytesRead).toString('utf8'), dev: info.dev, ino: info.ino };
  } finally { await handle.close(); }
}

async function checkoutAdmin(path: string, dotGit = join(path, '.git')): Promise<string | null> {
  const pointer = /^gitdir: (.+)$/.exec((await readSmall(dotGit))?.text.trimEnd() ?? '')?.[1];
  return pointer ? realKey(resolve(path, pointer)) : null;
}

const failure = (stderr: string): CheckoutGitResult => ({ code: 1, stdout: '', stderr });
const statusArgs = (path: string) => ['-C', path, '-c', 'core.fsmonitor=', 'status', '--porcelain=v1', '-z', '--untracked-files=normal', '--ignored=matching'];

/** Resolves directory aliases without following a tracked symlink itself. */
async function containedParent(root: string, file: string): Promise<void> {
  if (!inside(root, await realKey(dirname(file)))) throw refused(`path ${file} leaves ${root}`, { path: file });
}

/** Empty directories with rmdir. An unexpected node or a late file stops retirement. */
async function emptyDirectories(root: string): Promise<void> {
  for (const entry of await readdir(root, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const dir = join(root, entry.name);
    if ((await lstat(dir)).isDirectory()) await emptyDirectories(dir);
  }
  await rmdir(root);
}

/** What a person who finds a lock left by a removal reads in it. Never read back. */
const LOCK_NOTE = 'boite checkout removal\n';
/** The worktree's own files that git writes under `<name>.lock`. */
const LOCKED = ['HEAD', 'index'] as const;

/**
 * Creates `mark` in the admin folder: the file whose hard links are this
 * removal's locks. `wx` creates or fails: it never opens what is already at
 * that name, nor follows a link. Throws when it cannot, having removed only
 * a file this attempt created.
 */
async function markCheckout(admin: string, mark: string): Promise<void> {
  try { await writeFile(join(admin, mark), LOCK_NOTE, { flag: 'wx' }); }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'EEXIST') await unlink(join(admin, mark)).catch(() => undefined);
    throw error;
  }
}

/**
 * Takes git's own locks on a worktree's HEAD and index, each a hard link to
 * `mark`: until they are released or the registration goes, no git can move
 * that HEAD or stage anything. A lock another git holds stays as it is. Why
 * it cannot, or null.
 */
async function lockCheckout(admin: string, mark: string): Promise<string | null> {
  for (const name of LOCKED) {
    try { await link(join(admin, mark), join(admin, `${name}.lock`)); }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
      return `another git holds its ${name}`;
    }
  }
  return null;
}

/** `mark`'s own identity (`lstat`, no link followed), or null when the filesystem gives it no inode to compare. */
function markIdentity(admin: string, mark: string): { dev: bigint; ino: bigint } | null {
  const own = lstatSync(join(admin, mark), { bigint: true, throwIfNoEntry: false });
  return own?.isFile() && own.ino !== 0n ? { dev: own.dev, ino: own.ino } : null;
}

/**
 * Releases this removal's locks, then `mark`. A lock is this removal's only
 * while it is the very file `mark` is (device and inode, `lstat`, no link
 * followed, nothing read); `mark` exists until here, so its inode cannot
 * belong to another file meanwhile. Without `mark`, or with no inode to
 * compare, no lock is touched.
 */
async function unlockCheckout(admin: string, mark: string): Promise<void> {
  if (!lstatSync(join(admin, mark), { throwIfNoEntry: false })?.isFile()) return;
  const own = markIdentity(admin, mark);
  if (own !== null) {
    for (const name of LOCKED) {
      const lock = join(admin, `${name}.lock`);
      const found = lstatSync(lock, { bigint: true, throwIfNoEntry: false });
      if (found?.isFile() && found.dev === own.dev && found.ino === own.ino) await unlink(lock);
    }
  }
  await unlink(join(admin, mark));
}

/** Only these Git index entries can leave the staged checkout. No recursive file deletion. */
async function setAside(staged: string, saved: string, files: string[]): Promise<string | null> {
  const root = await realKey(staged);
  for (const name of files) {
    const from = resolve(staged, name);
    if (!inside(keyOf(staged), keyOf(from)) || from === staged) throw refused(`invalid tracked path ${name}`, { path: staged });
    await containedParent(root, from);
    const info = await lstat(from).catch(error => {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
      throw error;
    });
    // An absent sparse entry needs no move. Gitlinks and replaced directories keep their checkout.
    if (!info) continue;
    if (!info.isFile() && !info.isSymbolicLink()) return `checkout entry ${from} is not a file or symlink`;
    const to = join(saved, name);
    await mkdir(dirname(to), { recursive: true });
    await rename(from, to);
  }
  return null;
}

/** A hard link publishes each saved file only if its old name is still free. */
async function restoreFile(from: string, to: string): Promise<void> {
  try { await link(from, to); }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
    const [source, target] = await Promise.all([lstat(from, { bigint: true }), lstat(to, { bigint: true })]);
    // The last recovery may have stopped between publishing and dropping the old link.
    if (source.ino === 0n || source.ino !== target.ino || source.dev !== target.dev) throw error;
  }
  await unlink(from);
}

async function restoreSymlink(from: string, to: string): Promise<void> {
  const target = await readlink(from, { encoding: 'buffer' });
  try { await symlink(target, to); }
  catch (error) {
    if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
    // A previous recovery can stop after publishing the link. Keep any different entry in place.
    const existing = await readlink(to, { encoding: 'buffer' }).catch(() => null);
    if (!existing?.equals(target)) throw error;
  }
  await unlink(from);
}

async function putBack(saved: string, staged: string): Promise<void> {
  const root = await realKey(staged);
  for (const entry of await readdir(saved, { withFileTypes: true, recursive: true })) {
    if (entry.isDirectory()) continue;
    const from = join(entry.parentPath, entry.name);
    const to = join(staged, relative(saved, from));
    await containedParent(root, to);
    await mkdir(dirname(to), { recursive: true });
    if (entry.isSymbolicLink()) await restoreSymlink(from, to);
    else await restoreFile(from, to);
  }
  await emptyDirectories(saved);
}

/** Whether the checkout staged for `move` still names its recorded admin folder, by its `.git`, the saved one or the held one. */
async function stagedOwned(move: CheckoutMove): Promise<boolean> {
  const { staged, admin } = move;
  return await checkoutAdmin(staged) === admin || await checkoutAdmin(savedAt(staged)) === admin || await checkoutAdmin(staged, heldPointerAt(staged)) === admin;
}

async function restoreCheckout(move: CheckoutMove, git: CheckoutGit): Promise<void> {
  const { path, staged, admin } = move;
  const saved = savedAt(staged);
  const pointer = heldPointerAt(staged);
  if (!await stagedOwned(move)) {
    throw refused(`cannot prove the checkout staged for ${path} still belongs to ${admin}`, { path, staged });
  }
  if (lstatSync(path, { throwIfNoEntry: false })) throw refused(`cannot restore ${path}: it already exists; the checkout stays at ${staged}`, { path, staged });
  if (!existsSync(staged)) await mkdir(staged);
  if (existsSync(saved)) await putBack(saved, staged);
  if (existsSync(pointer)) await restoreFile(pointer, join(staged, '.git'));
  // Git moves a locked registration only when forced twice: only this attempt's own lock is passed, and released once the checkout is back.
  const lock = await lockOwner(move);
  if (lock === 'other') throw refused(`cannot restore ${path}: git keeps ${staged} locked with a lock this removal cannot prove its own; the checkout stays there`, { path, staged });
  const restored = await git(['worktree', 'move', ...(lock === 'own' ? ['-f', '-f'] : []), staged, path]);
  if (restored.code !== 0) throw refused(`cannot restore ${path} from ${staged}: ${restored.stderr.trim() || `git exited ${restored.code}`}`, { path, staged });
  await releaseRetiredLock(move);
}

/** The caller holds the repository's registration gate while resuming a recorded move. */
export async function restoreInterruptedCheckout(core: Core, project: Project, path: string, branch: string | null, git: CheckoutGit): Promise<void> {
  const key = await moveKey(path);
  const move = core.journal.getSetting(key) as CheckoutMove | undefined;
  if (!move) return;
  const listed = await git(['worktree', 'list', '--porcelain', '-z']);
  if (listed.code !== 0) throw refused(`cannot inspect the checkout staged for ${path}: ${listed.stderr}`, { path });
  const registered = listed.stdout.split('\0\0').map(record => record.split('\0'))
    .filter(entry => entry.includes(branch === null ? 'detached' : `branch refs/heads/${branch}`))
    .flatMap(entry => entry.find(field => field.startsWith('worktree '))?.slice(9) ?? []);
  const [keys, stagedKey, originalKey] = await Promise.all([Promise.all(registered.map(realKey)), realKey(move.staged), realKey(move.path)]);
  const atStaged = keys.includes(stagedKey);
  const atOriginal = keys.includes(originalKey);
  const halfMoved = atOriginal && !existsSync(move.path) && await checkoutAdmin(move.staged) === move.admin;
  // A removal that stopped while it held the HEAD and index of this registration lets git use them again,
  // once the checkout git lists there still names the recorded admin folder.
  if (move.mark !== undefined && (halfMoved || atStaged && await stagedOwned(move))) await unlockCheckout(move.admin, move.mark);
  // Retired once its folder is emptied under its own lock: the registration stays locked and only the saved files are left.
  const emptied = atStaged && !lstatSync(move.staged, { throwIfNoEntry: false }) && await lockOwner(move) === 'own';
  if (!emptied && (atStaged || halfMoved)) {
    await withVacantCheckout(core, project, move.staged, async () => {
      if (halfMoved) {
        const repair = await git(['worktree', 'repair', move.staged]);
        if (repair.code !== 0) throw refused(`cannot repair ${move.staged}: ${repair.stderr.trim()}`, { path, staged: move.staged });
      }
      await restoreCheckout(move, git);
    });
  } else if (!emptied && (existsSync(move.staged) || atOriginal && await checkoutAdmin(move.path) !== move.admin)) {
    throw refused(`cannot verify the registered checkout at ${move.staged} for ${path}`, { path, staged: move.staged });
  }
  // Never moved, or moved back: a lock it published goes only while it is provably its own; an empty, partial or other one stays.
  if (!emptied) await releaseRetiredLock(move);
  await finishRemoval(core, move, git);
  core.journal.deleteSetting(key);
}

async function finishRemoval(core: Core, move: CheckoutMove, git?: CheckoutGit): Promise<void> {
  const recoveryPath = savedAt(move.staged);
  // Old interrupted moves can still have the pointer in saved/.git.
  for (const pointer of [heldPointerAt(move.staged), join(recoveryPath, '.git')]) {
    if (!lstatSync(pointer, { throwIfNoEntry: false })) continue;
    if (await checkoutAdmin(move.staged, pointer) !== move.admin) {
      throw refused(`cannot verify the Git pointer kept at ${pointer}`, { path: move.path });
    }
    await unlink(pointer);
  }
  await finishCheckoutRecovery(core, { path: move.path, commit: move.commit ?? null, recoveryPath }, git);
}

/**
 * The lock reason of a registration a settled removal retires: only its files
 * go. Git keeps its admin folder, and `git worktree prune` and `remove` pass
 * a locked one by. Its HEAD, index and reflogs stay gc roots; its loose
 * private refs (`refs/worktree/`, `refs/bisect/`, `refs/rewritten/`) and
 * `ORIG_HEAD` stay as files but are no root of gc, as for any worktree.
 * `git worktree unlock` then `prune` drops it.
 */
export const RETIRED_REASON = 'boite: retired (applied), only its files are removed';
const retiredLockText = (attempt: string) => `${RETIRED_REASON}; attempt ${attempt}\n`;

/** fsync of a folder, so that a name created in it outlives a crash. Windows has no handle on a folder for that. */
async function syncFolder(folder: string): Promise<void> {
  if (process.platform === 'win32') return;
  const handle = await open(folder, constants.O_RDONLY | (constants.O_DIRECTORY ?? 0) | NO_FOLLOW);
  try { await handle.sync(); }
  finally { await handle.close(); }
}

/**
 * Locks `move`'s registration for a retirement before anything else changes:
 * `<admin>/locked` created exclusively (a link or any file already there
 * fails it, nothing is followed), its device and inode recorded in the
 * journal before a byte is written, then the whole reason with `attempt` in
 * one write, synced with its folder. Why it cannot, or null; a lock it made
 * and could not complete stays, as any lock this attempt cannot prove its own.
 */
async function publishRetiredLock(core: Core, key: string, move: CheckoutMove, attempt: string): Promise<string | null> {
  const folder = lstatSync(move.admin, { bigint: true, throwIfNoEntry: false });
  if (!folder?.isDirectory()) return `its Git directory ${move.admin} is not a folder`;
  // Told from another lock by its inode: without one, none is made.
  if (folder.ino === 0n) return `the filesystem of ${move.admin} gives no inode to tell its lock by`;
  const lock: RetiredLock = { path: join(move.admin, 'locked'), attempt };
  move.lock = lock;
  // Recorded first: a recovery then knows this attempt may have made the lock.
  core.journal.setSetting(key, move);
  const handle = await open(lock.path, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | NO_FOLLOW, 0o666).catch((error: NodeJS.ErrnoException) => {
    if (error.code === 'EEXIST') return null;
    throw error;
  });
  if (handle === null) return 'git keeps it locked';
  try {
    const own = fstatSync(handle.fd, { bigint: true });
    if (!own.isFile() || own.ino === 0n) return `the filesystem of ${move.admin} gives no inode to tell its lock by`;
    move.lock = { ...lock, dev: String(own.dev), ino: String(own.ino) };
    core.journal.setSetting(key, move);
    const text = Buffer.from(retiredLockText(attempt));
    const { bytesWritten } = await handle.write(text, 0, text.length, 0);
    if (bytesWritten !== text.length) return `its lock was written in part (${bytesWritten} of ${text.length} bytes)`;
    await handle.sync();
  } finally { await handle.close(); }
  await syncFolder(move.admin);
  return null;
}

/**
 * Whose `locked` `move`'s registration has: `own` only when it is the very
 * file the journal recorded (device and inode, no link followed) and holds
 * all of this attempt's reason, `absent` when there is none, else `other`
 * (another hand's, an empty or partial one, or one that cannot be read).
 */
async function lockOwner(move: CheckoutMove): Promise<'own' | 'absent' | 'other'> {
  const path = move.lock?.path ?? join(move.admin, 'locked');
  if (!lstatSync(path, { throwIfNoEntry: false })) return 'absent';
  const lock = move.lock;
  if (lock?.ino === undefined || lock.dev === undefined) return 'other';
  const found = await readSmall(path);
  return found !== null && String(found.dev) === lock.dev && String(found.ino) === lock.ino && found.text === retiredLockText(lock.attempt) ? 'own' : 'other';
}

/** Removes the retiring lock only while it is this attempt's; any other stays. */
async function releaseRetiredLock(move: CheckoutMove): Promise<void> {
  if (move.lock !== undefined && await lockOwner(move) === 'own') await unlink(move.lock.path);
}

/** Git removes the administrative directory last. If reused, it points to a new registered checkout. */
async function registrationGone(move: CheckoutMove): Promise<boolean> {
  if (!lstatSync(move.admin, { throwIfNoEntry: false })) return true;
  const current = (await readSmall(join(move.admin, 'gitdir')))?.text.trimEnd();
  if (!current) return false;
  const pointer = resolve(move.admin, current);
  const checkout = dirname(pointer);
  return basename(pointer) === '.git' && await realKey(checkout) !== await realKey(move.staged)
    && await checkoutAdmin(checkout) === move.admin;
}

/** Whether `move`'s retirement finished: its own lock on a registration that still points at the staged checkout. */
async function retiredHere(move: CheckoutMove): Promise<boolean> {
  const gitdir = (await readSmall(join(move.admin, 'gitdir')))?.text.trimEnd();
  return gitdir !== undefined && gitdir !== '' && await lockOwner(move) === 'own'
    && await realKey(resolve(move.admin, gitdir)) === await realKey(join(move.staged, '.git'));
}

/** Inventory publishes the files of completed removals, leaving unfinished Git moves to checkout reopening. */
export async function publishInterruptedCheckoutRecoveries(core: Core, registered: (repository: string, work: () => Promise<void>) => Promise<void>): Promise<void> {
  const rows = core.journal.db.query('SELECT key FROM settings WHERE key GLOB ?').all(`${MOVE_PREFIX}*`) as { key: string }[];
  for (const { key } of rows) {
    const move = core.journal.getSetting(key) as CheckoutMove | undefined;
    if (!move || core.worktrees.reservations.holder(move.staged) !== null) continue;
    const repository = dirname(dirname(move.admin));
    const temporary = dirname(move.staged);
    try {
      await registered(repository, async () => {
        // Re-read after taking the gate: an open or another inventory may have finished this move.
        const current = core.journal.getSetting(key) as CheckoutMove | undefined;
        if (current?.staged !== move.staged || !stagedForRemoval(move.staged)
          || keyOf(dirname(temporary)) !== keyOf(dirname(move.path)) || await moveKey(move.path) !== key
          || !lstatSync(temporary, { throwIfNoEntry: false })?.isDirectory() || lstatSync(move.staged, { throwIfNoEntry: false })
          || !lstatSync(savedAt(move.staged), { throwIfNoEntry: false })?.isDirectory()) return;
        // Pending while the lock cannot be proved this attempt's, or the registration proved gone.
        const retired = await retiredHere(move);
        if (!retired && !await registrationGone(move)) return;
        if (retired && move.mark !== undefined && await stagedOwned(move)) await unlockCheckout(move.admin, move.mark);
        await finishRemoval(core, move);
        core.journal.deleteSetting(key);
      });
    } catch (error) {
      core.log('warn', `could not publish checkout recovery at ${savedAt(move.staged)}: ${messageOf(error)}`);
    }
  }
}

export interface CheckoutPreparation {
  branch: string;
  head: string;
  undo(cwd: string, git: CheckoutGit, capture: (names: string[]) => Promise<string>): Promise<void>;
}

/**
 * What a settled removal proved: the branch, its head and the folder (`lstat`
 * device and inode) it checked. With `retire`, only the checkout's files go:
 * the registration stays, locked with `RETIRED_REASON`, and with it the
 * worktree's admin folder (HEAD, index, reflogs, private refs, ORIG_HEAD).
 */
export interface SettledCheckout {
  branch: string;
  head: string;
  folder: { dev: bigint; ino: bigint };
  retire?: true;
}

/**
 * Reclaims a clean directory only by rmdir, then asks Git to remove its
 * obsolete registration. With `settled`, the checkout must still be there
 * and on that branch at that head once staged, and its HEAD and index stay
 * locked from that check until Git has removed the registration or, when it
 * retires, until the folder is gone: no other git can leave the proved
 * commit, or stage work, that only this registration would hold. Without its
 * folder nothing is checked, so a settled removal refuses: git would drop the
 * registration's HEAD and index. A settled removal also refuses another
 * folder than the one checked, and a tracked file git status was told to
 * skip (assume-unchanged, or a present skip-worktree entry). A retiring one
 * first publishes its own lock on the registration (`publishRetiredLock`),
 * before the checkout moves; an existing lock keeps the worktree. It never
 * removes or prunes the registration, keeps that lock once the folder is
 * gone, and on any failure moves the checkout back before it releases the
 * lock, and only while the lock is provably its own.
 */
export async function removeCleanCheckout(core: Core, path: string, git: CheckoutGit, preparation?: CheckoutPreparation, settled?: SettledCheckout): Promise<CheckoutGitResult> {
  if (!existsSync(path)) return settled ? failure(`${path} is gone: its registration stays with its HEAD and index`) : git(['worktree', 'remove', path]);
  const admin = await checkoutAdmin(path);
  if (!admin) return failure(`cannot verify the Git directory of ${path}`);
  const key = await moveKey(path);
  if (core.journal.getSetting(key)) return failure(`an interrupted removal of ${path} still needs recovery`);
  const head = await git(['-C', path, 'rev-parse', '--verify', 'HEAD^{commit}']);
  if (head.code !== 0) return head;
  const commit = head.stdout.trim();
  if (!/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(commit)) return failure(`cannot verify the Git commit of ${path}`);
  if (settled && commit !== settled.head) return failure(`${path} is no longer at the commit its removal proved`);
  const temporary = mkdtempSync(join(dirname(path), TEMPORARY_PREFIX));
  const staged = join(temporary, 'checkout');
  const saved = savedAt(staged);
  const move: CheckoutMove = { path, staged, admin, commit };
  const release = core.worktrees.reservations.reserve(staged, [await realKey(temporary)]);
  let removed = false;
  // The mark once this attempt created it: only its links are released.
  let locked: string | null = null;
  // Once this attempt published the lock that retires the registration.
  let retired = false;
  try {
    core.journal.setSetting(key, move);
    if (settled?.retire) {
      // First, while the checkout is at its registered path: no prune takes a locked registration while its pointer moves.
      const unlockable = await publishRetiredLock(core, key, move, randomUUID());
      if (unlockable !== null) return failure(`cannot lock the registration of ${path}: ${unlockable}`);
      retired = true;
    }
    // Git moves its own locked registration only when forced twice.
    const moved = await git(['worktree', 'move', ...(retired ? ['-f', '-f'] : []), path, staged]);
    if (moved.code !== 0) return moved;
    if (settled) {
      // A reftable keeps HEAD where a lock file does not reach.
      if (lstatSync(join(admin, 'reftable'), { throwIfNoEntry: false })) return failure(`cannot hold the HEAD and index of ${path}: its HEAD is in a reftable this removal cannot lock`);
      const mark = `boite-removal-${randomUUID()}.mark`;
      // Recorded first: a recovery after a crash releases the links to this mark and nothing else.
      core.journal.setSetting(key, { ...move, mark });
      await markCheckout(admin, mark);
      locked = mark;
      // A lock is told from another git's by the marker's inode: without one, none is taken.
      if (markIdentity(admin, mark) === null) return failure(`cannot hold the HEAD and index of ${path}: its filesystem gives the lock marker no inode to compare`);
      const unlockable = await lockCheckout(admin, mark);
      if (unlockable !== null) return failure(`cannot hold the HEAD and index of ${path}: ${unlockable}`);
      const branch = await git(['-C', staged, 'symbolic-ref', '-q', 'HEAD']);
      const current = await git(['-C', staged, '--no-replace-objects', 'rev-parse', '--verify', 'HEAD^{commit}']);
      if (branch.code !== 0 || current.code !== 0 || branch.stdout.trim() !== `refs/heads/${settled.branch}` || current.stdout.trim() !== settled.head) {
        return failure(`${path} left ${settled.branch} at the commit its removal proved`);
      }
      // A move keeps the folder itself: another checkout made at that path since the check is another folder.
      const folder = lstatSync(staged, { bigint: true, throwIfNoEntry: false });
      if (!folder || folder.dev !== settled.folder.dev || folder.ino !== settled.folder.ino) return failure(`${path} is no longer the checkout its removal checked`);
    }
    if (preparation) {
      // Check ownership again after moving out of the public path and before
      // undoing any of the unpublished transfer's imported changes.
      const local: CheckoutGit = (args, index) => git(['-C', staged, ...args], index);
      const branch = await local(['symbolic-ref', '-q', 'HEAD']);
      const current = await local(['rev-parse', '--verify', 'HEAD^{commit}']);
      if (branch.code !== 0 || current.code !== 0 || branch.stdout.trim() !== preparation.branch || current.stdout.trim() !== preparation.head) {
        return failure('the checkout changed branch or commit before import cleanup');
      }
      await preparation.undo(staged, local, async names => {
        const obstruction = await setAside(staged, saved, names);
        if (obstruction !== null) throw refused(obstruction, { path });
        return saved;
      });
    }
    const status = await git(statusArgs(staged));
    if (status.code !== 0) return status;
    if (status.stdout || status.stderr) return failure('the checkout has uncommitted files, including ignored files');
    if (settled) {
      // Status skips a file git was told not to look at: an edit there would show nowhere.
      const flags = await git(['-C', staged, 'ls-files', '-v', '-z']);
      if (flags.code !== 0) return flags;
      const hidden = flags.stdout.split('\0').filter(Boolean).find(row => /^[a-z]/.test(row)
        || row.startsWith('S ') && lstatSync(join(staged, row.slice(2)), { throwIfNoEntry: false }) !== undefined);
      if (hidden !== undefined) return failure(`git status does not look at the tracked file ${hidden.slice(2)} (assume-unchanged or skip-worktree)`);
    }
    const tracked = await git(['-C', staged, 'ls-files', '-z']);
    if (tracked.code !== 0) return tracked;
    const files = [...new Set(tracked.stdout.split('\0').filter(Boolean)), '.git'];
    const obstruction = await setAside(staged, saved, files);
    if (obstruction !== null) return failure(obstruction);
    if (await checkoutAdmin(saved) !== admin) return failure('the Git directory changed during cleanup');
    const savedStatus = await git(statusArgs(saved));
    if (savedStatus.code !== 0) return savedStatus;
    if (savedStatus.stdout || savedStatus.stderr) return failure('the tracked files changed during cleanup');
    await rename(join(saved, '.git'), heldPointerAt(staged));
    try { await emptyDirectories(staged); }
    catch (error) {
      if (['ENOTEMPTY', 'EEXIST'].includes((error as NodeJS.ErrnoException).code ?? '')) return failure('a file appeared during cleanup');
      throw error;
    }
    const result = retired ? { code: 0, stdout: '', stderr: '' } : await git(['worktree', 'remove', staged]);
    if (result.code !== 0) return result;
    removed = true;
    if (retired && locked !== null) {
      // A retired registration keeps its admin folder: its HEAD and index are git's again.
      await unlockCheckout(admin, locked);
      locked = null;
    }
    // A writer with a tracked file already open can still have changed it while Git ran.
    await finishRemoval(core, move, git);
    core.journal.deleteSetting(key);
    return result;
  } finally {
    try {
      if (!removed) {
        if (locked !== null) await unlockCheckout(admin, locked);
        // Moved back first, then its own lock released; an empty, partial or other lock stays.
        if (existsSync(staged) || existsSync(saved)) await restoreCheckout(move, git);
        await releaseRetiredLock(move);
        await rmdir(temporary);
        core.journal.deleteSetting(key);
      }
    }
    finally { release(); }
  }
}
