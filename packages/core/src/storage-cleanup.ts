/*
 * Scratch folders (`storageCleanup.scratchFolders`, for instance
 * `~/projects/.temp`): each direct subfolder is an agent's scratch space for
 * one task. One untouched for `scratchAfterDays` is deleted, unless its name is
 * in `scratchKeep` or something in it could still be work:
 * - a git repository with uncommitted changes, untracked files, commits no
 *   remote-tracking branch has (stashes included), or worktrees elsewhere;
 *   a linked worktree of a repository elsewhere with uncommitted changes or a
 *   detached head no ref holds (its branch outlives the folder);
 * - a Boite project, or a conversation not put away, inside it;
 * - a process whose working directory is inside it (Linux, from `/proc`);
 * - more files than the bounded search reads, so nothing above can be told.
 * Its age is the newest change the search sees, folders such as
 * `node_modules` left unread. A deletion first renames the folder to
 * `.boite-trash-*` beside it, so a half-finished one is never mistaken for
 * scratch and the next pass finishes it.
 *
 * Also `storage.cleanup`: this and the worktree rules (`worktree-cleanup.ts`)
 * over everything at once, listed first, applied on request.
 */

import { randomUUID } from 'node:crypto';
import { existsSync } from 'node:fs';
import { lstat, readdir, readlink, realpath, rename, rm } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join, parse, relative, resolve } from 'node:path';
import { storageCleanupOf, type StorageCleanupItem, type ThreadId } from '@boite/contracts';
import type { Core } from './core.ts';
import { inside, keyOf, physicalKey } from './checkouts.ts';
import { invalidParams, messageOf } from './errors.ts';
import { git as readGit } from './git/read.ts';

const DAY_MS = 24 * 60 * 60_000;
const START_DELAY_MS = 10 * 60_000;
const INTERVAL_MS = 6 * 60 * 60_000;
const TRASH_PREFIX = '.boite-trash-';
const TRACE = 'storage-cleanup' as ThreadId;
/** Entries one scratch folder's search reads before it gives up dating and checking it. */
export const SCRATCH_SCAN_MAX = 200_000;
/** Repositories one scratch folder may hold before it is kept unchecked. */
const SCRATCH_REPOS_MAX = 50;
/**
 * Folders tools rebuild: their contents are neither dated nor searched for
 * repositories. A build running in one has its process in the folder.
 */
const REBUILT = new Set(['node_modules', '.venv', 'venv', '__pycache__', '.gradle', '.next', '.svelte-kit', '.turbo', '.cache', 'target', 'DerivedDataCache', 'Intermediate']);

export interface ScratchScan {
  /** The newest modification time seen, the folder's own included. */
  newest: number;
  /** Folders holding a `.git` entry, the scratch folder itself included. */
  repositories: string[];
  /** The search stopped at `SCRATCH_SCAN_MAX` entries. */
  truncated: boolean;
}

/** Dates a scratch folder and finds its repositories, without following symlinks or entering rebuilt folders and `.git`. */
export async function scanScratch(root: string, max = SCRATCH_SCAN_MAX): Promise<ScratchScan> {
  const scan: ScratchScan = { newest: (await lstat(root)).mtimeMs, repositories: [], truncated: false };
  const pending = [root];
  let left = max;
  while (pending.length > 0) {
    const dir = pending.pop()!;
    let entries;
    try { entries = await readdir(dir, { withFileTypes: true }); }
    catch (error) {
      if (['ENOENT', 'ENOTDIR', 'EACCES', 'EPERM'].includes((error as NodeJS.ErrnoException).code ?? '')) continue;
      throw error;
    }
    for (const entry of entries) {
      if (--left < 0) {
        scan.truncated = true;
        return scan;
      }
      const path = join(dir, entry.name);
      // Git's own folder changes when anything reads the repository: it dates nothing.
      if (entry.name === '.git') {
        scan.repositories.push(dir);
        continue;
      }
      const info = await lstat(path).catch(() => null);
      if (info === null) continue;
      if (info.mtimeMs > scan.newest) scan.newest = info.mtimeMs;
      if (info.isDirectory() && !REBUILT.has(entry.name)) pending.push(path);
    }
  }
  return scan;
}

