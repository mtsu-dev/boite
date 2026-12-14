import { DIFF_MAX_BYTES, deviceBound, toolFamily, toolInputDiff } from '@boite/contracts';
import type { AgentDiff, GitChange, MessagePart, ThreadId } from '@boite/contracts';
import type { Core } from './core.ts';
import { refused } from './errors.ts';
import { readTreeSide } from './git/read.ts';
import { toMessage, type MessageRow } from './journal/rows.ts';
import type { RpcContext } from './router.ts';
import { assertDeviceFile, assertDeviceReadable, hasNul, resolveInside, threadCwd, writeLandsInside } from './workdir.ts';

/*
 * The Changes panel of a folder outside Git. Without a repository there is no
 * HEAD to compare to, so the base is what the thread's agent itself reported:
 * every finished call that wrote a file (a diff document, a patch list, a
 * write or edit input). Undoing those edits on the file as it is now gives
 * back what it held before the thread touched it, which is then one diff of
 * the whole file, as Git would draw it.
 */

type ToolPart = Extract<MessagePart, { type: 'tool' }>;

/** One change a call made to one file, in the order the calls ran. */
export type FileOp =
  /** `oldText` became `newText` somewhere in the file; `all` for every occurrence. */
  | { kind: 'edit'; oldText: string; newText: string; all: boolean }
  /** The file was written whole: made by the call. */
  | { kind: 'write'; text: string }
  /** The file was removed; `text` is what it held, when the call said. */
  | { kind: 'delete'; text: string | null }
  /** The call changed the file without saying how. */
  | { kind: 'unknown' };

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
}

/** A unified diff's hunks as edits: context and removed lines before, context and added lines after. */
export function hunkEdits(diff: string): FileOp[] {
  const ops: FileOp[] = [];
  let old: string[] | null = null;
  let next: string[] = [];
  const close = () => {
    if (old !== null) ops.push({ kind: 'edit', oldText: old.join('\n'), newText: next.join('\n'), all: false });
    old = null;
    next = [];
  };
  const lines = diff.split(/\r?\n/);
  if (lines.at(-1) === '') lines.pop();
  // Lines a counted header (`@@ -1,3 +1,2 @@`) still owes: a removed `-- note` then reads `--- note`, no header.
  let owed = 0;
  let owedNew = 0;
  for (const line of lines) {
    if (line.startsWith('@@')) {
      close();
      old = [];
      const counts = /^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@/.exec(line);
      owed = counts ? Number(counts[1] ?? 1) : 0;
      owedNew = counts ? Number(counts[2] ?? 1) : 0;
      continue;
    }
    if (old === null) continue;
    if (owed <= 0 && owedNew <= 0 && (line.startsWith('diff --git') || line.startsWith('--- ') || line.startsWith('+++ '))) { close(); continue; }
    if (line.startsWith('\\')) continue;
    const mark = line[0];
    const body = line.slice(1);
    if (mark === '-') old.push(body);
    else if (mark === '+') next.push(body);
    else if (mark === ' ' || line === '') { old.push(body); next.push(body); }
    if (mark !== '+') owed -= 1;
    if (mark !== '-') owedNew -= 1;
  }
  close();
  return ops;
}

/** Every `(path, change)` one finished call made, as the path was named. */
export function fileOps(part: ToolPart): { path: string; op: FileOp }[] {
  if (part.status !== 'done') return [];
  const fields = record(part.input);
  const diffs = (part.documents ?? []).flatMap(document => document.kind === 'diff' ? [document] : []);
  if (diffs.length > 0) {
    const all = fields?.['replace_all'] === true;
    return diffs.map(({ path, oldText, newText }) => ({
      path,
      op: oldText === '' ? { kind: 'write', text: newText } : { kind: 'edit', oldText, newText, all },
    }));
  }
  const changes = fields?.['changes'];
  if (Array.isArray(changes)) {
    return changes.flatMap((entry): { path: string; op: FileOp }[] => {
      const change = record(entry);
      const path = change?.['path'];
      if (typeof path !== 'string' || path.length === 0) return [];
      const kind = record(change?.['kind']) ?? {};
      const type = kind['type'] ?? change?.['kind'];
      const diff = typeof change?.['diff'] === 'string' ? change['diff'] : null;
      if (type === 'add') return [{ path, op: diff === null ? { kind: 'unknown' } : { kind: 'write', text: diff } }];
      if (type === 'delete') return [{ path, op: { kind: 'delete', text: diff } }];
      const moved = typeof kind['move_path'] === 'string' && kind['move_path'] ? kind['move_path'] : null;
      // A move leaves its origin gone and the new path holding a text no call spelled out whole.
      if (moved !== null) return [{ path, op: { kind: 'delete', text: null } }, { path: moved, op: { kind: 'unknown' } }];
      const edits = diff === null ? [] : hunkEdits(diff);
      return edits.length > 0 ? edits.map(op => ({ path, op })) : [{ path, op: { kind: 'unknown' } }];
    });
  }
  if (typeof part.inputText === 'string') return [];
  const inferred = toolInputDiff(part.name, part.input);
  if (inferred) {
    return [{
      path: inferred.path,
      op: inferred.oldText === '' ? { kind: 'write', text: inferred.newText } : { kind: 'edit', oldText: inferred.oldText, newText: inferred.newText, all: fields?.['replace_all'] === true },
    }];
  }
  if (!fields || 'grantRoot' in fields) return [];
  const family = toolFamily(part.name, fields);
  const path = fields['file_path'] ?? fields['path'];
  return (family === 'write' || family === 'edit') && typeof path === 'string' && path.length > 0 ? [{ path, op: { kind: 'unknown' } }] : [];
}

