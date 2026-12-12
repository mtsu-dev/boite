import { existsSync } from 'node:fs';
import { lstat, mkdir, mkdtemp, readFile, readlink, realpath, rm, stat, symlink, writeFile } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import type { Project } from '@boite/contracts';
import type { Core } from '../core.ts';
import { checkNormalizedRemote, gitRemoteOf } from '../contacts/git-remote.ts';
import { messageOf, refused } from '../errors.ts';
import { integer, object, oneOf, text } from '../agents/validation.ts';
import type { PlacedWorktree } from '../worktree.ts';
import {
  absentIntents, applyArgs, changedNames, copyCreated, intentPatch, patchRows, rawMismatch, RAW_CREATE, readPatchState, writtenState,
  type ImportedPatch, type MoveFileState, type PatchApply,
} from './move-workspace-state.ts';

// Keep the total below the group receiver's per-minute request allowance
// even if the request crosses the relay. Each chunk is sealed separately.
export const MAX_WORKSPACE_BYTES = 8 * 1024 * 1024;
export const MOVE_CHUNK_BYTES = 128 * 1024;
const FILES = ['commits.bundle', 'staged.patch', 'unstaged.patch', 'untracked.patch'] as const;
const GIT_TIMEOUT = 30_000;
// The latest commits of the checkout, then every power of two back to this
// depth: one find request names a base the destination may already have.
const CANDIDATE_RECENT = 32;
const CANDIDATE_DEPTH = 4096;
const MAX_CANDIDATES = 64;

export type MoveProjectIdentity = { kind: 'folder'; name: string } | { kind: 'git'; remote: string | null; roots: string[] };
type GitProject = { identity: Extract<MoveProjectIdentity, { kind: 'git' }>; head: string };
export type MoveProject = GitProject | { identity: Extract<MoveProjectIdentity, { kind: 'folder' }>; head: null };
export interface MoveGit {
  head: string;
  branch: string | null;
  subdirectory: string;
  sizes: number[];
}

export function checkMoveCommit(value: unknown, field: string): string {
  if (typeof value !== 'string' || !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(value)) throw refused(`${field}: expected a Git commit hash`);
  return value;
}

export function checkMoveIdentity(raw: unknown): MoveProjectIdentity {
  object(raw, 'project');
  const kind = oneOf(raw.kind, 'project.kind', ['folder', 'git']);
  if (kind === 'folder') return { kind, name: text(raw.name, 'project.name', 4096) };
  if (!Array.isArray(raw.roots) || raw.roots.length > 200) throw refused('project.roots: expected up to 200 Git root commits');
  return {
    kind, remote: raw.remote === null ? null : checkNormalizedRemote(raw.remote, 'project.remote'),
    roots: raw.roots.map(root => checkMoveCommit(root, 'project.roots')),
  };
}

export function checkMoveGit(raw: unknown): MoveGit | null {
  if (raw === null) return null;
  object(raw, 'workspace');
  if (!Array.isArray(raw.sizes) || raw.sizes.length !== FILES.length) throw refused('workspace.sizes: expected the four Git file sizes');
  const sizes = raw.sizes.map((size, index) => integer(size, `workspace.sizes[${index}]`, 0, MAX_WORKSPACE_BYTES));
  if (sizes.reduce((total, size) => total + size, 0) > MAX_WORKSPACE_BYTES) throw tooLarge();
  const subdirectory = text(raw.subdirectory, 'workspace.subdirectory', 4096, true);
  if (subdirectory !== '' && subdirectory.split('/').some(part => !part || part === '.' || part === '..' || /[\\:\0]/.test(part))) {
    throw refused('workspace.subdirectory: expected a path within the worktree');
  }
  return {
    head: checkMoveCommit(raw.head, 'workspace.head'),
    branch: raw.branch === null ? null : text(raw.branch, 'workspace.branch', 1024),
    subdirectory, sizes,
  };
}

export function checkMoveCandidates(raw: unknown): string[] {
  if (raw === undefined) return [];
  if (!Array.isArray(raw) || raw.length > MAX_CANDIDATES) throw refused(`candidates: expected up to ${MAX_CANDIDATES} Git commits`);
  return raw.map(commit => checkMoveCommit(commit, 'candidates'));
}

/** Commits of the checkout's first-parent history, newest first, that a destination may share. */
export async function moveCandidates(core: Core, threadId: string, cwd: string): Promise<string[]> {
  const listed = (await gitFor(core, threadId, cwd)(['rev-list', '--first-parent', `--max-count=${CANDIDATE_DEPTH}`, 'HEAD'])).split(/\s+/).filter(Boolean);
  return listed.filter((_, index) => index < CANDIDATE_RECENT || (index & (index - 1)) === 0 || index === listed.length - 1);
}