/**
 * A path as the filesystem names it, links followed, so it compares with the
 * scratch folders, which are read through their real path (`/var` is
 * `/private/var` on macOS). A missing path keeps its name under its nearest
 * existing parent.
 */
function realKey(path: string): string {
  return physicalKey(path) ?? keyOf(path);
}

/** The working directories of this user's processes, from `/proc` on Linux; empty elsewhere. */
async function processFolders(): Promise<string[]> {
  if (process.platform !== 'linux') return [];
  const pids = await readdir('/proc').catch(() => [] as string[]);
  const folders = await Promise.all(pids.filter(pid => /^\d+$/.test(pid)).map(pid => readlink(`/proc/${pid}/cwd`).catch(() => null)));
  return folders.filter((folder): folder is string => folder !== null).map(folder => keyOf(folder.replace(/ \(deleted\)$/, '')));
}

export interface ScratchCleanupOptions {
  startDelayMs?: number;
  intervalMs?: number;
}

export class ScratchCleanup {
  readonly #core: Core;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #pending: Promise<unknown> | null = null;
  #closed = false;
  private readonly startDelayMs: number;
  private readonly intervalMs: number;

  constructor(core: Core, options: ScratchCleanupOptions = {}) {
    this.#core = core;
    this.startDelayMs = options.startDelayMs ?? START_DELAY_MS;
    this.intervalMs = options.intervalMs ?? INTERVAL_MS;
  }