function undoEdit(state: string, oldText: string, newText: string, all: boolean): string | null {
  if (newText === '') return oldText === '' ? state : null;
  if (all) return state.includes(newText) ? state.split(newText).join(oldText) : null;
  const at = state.indexOf(newText);
  // Seen twice, the edited one is not known: undoing the first could change the wrong line.
  if (at < 0 || state.indexOf(newText, at + 1) >= 0) return null;
  return state.slice(0, at) + oldText + state.slice(at + newText.length);
}

/**
 * What the file held before the first of `ops`, null when it did not exist,
 * undefined when the calls cannot be undone on `current`: a change outside
 * them moved the text they wrote, or a call did not say what it did.
 */
export function textBefore(current: string | null, ops: readonly FileOp[]): string | null | undefined {
  // Written whole first: the file is the thread's own, whatever came after.
  if (ops[0]?.kind === 'write') return null;
  let state = current;
  for (let at = ops.length - 1; at >= 0; at -= 1) {
    const op = ops[at]!;
    if (op.kind === 'delete') {
      if (op.text === null) return undefined;
      state = op.text;
      continue;
    }
    if (op.kind !== 'edit' || state === null) return undefined;
    let undone = undoEdit(state, op.oldText, op.newText, op.all);
    // An agent quotes lines with `\n` even in a file written with `\r\n`.
    if (undone === null && state.includes('\r\n')) undone = undoEdit(state, op.oldText.replace(/\r?\n/g, '\r\n'), op.newText.replace(/\r?\n/g, '\r\n'), op.all);
    if (undone === null) return undefined;
    state = undone;
  }
  return state;
}

/** Past this many cells the line count gives up rather than hold the core. */
const COUNT_CELLS_MAX = 4_000_000;

function linesOf(text: string): string[] {
  if (text === '') return [];
  const lines = text.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();
  return lines;
}

/** Lines added and removed from `before` to `after`, as a line diff counts them; null when too large to count. */
export function lineCounts(before: string | null, after: string | null): { additions: number | null; deletions: number | null } {
  const a = linesOf(before ?? '');
  const b = linesOf(after ?? '');
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start += 1;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) { endA -= 1; endB -= 1; }
  const n = endA - start;
  const m = endB - start;
  if (n === 0 || m === 0) return { additions: m, deletions: n };
  if (n * m > COUNT_CELLS_MAX) return { additions: null, deletions: null };
  // Longest common subsequence of the middle lines, one row at a time.
  let previous = new Uint32Array(m + 1);
  let row = new Uint32Array(m + 1);
  for (let i = 1; i <= n; i += 1) {
    const line = a[start + i - 1];
    for (let j = 1; j <= m; j += 1) {
      row[j] = line === b[start + j - 1] ? previous[j - 1]! + 1 : Math.max(previous[j]!, row[j - 1]!);
    }
    [previous, row] = [row, previous];
  }
  const common = previous[m]!;
  return { additions: m - common, deletions: n - common };
}

interface Touched {
  /** Relative to the thread's directory, `/` separators. */
  path: string;
  absolute: string;
  ops: FileOp[];
}

/**
 * The tool parts of the thread's answers in order, as stored: inputs and
 * documents stay inline, so the outputs moved to `part_blobs` are never read
 * back. A message still streaming is read from the journal's open copy.
 */
function toolParts(core: Core, threadId: ThreadId): ToolPart[] {
  core.journal.flushDeltas();
  const rows = core.journal.db
    .query("SELECT * FROM messages WHERE thread_id = ? AND role = 'assistant' ORDER BY rowid")
    .all(threadId) as MessageRow[];
  return rows.flatMap(row => (core.journal.streamingMessage(row.id) ?? toMessage(row)).parts)
    .filter((part): part is ToolPart => part.type === 'tool');
}

/** The files the thread's calls changed inside its directory, each with its changes in order. */
function touchedFiles(core: Core, threadId: ThreadId, cwd: string): Map<string, Touched> {
  const files = new Map<string, Touched>();
  for (const part of toolParts(core, threadId)) {
    for (const { path, op } of fileOps(part)) {
      let inside;
      try { inside = resolveInside(cwd, path, 'path'); } catch { continue; }
      if (inside.relative === '') continue;
      const seen = files.get(inside.relative);
      if (seen) seen.ops.push(op);
      else files.set(inside.relative, { path: inside.relative, absolute: inside.absolute, ops: [op] });
    }
  }
  return files;
}