/** The first candidate this repository holds as a commit: the base a bundle for it may exclude. */
export async function knownMoveCommit(core: Core, threadId: string, path: string, candidates: string[]): Promise<string | null> {
  if (!candidates.length) return null;
  const found = await core.worktrees.git(threadId, path, ['cat-file', '--batch-check=%(objecttype)'], GIT_TIMEOUT, `${candidates.join('\n')}\n`);
  if (found.code !== 0) return null;
  const types = found.stdout.split('\n');
  return candidates.find((_, index) => types[index] === 'commit') ?? null;
}

export function matchesMoveProject(source: MoveProjectIdentity, candidate: MoveProjectIdentity): boolean {
  if (source.kind === 'folder') return candidate.kind === 'folder' && source.name === candidate.name;
  if (candidate.kind !== 'git') return false;
  if (source.remote && candidate.remote) return source.remote === candidate.remote;
  return source.roots.some(root => candidate.roots.includes(root));
}

export async function inspectMoveProject(core: Core, project: Project, threadId: string): Promise<MoveProject> {
  if (project.kind === 'drafts' || !(await stat(project.path)).isDirectory()) throw refused(`No project folder at ${project.path}`);
  if (!existsSync(join(project.path, '.git'))) return { identity: { kind: 'folder', name: basename(project.path).toLowerCase() }, head: null };
  const git = gitFor(core, threadId, project.path);
  const head = await git(['rev-parse', '--verify', 'HEAD^{commit}']);
  const remote = gitRemoteOf(project.path);
  const roots = (await git(['rev-list', '--max-parents=0', head])).split(/\s+/).slice(0, 200);
  return { identity: { kind: 'git', remote, roots }, head };
}

function tooLarge(): Error {
  return refused(`The Git work exceeds ${MAX_WORKSPACE_BYTES / 1024 / 1024} MiB in a machine move. Push the local commits or reduce the uncommitted changes before trying again.`);
}

function gitFor(core: Core, threadId: string, cwd: string) {
  return async (args: string[], index?: string, input?: string): Promise<string> => {
    const result = await core.worktrees.git(threadId, cwd, args, GIT_TIMEOUT, input, index, process.env);
    if (result.code !== 0) throw refused(`git ${args[0]} failed: ${result.stderr.trim() || `exit ${result.code}`}`);
    return result.stdout.trim();
  };
}

async function scratch<T>(core: Core, run: (directory: string, retain: () => void) => Promise<T>): Promise<T> {
  const directory = await mkdtemp(join(core.dataDir, 'thread-move-'));
  let retained = false;
  try { return await run(directory, () => { retained = true; }); }
  finally {
    if (!retained) await rm(directory, { force: true, recursive: true }).catch(error => core.log('warn', `Thread move scratch: ${messageOf(error)}`));
  }
}