  start(): void {
    const schedule = (delay: number): void => {
      if (this.#closed) return;
      this.#timer = setTimeout(() => {
        void this.sweep(true).catch((error: unknown) => {
          this.#core.log('warn', `scratch cleanup pass failed: ${messageOf(error)}`, { source: 'storage-cleanup', event: 'scratch.cleanupFailed' });
        }).finally(() => schedule(this.intervalMs));
      }, delay);
      this.#timer.unref();
    };
    schedule(this.startDelayMs);
  }

  async close(): Promise<void> {
    this.#closed = true;
    if (this.#timer) clearTimeout(this.#timer);
    await this.#pending?.catch(() => undefined);
  }

  /** Every scratch folder once: deleted with `apply` when its rules allow, each reported. One pass at a time. */
  async sweep(apply: boolean): Promise<StorageCleanupItem[]> {
    while (this.#pending !== null) await this.#pending.catch(() => undefined);
    if (this.#closed || this.#core.journal.isClosed()) return [];
    const work = this.#sweep(apply);
    this.#pending = work.finally(() => { this.#pending = null; });
    return work;
  }

  async #sweep(apply: boolean): Promise<StorageCleanupItem[]> {
    const rules = storageCleanupOf(this.#core.settings.get());
    const items: StorageCleanupItem[] = [];
    for (const folder of rules.scratchFolders) {
      if (this.#closed || this.#core.stopping) break;
      try {
        items.push(...await this.#folder(resolve(folder), rules.scratchAfterDays, new Set(rules.scratchKeep), apply));
      } catch (error) {
        this.#core.log('info', `scratch cleanup skipped ${folder}: ${messageOf(error)}`, { source: 'storage-cleanup', event: 'scratch.cleanupSkipped' });
      }
    }
    return items;
  }

  async #folder(folder: string, afterDays: number, keep: ReadonlySet<string>, apply: boolean): Promise<StorageCleanupItem[]> {
    const real = await realpath(folder).catch(() => null);
    if (real === null) return [];
    const key = keyOf(real);
    // A whole disk, the home folder or a checkout: its subfolders are not anyone's scratch.
    if (parse(key).root === key || key === keyOf(homedir()) || existsSync(join(real, '.git'))) {
      this.#core.log('warn', `scratch cleanup skipped ${folder}: a disk, the home folder or a git checkout is not a scratch folder`, { source: 'storage-cleanup', event: 'scratch.cleanupSkipped' });
      return [];
    }
    const entries = await readdir(real, { withFileTypes: true });
    // A deletion that stopped half way is finished first: it is no one's folder any more.
    for (const entry of entries) {
      if (entry.name.startsWith(TRASH_PREFIX) && entry.isDirectory() && apply) await rm(join(real, entry.name), { recursive: true, force: true }).catch(() => undefined);
    }
    const items: StorageCleanupItem[] = [];
    // Read once per pass; the deletion reads it again just before it acts.
    const running = await processFolders();
    for (const entry of entries) {
      if (this.#closed || this.#core.stopping) break;
      if (!entry.isDirectory() || entry.name.startsWith('.')) continue;
      const path = join(real, entry.name);
      const item = (action: StorageCleanupItem['action'], reason: string): StorageCleanupItem => ({ kind: 'scratch', path, projectId: null, branch: null, action, reason });
      if (keep.has(entry.name)) {
        items.push(item('keep', 'kept by name (storageCleanup.scratchKeep)'));
        continue;
      }
      let why: string | null;
      const linked = new Set<string>();
      try {
        why = await this.#keeps(path, afterDays, linked, running);
      } catch (error) {
        why = `it could not be checked: ${messageOf(error)}`;
      }
      if (why !== null) {
        items.push(item('keep', why));
        continue;
      }
      const reason = `untouched for ${afterDays} days or more, no git work and nothing running in it`;
      if (!apply) {
        items.push(item('remove', reason));
        continue;
      }
      items.push(await this.#delete(real, path, reason, item, linked));
    }
    return items;
  }

  /** Why a scratch folder stays, or null when it may go. */
  async #keeps(path: string, afterDays: number, linked: Set<string>, running: readonly string[]): Promise<string | null> {
    const busy = await this.#busy(path, running);
    if (busy !== null) return busy;
    const scan = await scanScratch(path);
    if (scan.truncated) return `over ${SCRATCH_SCAN_MAX} files: too many to date it and check it for git work; delete it by hand or keep it by name`;
    const age = Math.floor((Date.now() - scan.newest) / DAY_MS);
    if (age < afterDays) return `changed ${age} day${age === 1 ? '' : 's'} ago, kept for ${afterDays}`;
    if (scan.repositories.length > SCRATCH_REPOS_MAX) return `${scan.repositories.length} git repositories: too many to check`;
    for (const repository of scan.repositories) {
      const why = await this.#unsaved(path, repository, linked);
      if (why !== null) return why;
    }
    return null;
  }

  /** A project, a conversation not put away or a process in it; null when none. */
  async #busy(path: string, running?: readonly string[]): Promise<string | null> {
    const key = keyOf(await realpath(path));
    // Both sides as the filesystem names them: a project added through a link is still inside.
    const project = this.#core.journal.listProjects().find(project => inside(key, realKey(project.path)));
    if (project) return `the Boite project ${project.name} is inside it`;
    const thread = this.#core.threads.list({}).find(thread => !thread.archived && inside(key, realKey(thread.cwd)));
    if (thread) return `the conversation "${thread.title}" (${thread.id}) works in it`;
    const working = (running ?? await processFolders()).find(folder => inside(key, folder));
    if (working) return `a process works in ${working}`;
    return null;
  }

  /** What a repository in it holds that is nowhere else, or null. */
  async #unsaved(root: string, repository: string, linked: Set<string>): Promise<string | null> {
    const where = relative(root, repository) || '.';
    const run = (args: string[]) => readGit(this.#core, TRACE, repository, ['--no-optional-locks', '-c', 'core.fsmonitor=', ...args], undefined, 'the scratch cleanup');
    const status = await run(['status', '--porcelain=v1', '--untracked-files=normal']);
    if (status.code !== 0) return `git could not read the repository at ${where}: ${status.stderr.trim().split('\n')[0] || `exit ${status.code}`}`;
    if (status.stdout.trim().length > 0) return `uncommitted changes in ${where}`;
    // A linked worktree of a repository elsewhere: its branch stays there once the folder goes, so only a head no ref holds counts.
    if ((await lstat(join(repository, '.git'))).isFile()) {
      const lone = await run(['rev-list', '--max-count=1', 'HEAD', '--not', '--branches', '--tags', '--remotes']);
      if (lone.code !== 0) return `git could not read the head of the worktree at ${where}: ${lone.stderr.trim().split('\n')[0] || `exit ${lone.code}`}`;
      if (lone.stdout.trim().length > 0) return `a detached head in ${where} with commits no branch has`;
      const common = await run(['rev-parse', '--path-format=absolute', '--git-common-dir']);
      if (common.code !== 0) return `git could not find the repository the worktree at ${where} belongs to`;
      // Pruned there once the folder is gone, so its branch can be checked out again.
      if (!inside(realKey(root), realKey(common.stdout.trim()))) linked.add(common.stdout.trim());
      return null;
    }
    const unpushed = await run(['rev-list', '--max-count=1', '--all', '--not', '--remotes']);
    if (unpushed.code !== 0) return `git could not compare ${where} with its remotes: ${unpushed.stderr.trim().split('\n')[0] || `exit ${unpushed.code}`}`;
    if (unpushed.stdout.trim().length > 0) return `commits not pushed in ${where}`;
    const worktrees = await run(['worktree', 'list', '--porcelain']);
    if (worktrees.code !== 0) return `git could not list the worktrees of ${where}`;
    const rootKey = realKey(root);
    const elsewhere = worktrees.stdout.split('\n').filter(line => line.startsWith('worktree ')).map(line => line.slice('worktree '.length))
      .find(path => !inside(rootKey, realKey(path)));
    if (elsewhere !== undefined) return `the repository at ${where} has a worktree outside it (${elsewhere})`;
    return null;
  }

  /** Renames the folder out of the way after a last look for anything at work in it, then deletes it. */
  async #delete(real: string, path: string, reason: string, item: (action: StorageCleanupItem['action'], reason: string) => StorageCleanupItem, linked: ReadonlySet<string>): Promise<StorageCleanupItem> {
    const busy = await this.#busy(path).catch((error: unknown) => `it could not be checked: ${messageOf(error)}`);
    if (busy !== null) return item('keep', busy);
    const trash = join(real, `${TRASH_PREFIX}${randomUUID()}`);
    try {
      await rename(path, trash);
    } catch (error) {
      return { ...item('remove', reason), done: false, error: messageOf(error) };
    }
    try {
      await rm(trash, { recursive: true, force: true });
    } catch (error) {
      this.#core.log('warn', `scratch cleanup could not finish deleting ${path} (now ${trash}): ${messageOf(error)}`, { source: 'storage-cleanup', event: 'scratch.deleteFailed' });
      return { ...item('remove', reason), done: false, error: messageOf(error) };
    }
    for (const common of linked) await readGit(this.#core, TRACE, common, ['worktree', 'prune'], undefined, 'the scratch cleanup').catch(() => undefined);
    this.#core.log('info', `deleted the scratch folder ${path}: ${reason}`, { source: 'storage-cleanup', event: 'scratch.deleted' });
    return { ...item('remove', reason), done: true };
  }
}

export function registerStorageCleanupMethods(core: Core): void {
  // Owner only, absent from DEVICE_METHODS: it names host paths and deletes folders.
  core.router.register('storage.cleanup', async (params) => {
    const apply = params?.apply ?? false;
    if (typeof apply !== 'boolean') throw invalidParams('storage.cleanup apply must be a boolean', { field: 'apply', expected: 'true, false or absent' });
    const worktrees = await core.worktreeCleanup.sweepAll(apply);
    const scratch = await core.scratchCleanup.sweep(apply);
    return { applied: apply, items: [...worktrees, ...scratch] };
  });
}
