import { existsSync, lstatSync, mkdtempSync } from 'node:fs';
import { link, lstat, mkdir, readdir, readFile, readlink, realpath, rename, rm, rmdir, symlink, unlink } from 'node:fs/promises';
import { basename, dirname, join, relative, resolve } from 'node:path';
import type { Project, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Core } from './core.ts';
import { inside, keyOf } from './checkouts.ts';
import { finishCheckoutRecovery, type CheckoutGit, type CheckoutGitResult } from './checkout-recovery.ts';
import { messageOf, refused } from './errors.ts';
import { threadFolders, threadsInFolders } from './journal/thread-rows.ts';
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

/**
 * Resolve folders asynchronously, then re-read every occupant in the final
 * synchronous check. Only the threads whose folder leads here are read: a
 * core with thousands of retired subagents has almost none.
 */
async function occupancy(core: Core, path: string, retiring: ThreadId | readonly ThreadId[] = []): Promise<() => Occupant | null | 'moved'> {
  const retiringIds: readonly ThreadId[] = typeof retiring === 'string' ? [retiring] : retiring;
  const key = await realKey(path);
  const folders = (drafts: readonly ThreadSummary[]): string[] => [...threadFolders(core.journal.db), ...drafts.map(thread => thread.cwd)];
  const keys = new Map<string, string>();
  await Promise.all([...new Set(folders(core.drafts.threads()))].map(async cwd => { keys.set(cwd, await realKey(cwd)); }));
  return () => {
    const drafts = core.drafts.threads();
    if (folders(drafts).some(cwd => !keys.has(cwd))) return 'moved';
    const here = new Set([...keys].filter(([, at]) => inside(key, at)).map(([cwd]) => cwd));
    const occupants: Occupant[] = [
      ...threadsInFolders(core.journal.db, [...here]).map(thread => ({ thread, draft: false })),
      ...drafts.filter(thread => here.has(thread.cwd)).map(thread => ({ thread, draft: true })),
    ];
    return occupants.find(({ thread, draft }) => {
      // Only the cleanup's own idle rows may relinquish their checkout without archive.
      // Processes, terminals or a resumed turn still hold it, just like any other occupant.
      const retiring = retiringIds.includes(thread.id) && (thread.status === 'idle' || thread.status === 'error');
      return occupiesCheckout(core, draft || retiring ? { ...thread, deleted: true } : thread);
    }) ?? null;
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

export async function assertCheckoutVacant(core: Core, project: Project, path: string, retiring: readonly ThreadId[] = []): Promise<void> {
  for (;;) {
    const holder = (await occupancy(core, path, retiring))();
    if (holder === 'moved') continue;
    refuseOccupied(project, path, holder);
    return;
  }
}

/**
 * No await separates the final occupancy check, `late` and the reservation,
 * held through the actual deletion.
 */
export async function withVacantCheckout<T>(core: Core, project: Project, path: string, remove: () => Promise<T>, aliases: readonly string[] = [], retiring?: ThreadId | readonly ThreadId[], late?: () => string | null): Promise<T> {
  const keys = await Promise.all([path, ...aliases].map(realKey));
  for (;;) {
    const holder = (await occupancy(core, path, retiring))();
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

interface CheckoutMove { path: string; staged: string; admin: string; commit?: string }
const TEMPORARY_PREFIX = '.boite-removing-';
const MOVE_PREFIX = 'checkout-removal:';
const moveKey = async (path: string) => `${MOVE_PREFIX}${keyOf(join(await realKey(dirname(path)), basename(path)))}`;
const savedAt = (staged: string) => join(dirname(staged), 'saved');
const heldPointerAt = (staged: string) => join(dirname(staged), 'git-pointer');

/** An interrupted cleanup must be restored by its owner before the sweep can see it. */
export function stagedForRemoval(path: string): boolean {
  return basename(path) === 'checkout' && basename(dirname(path)).startsWith(TEMPORARY_PREFIX);
}

async function checkoutAdmin(path: string, dotGit = join(path, '.git')): Promise<string | null> {
  try {
    if (!(await lstat(dotGit)).isFile()) return null;
    const pointer = /^gitdir: (.+)$/.exec((await readFile(dotGit, 'utf8')).trimEnd())?.[1];
    return pointer ? realKey(resolve(path, pointer)) : null;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === 'ENOENT') return null;
    throw error;
  }
}

const failure = (stderr: string): CheckoutGitResult => ({ code: 1, stdout: '', stderr });
const statusArgs = (path: string) => ['-C', path, '-c', 'core.fsmonitor=', 'status', '--porcelain=v1', '-z', '--untracked-files=normal', '--ignored=matching'];

/** Folders whose contents are rebuilt by tools, never a repository someone works in. */
const REBUILT = new Set(['node_modules']);
/** Entries an ignored folder may hold before the search for a nested repository gives up. */
const IGNORED_SCAN_MAX = 200_000;

/** The first `.git` entry under `root`, `null` when none, or `'too-many'` past the bound. Symlinks are not followed. */
export async function nestedRepository(root: string, budget = { left: IGNORED_SCAN_MAX }): Promise<string | null | 'too-many'> {
  const pending = [root];
  while (pending.length > 0) {
    const dir = pending.pop()!;
    let entries;
    try { entries = await readdir(dir, { withFileTypes: true }); }
    catch (error) {
      if (['ENOENT', 'ENOTDIR'].includes((error as NodeJS.ErrnoException).code ?? '')) continue;
      throw error;
    }
    for (const entry of entries) {
      if (--budget.left < 0) return 'too-many';
      if (entry.name === '.git') return join(dir, entry.name);
      if (entry.isDirectory() && !REBUILT.has(entry.name)) pending.push(join(dir, entry.name));
    }
  }
  return null;
}

/**
 * Deletes what git ignores in a staged checkout, after checking that no
 * ignored folder holds a repository of its own. Tracked and untracked files
 * are left for the status check that follows. Null once done, else why not.
 */
async function dropIgnored(staged: string, git: CheckoutGit): Promise<string | null> {
  const status = await git(['-C', staged, '-c', 'core.fsmonitor=', 'status', '--porcelain=v1', '-z', '--untracked-files=normal', '--ignored=matching']);
  if (status.code !== 0) return `git status failed: ${status.stderr.trim() || `exit ${status.code}`}`;
  const records = status.stdout.split('\0').filter(Boolean);
  const ignored = records.filter(record => record.startsWith('!! ')).map(record => record.slice(3).replace(/\/$/, ''));
  // Anything else keeps the checkout; the status check names it.
  if (ignored.length === 0 || ignored.length < records.length) return null;
  const root = await realKey(staged);
  const budget = { left: IGNORED_SCAN_MAX };
  for (const name of ignored) {
    const target = resolve(staged, name);
    if (!inside(keyOf(staged), keyOf(target)) || target === staged) return `git named an ignored path outside the checkout: ${name}`;
    await containedParent(root, target);
    const info = await lstat(target).catch(() => null);
    if (info?.isDirectory()) {
      const nested = await nestedRepository(target, budget);
      if (nested === 'too-many') return `its ignored files are too many to check for a repository inside them (over ${IGNORED_SCAN_MAX})`;
      if (nested !== null) return `the ignored folder ${name} holds a git repository (${relative(staged, nested)})`;
    }
  }
  for (const name of ignored) await rm(resolve(staged, name), { recursive: true, force: true });
  return null;
}

/**
 * Commits only the checkout's own HEAD log and per-worktree refs reach: they
 * go with its administrative folder, so each gets a ref under `prefix`.
 */
async function keepOrphans(core: Core, staged: string, prefix: string, git: CheckoutGit): Promise<string | null> {
  const log = await git(['-C', staged, 'log', '-g', '--format=%H', 'HEAD', '--']);
  // A HEAD with no log yet (`core.logAllRefUpdates` off) has nothing only it holds.
  const own = await git(['-C', staged, 'for-each-ref', '--format=%(objectname)', 'refs/worktree/', 'refs/bisect/']);
  if (own.code !== 0) return `git could not list the checkout's own refs: ${own.stderr.trim() || `exit ${own.code}`}`;
  const candidates = [...new Set([...(log.code === 0 ? log.stdout : '').split('\n'), ...own.stdout.split('\n')].map(line => line.trim()).filter(Boolean))];
  if (candidates.length === 0) return null;
  if (candidates.length > 2_000) return `its HEAD log names ${candidates.length} commits: too many to check one by one`;
  const orphans = await git(['-C', staged, 'rev-list', '--ignore-missing', ...candidates, '--not', '--branches', '--tags', '--remotes']);
  if (orphans.code !== 0) return `git could not tell which commits only this checkout holds: ${orphans.stderr.trim() || `exit ${orphans.code}`}`;
  const unreached = new Set(orphans.stdout.split('\n').map(line => line.trim()).filter(Boolean));
  // Each commit of the log no branch, tag or remote reaches gets its own ref; its ancestors come with it.
  const tips = candidates.filter(sha => unreached.has(sha));
  if (tips.length === 0) return null;
  if (tips.length > 100) return `${tips.length} commits only its HEAD log holds: too many to keep by ref`;
  for (const sha of tips) {
    const created = await git(['-C', staged, 'update-ref', `${prefix}/${sha}`, sha]);
    if (created.code !== 0) return `git could not keep the commit ${sha} only this checkout holds: ${created.stderr.trim() || `exit ${created.code}`}`;
  }
  core.log('info', `kept ${tips.length} commit${tips.length === 1 ? '' : 's'} only the HEAD log of ${staged} reached under ${prefix}`, { source: 'worktree-cleanup', event: 'worktrees.orphansKept' });
  return null;
}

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

async function restoreCheckout(move: CheckoutMove, git: CheckoutGit): Promise<void> {
  const { path, staged, admin } = move;
  const saved = savedAt(staged);
  const pointer = heldPointerAt(staged);
  if (await checkoutAdmin(staged) !== admin && await checkoutAdmin(saved) !== admin && await checkoutAdmin(staged, pointer) !== admin) {
    throw refused(`cannot prove the checkout staged for ${path} still belongs to ${admin}`, { path, staged });
  }
  if (lstatSync(path, { throwIfNoEntry: false })) throw refused(`cannot restore ${path}: it already exists; the checkout stays at ${staged}`, { path, staged });
  if (!existsSync(staged)) await mkdir(staged);
  if (existsSync(saved)) await putBack(saved, staged);
  if (existsSync(pointer)) await restoreFile(pointer, join(staged, '.git'));
  const restored = await git(['worktree', 'move', staged, path]);
  if (restored.code !== 0) throw refused(`cannot restore ${path} from ${staged}: ${restored.stderr.trim() || `git exited ${restored.code}`}`, { path, staged });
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
  if (atStaged || halfMoved) {
    await withVacantCheckout(core, project, move.staged, async () => {
      if (halfMoved) {
        const repair = await git(['worktree', 'repair', move.staged]);
        if (repair.code !== 0) throw refused(`cannot repair ${move.staged}: ${repair.stderr.trim()}`, { path, staged: move.staged });
      }
      await restoreCheckout(move, git);
    });
  } else if (existsSync(move.staged) || atOriginal && await checkoutAdmin(move.path) !== move.admin) {
    throw refused(`cannot verify the registered checkout at ${move.staged} for ${path}`, { path, staged: move.staged });
  }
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

/** Git removes the administrative directory last. If reused, it points to a new registered checkout. */
async function registrationGone(move: CheckoutMove): Promise<boolean> {
  if (!lstatSync(move.admin, { throwIfNoEntry: false })) return true;
  const current = (await readFile(join(move.admin, 'gitdir'), 'utf8')).trimEnd();
  if (!current) return false;
  const pointer = resolve(move.admin, current);
  const checkout = dirname(pointer);
  return basename(pointer) === '.git' && await realKey(checkout) !== await realKey(move.staged)
    && await checkoutAdmin(checkout) === move.admin;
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
          || !lstatSync(savedAt(move.staged), { throwIfNoEntry: false })?.isDirectory() || !await registrationGone(move)) return;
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

/** What a settled removal proved: the branch, its head and the folder (`lstat` device and inode) it checked. */
export interface SettledCheckout {
  branch: string;
  head: string;
  folder: { dev: bigint; ino: bigint };
  /**
   * Files git ignores (`node_modules`, build output) are deleted rather than
   * keeping the checkout, once it is staged where no process may start. An
   * ignored folder holding a git repository still keeps it.
   */
  dropIgnored?: boolean;
  /**
   * Commits only this checkout's HEAD log or its own refs (`refs/worktree/`,
   * `refs/bisect/`) reach would go with its administrative folder: each gets a
   * ref under this prefix first, so nothing committed is ever lost.
   */
  keepOrphansUnder?: string;
}

/**
 * Reclaims a clean directory only by rmdir, then asks Git to remove its
 * obsolete registration. With `settled`, the checkout must still be there,
 * at that head before the move, and once staged still be the folder
 * checked, on that branch at that head. Without its folder nothing is
 * checked, so a settled removal refuses: git would drop the registration's
 * HEAD and index. A settled removal also refuses a tracked file git status
 * was told to skip (assume-unchanged, or a present skip-worktree entry).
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
  const move = { path, staged, admin, commit };
  const release = core.worktrees.reservations.reserve(staged, [await realKey(temporary)]);
  let removed = false;
  try {
    core.journal.setSetting(key, move);
    const moved = await git(['worktree', 'move', path, staged]);
    if (moved.code !== 0) return moved;
    if (settled) {
      // A move keeps the folder itself: another checkout made at that path since the check is another folder.
      const folder = lstatSync(staged, { bigint: true, throwIfNoEntry: false });
      if (!folder || folder.dev !== settled.folder.dev || folder.ino !== settled.folder.ino) return failure(`${path} is no longer the checkout its removal checked`);
      const branch = await git(['-C', staged, 'symbolic-ref', '-q', 'HEAD']);
      const current = await git(['-C', staged, 'rev-parse', '--verify', 'HEAD^{commit}']);
      if (branch.code !== 0 || current.code !== 0 || branch.stdout.trim() !== `refs/heads/${settled.branch}` || current.stdout.trim() !== settled.head) {
        return failure(`${path} left ${settled.branch} at the commit its removal proved`);
      }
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
    if (settled?.dropIgnored) {
      const dropped = await dropIgnored(staged, git);
      if (dropped !== null) return failure(dropped);
    }
    if (settled?.keepOrphansUnder) {
      const kept = await keepOrphans(core, staged, settled.keepOrphansUnder, git);
      if (kept !== null) return failure(kept);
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
    const result = await git(['worktree', 'remove', staged]);
    if (result.code !== 0) return result;
    removed = true;
    // A writer with a tracked file already open can still have changed it while Git ran.
    await finishRemoval(core, move, git);
    core.journal.deleteSetting(key);
    return result;
  } finally {
    try {
      if (!removed) {
        if (existsSync(staged) || existsSync(saved)) await restoreCheckout(move, git);
        await rmdir(temporary);
        core.journal.deleteSetting(key);
      }
    }
    finally { release(); }
  }
}