export async function packMoveWorkspace(core: Core, threadId: string, project: Project, cwd: string, base: string | null): Promise<{ workspace: MoveGit; data: Buffer }> {
  return scratch(core, async directory => {
    const git = gitFor(core, threadId, cwd);
    const top = await git(['rev-parse', '--show-toplevel']);
    const subdirectory = relative(await realpath(top), await realpath(cwd)).split(sep).join('/');
    const rootGit = gitFor(core, threadId, top);
    const [projectRepo, threadRepo] = await Promise.all([
      gitFor(core, threadId, project.path)(['rev-parse', '--path-format=absolute', '--git-common-dir']),
      rootGit(['rev-parse', '--path-format=absolute', '--git-common-dir']),
    ]);
    if (await realpath(projectRepo) !== await realpath(threadRepo)) throw refused('The thread is working in a different Git repository from its project');
    const head = await rootGit(['rev-parse', '--verify', 'HEAD^{commit}']);
    const ref = await core.worktrees.git(threadId, top, ['symbolic-ref', '-q', '--short', 'HEAD'], GIT_TIMEOUT);
    if (ref.code !== 0 && ref.code !== 1) throw refused('Could not read the branch of the checkout');
    const branch = ref.code === 0 ? ref.stdout.trim() : null;
    if (await rootGit(['ls-files', '--unmerged'])) throw refused('Resolve the unmerged Git index before moving this thread');
    const changed = await rootGit(['status', '--porcelain=v2', '--ignore-submodules=none', '--untracked-files=no', '-z']);
    if (changed.split('\0').some(entry => /^[12] \S{2} S... /.test(entry))) throw refused('Commit or set aside changes in Git submodules before moving this thread');
    const paths = FILES.map(name => join(directory, name));
    const known = base && (await core.worktrees.git(threadId, top, ['cat-file', '-e', `${base}^{commit}`], GIT_TIMEOUT)).code === 0;
    const present = head === base || (known && (await core.worktrees.git(threadId, top, ['merge-base', '--is-ancestor', head, base], GIT_TIMEOUT)).code === 0);
    if (!present) {
      await rootGit(['bundle', 'create', paths[0]!, 'HEAD', ...(known ? [`^${base}`] : [])]);
    } else await writeFile(paths[0]!, '');
    // Intent-to-add entries stay out of the staged patch and arrive as unstaged new files.
    const diff = ['diff', '--binary', '--full-index', '--no-renames', '--no-ext-diff', '--no-textconv', '--ita-invisible-in-index',
      '--ignore-submodules=none', '--src-prefix=a/', '--dst-prefix=b/'];
    await rootGit([...diff, '--cached', `--output=${paths[1]}`, 'HEAD', '--']);
    await rootGit([...diff, `--output=${paths[2]}`, '--']);
    const names = await core.worktrees.git(threadId, top, ['ls-files', '--others', '--exclude-standard', '-z'], GIT_TIMEOUT);
    if (names.code !== 0) throw refused('Could not list untracked Git files');
    if (names.stdout.length) {
      if (names.stdout.split('\0').some(path => path.endsWith('/') || path.includes('\ufffd'))) {
        throw refused('An untracked Git repository or filename cannot be transferred safely');
      }
      const index = join(directory, 'index');
      const empty = await core.worktrees.git(threadId, top, ['hash-object', '-t', 'tree', '-w', '--stdin'], GIT_TIMEOUT, '');
      if (empty.code !== 0) throw refused('Could not create an empty Git tree for the untracked files');
      await rootGit(['read-tree', '--empty'], index);
      await rootGit(['update-index', '-z', '--index-info'], index, await untrackedEntries(rootGit, top, names.stdout.split('\0').filter(Boolean)));
      await rootGit([...diff, '--cached', `--output=${paths[3]}`, checkMoveCommit(empty.stdout.trim(), 'empty tree'), '--'], index);
    } else await writeFile(paths[3]!, '');
    const sizes = await Promise.all(paths.map(async path => (await stat(path)).size));
    if (sizes.reduce((total, size) => total + size, 0) > MAX_WORKSPACE_BYTES) throw tooLarge();
    return { workspace: checkMoveGit({ head, branch, subdirectory, sizes })!, data: Buffer.concat(await Promise.all(paths.map(path => readFile(path)))) };
  });
}

/**
 * `update-index -z --index-info` records of untracked files with their exact bytes:
 * `git add` would run their filters and line-ending conversion.
 */
async function untrackedEntries(git: ReturnType<typeof gitFor>, top: string, names: string[]): Promise<string> {
  const executable = await git(['config', '--type=bool', '--default=true', 'core.fileMode']) === 'true';
  const files: string[] = [];
  const modes: string[] = [];
  const entries: string[] = [];
  for (const name of names) {
    const path = join(top, name);
    const info = await lstat(path);
    if (info.isFile()) {
      files.push(name);
      modes.push(executable && info.mode & 0o100 ? '100755' : '100644');
    }
    else if (info.isSymbolicLink()) {
      const target = await readlink(path, { encoding: 'buffer' });
      if (!Buffer.from(target.toString('utf8')).equals(target)) throw refused(`An untracked Git link target cannot be transferred safely: ${name}`);
      entries.push(`120000 ${checkMoveCommit(await git(['hash-object', '-w', '--stdin'], undefined, target.toString('utf8')), 'link')}\t${name}\0`);
    } else throw refused(`An untracked Git path is not a file: ${name}`);
  }
  // Batches keep each command line short on Windows.
  for (let start = 0; start < files.length;) {
    const batch: string[] = [];
    for (let length = 0; start < files.length && (!batch.length || length + files[start]!.length < 16_000); start++) {
      length += files[start]!.length + 1;
      batch.push(files[start]!);
    }
    const ids = (await git(['hash-object', '-w', '--no-filters', '--', ...batch])).split('\n');
    if (ids.length !== batch.length) throw refused('Could not read untracked Git files');
    for (const [index, name] of batch.entries()) {
      entries.push(`${modes[start - batch.length + index]} ${checkMoveCommit(ids[index], 'untracked file')}\t${name}\0`);
    }
  }
  return entries.join('');
}

