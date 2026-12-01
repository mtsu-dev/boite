import { open } from 'node:fs/promises';
import { resolve } from 'node:path';
import type { Core } from '../core.ts';
import { git } from '../git/read.ts';
import type { FileSnapshot } from './checkpoint-files.ts';
import { same } from './checkpoint-files.ts';

/**
 * Where HEAD stood beside a snapshot: its commit, its branch (null when
 * detached) and the size of HEAD's reflog then, where the moves made after it
 * begin.
 */
export interface GitHead { head: string; branch: string | null; log: number }

/** A head as read, with the reflog's path, which a manifest does not keep. */
export interface ReadHead extends GitHead { logPath: string }

/**
 * Files a Git operation (pull, merge, rebase, checkout, reset, cherry-pick)
 * changed during a turn, by path under the snapshot's root. `incoming`: the
 * file ends exactly as that operation left it, so its change is Git's alone.
 * `mixed`: a commit made in the turn or an edit after the operation changed it
 * too, so neither side can be restored without losing the other.
 */
export interface GitProvenance { incoming: string[]; mixed: string[] }

const OID = /^[0-9a-f]{40}(?:[0-9a-f]{24})?$/;
const ZERO = /^0+$/;
const EMPTY_TREE: Record<number, string> = {
  40: '4b825dc642cb6eb9a060e54bf8d69288fbee4904',
  64: '6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321',
};
/** Reflog messages of a commit authored here: its changes are the turn's own edits, which a rewind undoes. */
const OWN_COMMIT = /^(?:commit|commit \(amend\)|commit \(initial\)|revert): /;
/** Past this many alternations between own commits and other moves, the whole move counts as Git's. */
const MAX_SPANS = 16;
/** A reflog written in one turn larger than this is not read; the whole move counts as Git's. */
const MAX_LOG_BYTES = 4 * 1024 * 1024;

/** HEAD in `root`, or undefined outside a repository and before its first commit. */
export async function readHead(core: Core, scope: string, root: string): Promise<ReadHead | undefined> {
  const run = await git(core, scope, root, ['rev-parse', '--git-path', 'logs/HEAD', 'HEAD', '--symbolic-full-name', 'HEAD'], 5000);
  if (run.code !== 0) return undefined;
  const [path, head, ref] = run.stdout.split(/\r?\n/);
  if (!path || !head || !OID.test(head)) return undefined;
  const logPath = resolve(root, path);
  const handle = await open(logPath, 'r').catch(() => null);
  let log = 0;
  if (handle) try { log = (await handle.stat()).size; } finally { await handle.close(); }
  return { head, branch: ref?.startsWith('refs/heads/') ? ref.slice('refs/heads/'.length) : null, log, logPath };
}

/** One stretch of HEAD's moves of a single kind. */
interface Span { from: string; to: string; own: boolean }

/**
 * The moves HEAD made from `before` to `after`, read from the reflog lines
 * appended in between and merged into spans of one kind. A reflog that does
 * not chain from one head to the other (disabled, rewritten, or a branch moved
 * by `update-ref`) gives one span counted as Git's: nothing it touched is then
 * taken for the turn's own edit.
 */
async function spans(before: GitHead, after: ReadHead): Promise<Span[]> {
  const whole = [{ from: before.head, to: after.head, own: false }];
  const length = after.log - before.log;
  if (length <= 0 || length > MAX_LOG_BYTES) return whole;
  const handle = await open(after.logPath, 'r').catch(() => null);
  if (!handle) return whole;
  let text: string;
  try {
    const bytes = Buffer.alloc(length);
    const { bytesRead } = await handle.read(bytes, 0, length, before.log);
    text = bytes.subarray(0, bytesRead).toString('utf8');
  } finally { await handle.close(); }
  const moves: Span[] = [];
  let at = before.head;
  let end = 0;
  for (const line of text.split('\n')) {
    if (!line) continue;
    const tab = line.indexOf('\t');
    const [from, to] = (tab < 0 ? line : line.slice(0, tab)).split(' ');
    if (from !== at || !to || !OID.test(to)) break;
    moves.push({ from, to, own: tab >= 0 && OWN_COMMIT.test(line.slice(tab + 1)) });
    at = to;
    if (at === after.head) end = moves.length;
  }
  if (!end) return whole;
  const merged: Span[] = [];
  for (const move of moves.slice(0, end)) {
    const last = merged.at(-1);
    if (last && last.own === move.own) last.to = move.to;
    else merged.push({ ...move });
  }
  return merged.length > MAX_SPANS ? whole : merged;
}

/** A reflog's all-zero side (before a first commit, after an orphan checkout) stands for the empty tree. */
function treeOf(oid: string): string {
  if (!ZERO.test(oid)) return oid;
  const empty = EMPTY_TREE[oid.length];
  if (!empty) throw new Error(`unknown object format for ${oid}`);
  return empty;
}

function names(output: string): string[] {
  return output.split('\0').filter(Boolean);
}

async function listed(core: Core, scope: string, root: string, args: string[]): Promise<string[]> {
  const run = await git(core, scope, root, args);
  if (run.code !== 0) throw new Error(`git ${args[0]} failed: ${run.stderr.trim() || `exit ${run.code}`}`);
  return names(run.stdout);
}

/**
 * Which files the snapshots show changed by a Git operation between `before`
 * and `after`, the heads read beside them. Throws when Git cannot answer: the
 * caller then keeps no rewind for the turn rather than guess.
 */
export async function provenance(core: Core, scope: string, root: string, before: GitHead, after: ReadHead, start: FileSnapshot, end: FileSnapshot): Promise<GitProvenance> {
  const fromGit = new Set<string>();
  const fromOwn = new Set<string>();
  for (const span of await spans(before, after)) {
    if (span.from === span.to) continue;
    const touched = await listed(core, scope, root, ['diff-tree', '-r', '-z', '--name-only', '--no-renames', '--relative', treeOf(span.from), treeOf(span.to)]);
    for (const name of touched) (span.own ? fromOwn : fromGit).add(name);
  }
  const candidates = [...fromGit].filter(name => !same(start[name], end[name]));
  if (!candidates.length) return { incoming: [], mixed: [] };
  // What HEAD holds now, and which of its files the working tree no longer matches.
  const [tracked, differs] = await Promise.all([
    listed(core, scope, root, ['ls-tree', '-r', '-z', '--name-only', after.head]).then(list => new Set(list)),
    listed(core, scope, root, ['diff', '--name-only', '-z', '--no-renames', '--no-ext-diff', '--ignore-submodules=all', '--relative', after.head]).then(list => new Set(list)),
  ]);
  const incoming: string[] = [];
  const mixed: string[] = [];
  for (const name of candidates) {
    const asGitLeftIt = !fromOwn.has(name) && !differs.has(name) && tracked.has(name) === Object.hasOwn(end, name);
    (asGitLeftIt ? incoming : mixed).push(name);
  }
  return { incoming, mixed };
}
