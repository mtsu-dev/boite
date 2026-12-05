import { createHash } from 'node:crypto';
import { lstat, open } from 'node:fs/promises';
import { join, resolve } from 'node:path';
import type { Core } from '../core.ts';
import { noFilterConfig } from '../git/filters.ts';
import { git } from '../git/read.ts';
import type { FileSnapshot } from './checkpoint-files.ts';
import { same } from './checkpoint-files.ts';

/**
 * Where HEAD stood beside a snapshot: its commit (empty on a branch with no
 * commit yet), its branch (null when detached) and the length of HEAD's reflog then, where the moves made after
 * it begin: bytes of `logs/HEAD`, or entries when the refs are a reftable
 * (`reftable`), which keeps no such file. `stash`: the newest stash entries then, each its commit and a digest of
 * its reflog entry's time and message (`stashKey`),
 * newest first, absent when there are none; `stashTotal`: how many there were, when more than those kept, and
 * `stashTail`: a digest of the entries past those kept.
 */
export interface GitHead { head: string; branch: string | null; log: number; reftable?: true; stash?: string[]; stashTotal?: number; stashTail?: string }

/** A head as read, with the reflog's path and every stash entry, which a manifest does not keep. */
export interface ReadHead extends GitHead { logPath: string; stashAll: string[] }

/**
 * Files a Git operation (pull, merge, rebase, checkout, reset, cherry-pick)
 * changed during a turn, by path under the snapshot's root. `incoming`: the
 * file ends exactly as that operation left it, so its change is Git's alone.
 * `mixed`: a commit made in the turn or an edit after the operation changed it
 * too, so neither side can be restored without losing the other.
 */
export interface GitProvenance { incoming: string[]; mixed: string[] }

const OID = /^[0-9a-f]{40}(?:[0-9a-f]{24})?$/;
/**
 * Git's answer in a folder outside any repository (reads run with `LANGUAGE=en`). A `.git` that points nowhere
 * says `not a git repository: <path>` instead: a repository is there, which Git cannot read.
 */