/**
 * Whether `refs/heads/<branch>` can be created: no branch has that name, none
 * is a folder of it (`feat` for `feat/login`), and none lies under it.
 */
async function branchFree(git: (args: string[]) => Promise<string>, branch: string): Promise<boolean> {
  const wanted = `refs/heads/${branch}`;
  const refs = (await git(['for-each-ref', '--format=%(refname)', `refs/heads/${branch.split('/')[0]}`])).split('\n').filter(Boolean);
  return !refs.some(ref => ref === wanted || ref.startsWith(`${wanted}/`) || wanted.startsWith(`${ref}/`));
}

export async function placeMoveWorkspace(
  core: Core, threadId: string, project: Project, workspace: MoveGit, data: Buffer,
  preparation: {
    reserve: (placed: PlacedWorktree, directory: string) => () => void;
    recordPatch: (patch: ImportedPatch) => void;
    assertActive: () => void;
  },
): Promise<{ placed: PlacedWorktree; cwd: string; files: ReadonlyMap<string, MoveFileState> }> {
  const { reserve, recordPatch, assertActive } = preparation;
  return scratch(core, async (directory, retain) => {
    const git = gitFor(core, threadId, project.path);
    let offset = 0;
    const paths = FILES.map(name => join(directory, name));
    if (workspace.sizes.reduce((total, size) => total + size, 0) !== data.length) throw refused('Git work arrived incomplete');
    for (const [index, path] of paths.entries()) {
      const end = offset + workspace.sizes[index]!;
      await writeFile(path, data.subarray(offset, end));
      offset = end;
    }
    if (workspace.sizes[0]) {
      const heads = await git(['bundle', 'list-heads', paths[0]!]);
      if (heads !== `${workspace.head} HEAD`) throw refused('The Git bundle does not describe the source checkout');
      await git(['bundle', 'unbundle', paths[0]!]);
    }
    await git(['cat-file', '-e', `${workspace.head}^{commit}`]);
    // Keep the user's branch when possible. A return trip may find the old
    // checkout still using that branch, in which case it gets its own branch,
    // outside `boite/` if a `boite` branch blocks that folder.
    const id = threadId.slice(4);
    const names = [`boite/moved-${id}`, `boite-moved-${id}`, ...[2, 3, 4, 5].map(n => `boite-moved-${id}-${n}`)];
    if (workspace.branch && /^[a-zA-Z0-9][a-zA-Z0-9_./-]{0,62}$/.test(workspace.branch)) names.unshift(workspace.branch);
    let branch: string | undefined;
    for (const name of names) {
      if (!existsSync(core.worktrees.pathFor(project, name))
        && (await core.worktrees.git(threadId, project.path, ['check-ref-format', `refs/heads/${name}`], GIT_TIMEOUT)).code === 0
        && await branchFree(git, name)) { branch = name; break; }
    }
    if (!branch) throw refused('No free branch name for the moved checkout');
    const placed = await core.worktrees.add(threadId, project, branch, undefined, {
      assertActive, beforeMutation: placed => {
        const abandon = reserve(placed, directory);
        retain();
        return abandon;
      }, runCheckoutHook: false, timeoutMs: GIT_TIMEOUT,
    }, workspace.head);
    const checkout = gitFor(core, threadId, placed.path);
    const patchGit = (args: string[]) => core.worktrees.git(threadId, placed.path, args, GIT_TIMEOUT, undefined, undefined, process.env);
    const files = new Map<string, MoveFileState>();
    const importPatch = async (path: string, staged: PatchApply, absent: { name: string; mode: string }[] = []) => {
      assertActive();
      const args = applyArgs(staged);
      const names = await changedNames(path, patchGit);
      const before = await readPatchState(placed.path, names, patchGit);
      for (const [name, state] of before.files) {
        const previous = files.get(name);
        if (previous && JSON.stringify(state) !== JSON.stringify(previous)) throw refused(`An imported file changed before the next patch: ${name}`);
      }
      await checkout([...args, '--check', '--', path]);
      // Untracked files are written in a scratch repository, checked against the blobs of the
      // patch itself, then created here: an import never replaces or removes a local file.
      const tree = join(directory, 'untracked');
      if (staged === 'raw') {
        await mkdir(tree);
        const scratchGit = gitFor(core, threadId, tree);
        await scratchGit(['init', '-q']);
        await scratchGit(['hash-object', '-t', 'tree', '-w', '--stdin'], undefined, '');
        const result = await core.worktrees.git(threadId, tree, [...RAW_CREATE, ...args, '--', path], GIT_TIMEOUT, undefined, undefined, { ...process.env, GIT_ATTR_NOSYSTEM: '1' });
        if (result.code !== 0) throw refused(`git apply failed: ${result.stderr.trim() || `exit ${result.code}`}`);
        const blobs = join(directory, 'untracked.index');
        await checkout(['apply', '--cached', '--', path], blobs);
        const changed = await rawMismatch(tree, await checkout(['ls-files', '--stage', '-z'], blobs));
        if (changed) throw refused(`Git on this machine would change the bytes of the untracked file ${changed}. Update Git to 2.43 or later, or remove its line-ending attributes, before trying again.`);
      }
      assertActive();
      const patch = { path, staged, names, before: before.digest };
      recordPatch(patch);
      let written: Map<string, string> | undefined;
      if (staged === 'raw') written = await copyCreated(tree, placed.path, names);
      else if (staged === 'intent') {
        const list = join(directory, 'intent.paths');
        const absentNames = new Set(absent.map(entry => entry.name));
        const present = names.filter(name => !absentNames.has(name));
        const add = ['--literal-pathspecs', 'add', '--force', '--intent-to-add', `--pathspec-from-file=${list}`, '--pathspec-file-nul'];
        if (present.length) {
          await writeFile(list, present.join('\0'));
          await checkout(add);
        }
        if (absent.length) {
          // `git add -N` needs a file: an empty one in a scratch work tree gives the entry its mode.
          const intentTree = join(directory, 'intent');
          for (const { name, mode } of absent) {
            const file = join(intentTree, name);
            await mkdir(dirname(file), { recursive: true });
            if (mode === '120000') await symlink('intent', file);
            else await writeFile(file, '', { mode: mode === '100755' ? 0o755 : 0o644 });
          }
          await writeFile(list, absent.map(entry => entry.name).join('\0'));
          await checkout([add[0]!, `--work-tree=${intentTree}`, ...add.slice(1)]);
        }
      } else await checkout([...args, '--', path]);
      const after = await readPatchState(placed.path, names, patchGit);
      // Check the imported changes before trusting the snapshot. A concurrent edit leaves
      // an unknown final state, which the rollback will keep unless still identical to before.
      if (written) {
        if (after.digest !== writtenState(names, written)) throw refused('A file of the moved checkout changed while it was imported');
      } else if (staged === 'intent') {
        for (const [name, [worktree, , intent]] of after.files) {
          if (!intent || worktree !== before.files.get(name)?.[0]) throw refused(`An intent-to-add file changed while it was imported: ${name}`);
        }
      } else {
        await checkout([...args, '--reverse', '--check', '--', path]);
        if (!staged) {
          for (const [name, [, index, intent]] of after.files) {
            const previous = before.files.get(name)!;
            if (intent !== previous[2] || JSON.stringify(index) !== JSON.stringify(previous[1])) throw refused(`The index changed while importing ${name}`);
          }
        }
      }
      if (!after.stillCurrent()) throw refused('A file of the moved checkout changed while it was imported');
      recordPatch({ ...patch, after: after.digest });
      for (const [name, state] of after.files) files.set(name, state);
    };
    if (workspace.sizes[1]) {
      await checkout(['update-index', '--refresh']);
      await importPatch(paths[1]!, true);
    }
    if (workspace.sizes[2]) {
      const index = await patchGit(['ls-files', '-z']);
      if (index.code !== 0) throw refused(`Cannot read move checkout index: ${index.stderr.trim()}`);
      const indexed = new Set(index.stdout.split('\0'));
      const split = absentIntents(await readFile(paths[2]!), await patchRows(paths[2]!, patchGit), indexed);
      const files = join(directory, 'unstaged.files.patch');
      await writeFile(files, split.files);
      if (split.files.length) await importPatch(files, false);
      // Its new files were intent-to-add entries: they get that entry back.
      const intent = Buffer.concat([intentPatch(split.files), split.intent]);
      if (intent.length) {
        await writeFile(join(directory, 'intent.patch'), intent);
        await importPatch(join(directory, 'intent.patch'), 'intent', split.absent);
      }
    }
    if (workspace.sizes[3]) await importPatch(paths[3]!, 'raw');
    const cwd = await realpath(resolve(placed.path, workspace.subdirectory));
    const within = relative(await realpath(placed.path), cwd);
    if (isAbsolute(within) || within === '..' || within.startsWith(`..${sep}`) || !(await stat(cwd)).isDirectory()) throw refused('The original working directory is outside the moved checkout');
    assertActive();
    return { placed, cwd, files };
  });
}