interface Read {
  current: string | null;
  binary: boolean;
  /** Over the read ceiling: listed, never diffed. */
  tooBig: boolean;
}

async function readCurrent(cwd: string, file: Touched): Promise<Read> {
  if (!writeLandsInside(cwd, file.absolute)) return { current: null, binary: false, tooBig: false };
  const side = await readTreeSide(file.absolute, file.path);
  if (side.tooBig) return { current: null, binary: false, tooBig: true };
  if (side.data === null) return { current: null, binary: false, tooBig: false };
  if (hasNul(side.data)) return { current: null, binary: true, tooBig: false };
  return { current: new TextDecoder().decode(side.data), binary: false, tooBig: false };
}

function changeOf(file: Touched, read: Read): GitChange | null {
  const base = { path: file.path, oldPath: null, staged: false };
  if (read.binary || read.tooBig) {
    return { ...base, status: file.ops[0]?.kind === 'write' ? 'added' : 'modified', additions: null, deletions: null };
  }
  const before = textBefore(read.current, file.ops);
  if (before === undefined) {
    return { ...base, status: read.current === null ? 'deleted' : 'modified', additions: null, deletions: null };
  }
  if (before === read.current) return null;
  const status = before === null ? 'added' : read.current === null ? 'deleted' : 'modified';
  return { ...base, status, ...lineCounts(before, read.current) };
}

function cut(text: string | null): { text: string | null; truncated: boolean } {
  if (text === null) return { text, truncated: false };
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= DIFF_MAX_BYTES) return { text, truncated: false };
  return { text: new TextDecoder().decode(bytes.subarray(0, DIFF_MAX_BYTES)), truncated: true };
}

/** Held to what the caller may read: a paired device or a plugin as `git.diff` holds them, a shared worker by its file policy. */
function readable(core: Core, threadId: ThreadId, cwd: string, ctx: RpcContext, path: string): void {
  if (deviceBound(ctx.connection.identity.principal)) assertDeviceFile(core, threadId, cwd, path);
  core.sharedAccess.file(threadId, path, 'read', false, true)?.check();
}

export async function agentChanges(core: Core, threadId: ThreadId, ctx: RpcContext): Promise<{ changes: GitChange[] }> {
  const cwd = threadCwd(core, threadId);
  if (deviceBound(ctx.connection.identity.principal)) assertDeviceReadable(core, threadId);
  const changes: GitChange[] = [];
  for (const file of touchedFiles(core, threadId, cwd).values()) {
    try { readable(core, threadId, cwd, ctx, file.path); } catch { continue; }
    const change = changeOf(file, await readCurrent(cwd, file));
    if (change !== null) changes.push(change);
  }
  return { changes: changes.sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : 0) };
}

export async function agentDiff(core: Core, threadId: ThreadId, path: string, ctx: RpcContext): Promise<AgentDiff> {
  const cwd = threadCwd(core, threadId);
  if (deviceBound(ctx.connection.identity.principal)) assertDeviceReadable(core, threadId);
  const inside = resolveInside(cwd, path, 'files.changeDiff path');
  readable(core, threadId, cwd, ctx, inside.relative);
  const file = touchedFiles(core, threadId, cwd).get(inside.relative);
  if (!file) throw refused(`files.changeDiff: no call of this thread changed ${path}`, { field: 'path', path, expected: 'a path files.changes lists' });
  const read = await readCurrent(cwd, file);
  if (read.tooBig) throw refused(`files.changeDiff will not read ${path}: it is too large`, { path });
  const status = changeOf(file, read)?.status ?? 'modified';
  const base = { path: file.path, oldPath: null, status };
  if (read.binary) return { ...base, oldText: null, newText: null, binary: true, truncated: false, partial: false };
  const before = textBefore(read.current, file.ops);
  if (before !== undefined) {
    const [old, now] = [cut(before), cut(read.current)];
    return { ...base, oldText: old.text, newText: now.text, binary: false, truncated: old.truncated || now.truncated, partial: false };
  }
  // The calls cannot be undone on the file as it is: their own edits, before and after.
  const edits = file.ops.flatMap(op => op.kind === 'edit' ? [op] : []);
  const deleted = [...file.ops].reverse().find(op => op.kind === 'delete');
  const oldSide = edits.length > 0 ? edits.map(op => op.oldText).join('\n') : deleted?.kind === 'delete' ? deleted.text : null;
  const newSide = edits.length > 0 ? edits.map(op => op.newText).join('\n') : read.current;
  const [old, now] = [cut(oldSide), cut(newSide)];
  return { ...base, oldText: old.text, newText: now.text, binary: false, truncated: old.truncated || now.truncated, partial: true };
}

/** Owner, paired device, plugin with `files.read`, and the thread's own agent. */
export function registerAgentChangeMethods(core: Core): void {
  core.router.register('files.changes', (params, ctx) => agentChanges(core, params.threadId, ctx));
  core.router.register('files.changeDiff', (params, ctx) => agentDiff(core, params.threadId, params.path, ctx));
}