const OUTSIDE = /not a git repository \(or any/i;
const ZERO = /^0+$/;
/** Reflog messages of a commit authored here: its changes are the turn's own edits, which a rewind undoes. */
const OWN_COMMIT = /^(?:commit|commit \(amend\)|commit \(initial\)|revert): /;
/** The first commit of an orphan branch: its reflog side is all zeros, yet it follows the head before it. */
const ORPHAN_COMMIT = /^commit \(initial\): /;
/**
 * The first entry of a rebase (`rebase`, `rebase -i`, `pull --rebase`): its prefix marks the entries of the same run.
 * Markers sit in Git's action, before the first `: `; after it comes a commit's subject, which may read like one.
 */
const SEQUENCE_START = /^((?:(?!: ).)+?) \(start\): /;
/** An entry of a rebase resumed after a stop (`--continue`, `--skip`), which may have begun in an earlier turn. */
const REBASE_STEP = /^rebase(?: -i)? \(/;
/** The last entry of a rebase run: the next entry, a new rebase included, is another operation. */
const SEQUENCE_END = /^(?:(?!: ).)+? \((?:finish|abort)\): /;
/** Past this many moves of HEAD in one turn, or past the reflog sizes below, the turn has no file rewind. */
const MAX_MOVES = 64;
/** A reflog written in one turn larger than this is not read. */
const MAX_LOG_BYTES = 4 * 1024 * 1024;
const MAX_LOG_ENTRIES = 4096;
/** Stash entries a head keeps; a turn that drops an older one has no file rewind (`stashDropped`). */
export const MAX_STASH = 64;

/**
 * HEAD in `root`, or undefined when Git confirms `root` is in no repository.
 * Throws when Git cannot say (a timeout, a refused ownership, a broken HEAD).
 */
export async function readHead(core: Core, scope: string, root: string, signal?: AbortSignal): Promise<ReadHead | undefined> {
  signal?.throwIfAborted();
  // `--show-ref-format` is Git 2.45's; an older Git echoes it back, which reads as the files format it only has.
  // The stash read settles on its own: a list that fails or times out in a repository HEAD confirms is `StashUnreadable`.
  const [run, stash] = await Promise.all([
    git(core, scope, root, ['rev-parse', '--git-path', 'logs/HEAD', '--show-ref-format', 'HEAD', '--symbolic-full-name', 'HEAD'], 5000, 'reading the changes', signal),
    // No signature check: `log.showSignature` would run the repository's `gpg.program` in the core's scope.
    git(core, scope, root, ['stash', 'list', '--no-show-signature', '--date=raw', '--format=%H%x09%gd%x09%gs'], 5000, 'reading the changes', signal)
      .catch((error: unknown) => {
        if (signal?.aborted) throw error;
        return { code: -1, stdout: '', stderr: error instanceof Error ? error.message : String(error) };
      }),
  ]);
  signal?.throwIfAborted();
  const [path, format, head, ref] = run.stdout.split(/\r?\n/);
  // Outside a repository nothing is printed; on a branch with no commit yet, the path and format are, then HEAD fails.
  if (!path || !format) {
    if (OUTSIDE.test(run.stderr)) return undefined;
    throw new Error(`git rev-parse failed: ${run.stderr.trim() || `exit ${run.code}`}`);
  }
  const logPath = resolve(root, path);
  let current: { head: string; branch: string | null; stashAll?: string[] };
  if (run.code === 0) {
    if (!head || !OID.test(head)) throw new Error(`HEAD reads as ${JSON.stringify(head ?? '')}, not a commit`);
    current = { head, branch: ref?.startsWith('refs/heads/') ? ref.slice('refs/heads/'.length) : null };
  } else {
    const unborn = await git(core, scope, root, ['symbolic-ref', '-q', 'HEAD'], 5000, 'reading the changes', signal);
    const name = unborn.stdout.trim();
    if (unborn.code !== 0 || !name.startsWith('refs/heads/')) throw new Error(`HEAD names no commit and no branch: ${run.stderr.trim() || `exit ${run.code}`}`);
    current = { head: '', branch: name.slice('refs/heads/'.length) };
  }
  // A branch with no commit yet lists no stash and succeeds; a list Git cannot give would hide a pop of the turn.
  if (stash.code !== 0) throw new StashUnreadable(`Git could not list the stash, so what a pop brings back is unknown: ${stash.stderr.trim() || `exit ${stash.code}`}`);
  const all = stash.stdout.split(/\r?\n/).filter(Boolean).map(stashKey).filter(key => key !== undefined);
  if (all.length) Object.assign(current, { stash: all.slice(0, MAX_STASH) }, all.length > MAX_STASH ? { stashTotal: all.length, stashTail: digest(all.slice(MAX_STASH)) } : {});
  Object.assign(current, { stashAll: all });
  if (format === 'reftable') {
    const counted = current.head ? await git(core, scope, root, ['rev-list', '--walk-reflogs', '--count', 'HEAD', '--'], 5000, 'reading the changes', signal) : undefined;
    const log = counted?.code === 0 ? Number(counted.stdout.trim()) : 0;
    return { ...current, stashAll: current.stashAll ?? [], log: Number.isSafeInteger(log) ? log : 0, reftable: true, logPath };
  }
  const handle = await open(logPath, 'r').catch(() => null);
  let log = 0;
  if (handle) try { log = (await handle.stat()).size; } finally { await handle.close(); }
  return { ...current, stashAll: current.stashAll ?? [], log, logPath };
}

/** A stash list Git could not give in a repository it read: unlike a Git that cannot answer at all, never a guess. */
export class StashUnreadable extends Error {}

function digest(lines: string[]): string {
  return createHash('sha256').update(lines.join('\n')).digest('hex');
}

/**
 * One stash entry: its commit, then a digest of when and how its reflog entry was written. The same commit stored
 * again after a pop (`stash store`) is then another entry, which the pop does not hide.
 */
function stashKey(line: string): string | undefined {
  const [oid = '', ...entry] = line.split('\t');
  return OID.test(oid) ? `${oid}:${digest(entry).slice(0, 16)}` : undefined;
}

/**
 * The commits of the stash entries `before` kept that `after` dropped (`stash pop`, `drop`, `branch`). New entries go
 * on top, so the entries that stay keep their order at the bottom of the list: matched from the bottom up, a kept
 * entry that misses its place was dropped. While none of the entries past the kept ones is dropped they stay, in
 * order, at the very bottom; one dropped among them throws, since what it held is unknown.
 */
export function stashDropped(before: GitHead, after: ReadHead): string[] {
  const kept = before.stash ?? [];
  const unkept = (before.stashTotal ?? kept.length) - kept.length;
  const tail = unkept ? after.stashAll.slice(-unkept) : [];
  if (unkept && (tail.length < unkept || digest(tail) !== before.stashTail)) {
    throw new Error(`a stash entry older than the newest ${MAX_STASH} was dropped, and what it held is unknown`);
  }
  const rest = after.stashAll.slice(0, after.stashAll.length - unkept);
  const dropped = new Set<string>();
  let at = rest.length - 1;
  for (const key of kept.toReversed()) {
    if (at >= 0 && rest[at] === key) at -= 1;
    else dropped.add(key.slice(0, key.indexOf(':')));
  }
  return [...dropped];
}

/** One move of HEAD, and whether it was a commit authored here. */
interface Span { from: string; to: string; own: boolean }

/**
 * The moves HEAD made from `before` to `after`, read from the reflog lines
 * appended in between. Each Git operation is kept apart, so operations that
 * cancel out (a pull, then a soft reset back) still name the files they
 * touched; the entries of one rebase make one operation, whose intermediate
 * checkout and picks would otherwise take the agent's rebased commits for
 * Git's. Undefined when the reflog does not chain from one head to the other
 * (disabled, rewritten); throws when it holds more than can be read: taking the
 * whole move for one would miss what a move in between brought and the next took back.
 */
async function spans(core: Core, scope: string, root: string, before: GitHead, after: ReadHead, signal?: AbortSignal): Promise<Span[] | undefined> {
  const moves = Boolean(before.reftable) !== Boolean(after.reftable) ? undefined
    : after.reftable ? await reftableMoves(core, scope, root, before, after, signal)
    : await fileMoves(before, after);
  if (!moves) return undefined;
  const chained: Span[] = [];
  let at = before.head;
  let end = 0;
  let sequence: string | undefined;
  // An entry of the rebase run itself, after its start: a rebase on a detached HEAD writes no finish entry.
  const step = (message: string, run: string) => !OWN_COMMIT.test(message) && !SEQUENCE_START.test(message) && (message.startsWith(`${run} (`) || REBASE_STEP.test(message));
  // Whether the run goes on after the entry at `index` (a commit that resolves a stop), rather than ended before it.
  const resumes = (index: number, run: string) => {
    for (const { message } of moves.slice(index + 1)) {
      if (step(message, run)) return true;
      if (!OWN_COMMIT.test(message) && SEQUENCE_START.test(message)) return false;
    }
    return false;
  };
  for (const [index, { from, to, message }] of moves.entries()) {
    // A branch's first commit or pull, and an orphan branch's first commit, have no side before them in the
    // reflog: they follow the head the turn was on.
    const start = ZERO.test(from) && (!at || ORPHAN_COMMIT.test(message)) ? at : from;
    if (start !== at || !OID.test(to)) break;
    const last = chained.at(-1);
    // A commit's own subject may read like a marker (`Service (start): ...`): only Git's actions open or close a run.
    const own = OWN_COMMIT.test(message);
    const started = own ? undefined : SEQUENCE_START.exec(message)?.[1] ?? (!sequence && REBASE_STEP.test(message) ? 'rebase' : undefined);
    // An open rebase run takes its own entries and a commit that resolves a stop, which a step of the run follows.
    if (last && sequence && !started && (step(message, sequence) || resumes(index, sequence))) last.to = to;
    else {
      sequence = started;
      chained.push({ from: start, to, own });
    }
    if (!own && SEQUENCE_END.test(message)) sequence = undefined;
    at = to;
    if (at === after.head) end = chained.length;
  }
  if (end > MAX_MOVES) throw new Error(`HEAD moved ${end} times, more than the ${MAX_MOVES} read`);
  return end ? chained.slice(0, end) : undefined;
}

/** One reflog entry of HEAD, oldest first. */
interface Move { from: string; to: string; message: string }

/** The lines `logs/HEAD` gained between the two heads, or undefined when there are none or they cannot be read. */
async function fileMoves(before: GitHead, after: ReadHead): Promise<Move[] | undefined> {
  const length = after.log - before.log;
  if (length <= 0) return undefined;
  if (length > MAX_LOG_BYTES) throw new Error(`HEAD's reflog grew by ${length} bytes, more than the ${MAX_LOG_BYTES} read`);
  const handle = await open(after.logPath, 'r').catch(() => null);
  if (!handle) return undefined;
  let text: string;
  try {
    const bytes = Buffer.alloc(length);
    const { bytesRead } = await handle.read(bytes, 0, length, before.log);
    text = bytes.subarray(0, bytesRead).toString('utf8');
  } finally { await handle.close(); }
  return text.split('\n').filter(Boolean).map(line => {
    const tab = line.indexOf('\t');
    const [from = '', to = ''] = (tab < 0 ? line : line.slice(0, tab)).split(' ');
    return { from, to, message: tab < 0 ? '' : line.slice(tab + 1) };
  });
}

/**
 * The entries a reftable's HEAD reflog gained between the two heads, read
 * newest first through Git with one entry from before the turn. A reftable
 * entry gives no side before it here: each starts where the older one ended,
 * and the oldest must be the head the turn began on, or the first entry of
 * all when the turn began on a branch with no commit.
 */
async function reftableMoves(core: Core, scope: string, root: string, before: GitHead, after: GitHead, signal?: AbortSignal): Promise<Move[] | undefined> {
  const count = after.log - before.log;
  if (count <= 0) return undefined;
  if (count > MAX_LOG_ENTRIES) throw new Error(`HEAD's reflog grew by ${count} entries, more than the ${MAX_LOG_ENTRIES} read`);
  const run = await git(core, scope, root, ['log', '--walk-reflogs', '--no-color', '--no-show-signature', `--max-count=${count + 1}`, '--format=%H%x09%gs', 'HEAD', '--'], undefined, undefined, signal);
  if (run.code !== 0) return undefined;
  const entries = run.stdout.split(/\r?\n/).filter(Boolean).map(line => {
    const tab = line.indexOf('\t');
    return { oid: tab < 0 ? line : line.slice(0, tab), message: tab < 0 ? '' : line.slice(tab + 1) };
  });
  if (before.head ? entries.length !== count + 1 || entries[count]!.oid !== before.head : entries.length !== count) return undefined;
  const moves: Move[] = [];
  for (let index = count - 1; index >= 0; index -= 1) moves.push({ from: entries[index + 1]?.oid ?? '', to: entries[index]!.oid, message: entries[index]!.message });
  return moves;
}

function names(output: string): string[] {
  return output.split('\0').filter(Boolean);
}

async function listed(core: Core, scope: string, root: string, args: string[], signal?: AbortSignal): Promise<string[]> {
  const run = await git(core, scope, root, args, undefined, undefined, signal);
  if (run.code !== 0) throw new Error(`git ${args[0]} failed: ${run.stderr.trim() || `exit ${run.code}`}`);
  return names(run.stdout);
}

/**
 * Which files the snapshots show changed by a Git operation between `before`
 * and `after`, the heads read beside them. Throws when Git cannot answer: the
 * caller then keeps no rewind for the turn rather than guess.
 */
export async function provenance(core: Core, scope: string, root: string, before: GitHead, after: ReadHead, start: FileSnapshot, end: FileSnapshot, signal?: AbortSignal): Promise<GitProvenance> {
  signal?.throwIfAborted();
  const fromGit = new Set<string>();
  const fromOwn = new Set<string>();
  // An unreadable reflog makes the whole move one Git operation; one that comes back where it started hides it all.
  const read = await spans(core, scope, root, before, after, signal);
  if (!read && before.head === after.head) throw new Error('HEAD moved and came back, and its reflog cannot say through which commits');
  if (!after.head) throw new Error('HEAD no longer points to a commit');
  const moves = read ?? [{ from: before.head, to: after.head, own: false }];
  // Paths from the repository's top, so that an ignore file above the snapshot's root is seen too.
  const prefixed = await git(core, scope, root, ['rev-parse', '--show-prefix'], undefined, undefined, signal);
  if (prefixed.code !== 0) throw new Error(`git rev-parse failed: ${prefixed.stderr.trim() || `exit ${prefixed.code}`}`);
  // Only the line's end goes: a folder's name may begin or end with a space.
  const prefix = prefixed.stdout.replace(/\r?\n$/, '');
  // From a branch with no commit yet, every file of the commit reached is new.
  const touched = await Promise.all(moves.filter(span => span.from !== span.to).map(async span =>
    ({ span, names: await listed(core, scope, root, span.from
      ? ['diff-tree', '-r', '-z', '--name-only', '--no-renames', span.from, span.to]
      : ['ls-tree', '-r', '-z', '--name-only', '--full-tree', span.to], signal) })));
  let ignores = false;
  for (const { span, names } of touched) for (const name of names) {
    if (name === '.gitignore' || name.endsWith('/.gitignore')) {
      const folder = name.slice(0, -'.gitignore'.length);
      if (!span.own && (prefix.startsWith(folder) || folder.startsWith(prefix))) ignores = true;
    }
    if (name.startsWith(prefix)) (span.own ? fromOwn : fromGit).add(name.slice(prefix.length));
  }
  const candidates = [...fromGit].filter(name => !same(start[name], end[name]));
  // A move that changes an ignore file can show a file that sat ignored before the turn, or hide one that is still
  // there: the first reads as made in the turn and a rewind would delete it, the second as deleted and a rewind
  // would stop on it. A file that appeared and that the new HEAD does not hold, or that vanished from the listing
  // only, is refused instead.
  const surfaced = ignores ? Object.keys(end).filter(name => !Object.hasOwn(start, name) && !fromGit.has(name)) : [];
  const hidden = ignores ? (await Promise.all(Object.keys(start).filter(name => !Object.hasOwn(end, name) && !fromGit.has(name))
    .map(async name => await lstat(join(root, name)).then(() => name, () => '')))).filter(Boolean) : [];
  if (!candidates.length && !surfaced.length && !hidden.length) return { incoming: [], mixed: [] };
  // What HEAD holds now, which of its files the working tree no longer matches, and which ones Git is told not to
  // compare (assume-unchanged, skip-worktree), whose match therefore proves nothing. The comparison runs no filter
  // command of the repository's (`filter.<driver>.clean`, `.process`): Git runs them in the core's scope, not the
  // agent's. A file such a filter converts (Git LFS) then differs from HEAD, and is refused rather than kept.
  const neutral = noFilterConfig(await listed(core, scope, root, ['config', '--null', '--name-only', '--list'], signal));
  const [tracked, differs, unchecked] = await Promise.all([
    listed(core, scope, root, ['ls-tree', '-r', '-z', '--name-only', after.head], signal).then(list => new Set(list)),
    listed(core, scope, root, [...neutral, 'diff', '--name-only', '-z', '--no-renames', '--no-ext-diff', '--no-textconv', '--ignore-submodules=all', '--relative', after.head], signal).then(list => new Set(list)),
    listed(core, scope, root, ['ls-files', '-v', '-z'], signal).then(list => new Set(list.filter(entry => /^[a-zS]/.test(entry)).map(entry => entry.slice(2)))),
  ]);
  const incoming: string[] = [];
  const mixed: string[] = [];
  for (const name of candidates) {
    const asGitLeftIt = !fromOwn.has(name) && !differs.has(name) && !unchecked.has(name) && tracked.has(name) === Object.hasOwn(end, name);
    (asGitLeftIt ? incoming : mixed).push(name);
  }
  for (const name of surfaced) if (!tracked.has(name)) mixed.push(name);
  mixed.push(...hidden);
  return { incoming, mixed };
}

/**
 * The files of the turn that stash entries dropped during it (`stash pop`, `stash branch`) had put aside: what they
 * bring back is work from before the turn, which a rewind must not take away again. Tracked changes and, when the
 * entry kept them, untracked files.
 */
export async function unstashed(core: Core, scope: string, root: string, dropped: string[], start: FileSnapshot, end: FileSnapshot, signal?: AbortSignal): Promise<string[]> {
  signal?.throwIfAborted();
  const paths = new Set<string>();
  for (const oid of dropped) {
    for (const name of await listed(core, scope, root, ['diff-tree', '-r', '-z', '--name-only', '--no-renames', '--relative', `${oid}^1`, oid], signal)) paths.add(name);
    const untracked = await git(core, scope, root, ['ls-tree', '-r', '-z', '--name-only', `${oid}^3`], undefined, undefined, signal);
    if (untracked.code === 0) for (const name of names(untracked.stdout)) paths.add(name);
  }
  return [...paths].filter(name => !same(start[name], end[name]));
}
