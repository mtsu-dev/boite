/*
 * The Changes panel of a folder outside Git: the files the thread's own calls
 * changed, each diffed against what it held before them.
 */

import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { RpcErrorCode, type MessagePart } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { fileOps, hunkEdits, lineCounts, textBefore } from '../src/agent-changes.ts';
import { startTestCore, startTurn } from './harness.ts';
import type { TestCore } from './harness.ts';
import { rejection } from './settle.ts';

type ToolPart = Extract<MessagePart, { type: 'tool' }>;

function tool(name: string, input: unknown, documents?: ToolPart['documents']): ToolPart {
  return { type: 'tool', toolId: name, name, input, inputText: null, output: null, status: 'done', ...(documents ? { documents } : {}) };
}

describe('reading what the calls did', () => {
  test('an edit is undone on the file as it is now, a write first makes the file new', () => {
    const now = 'one\nTWO\nthree\n';
    expect(textBefore(now, [{ kind: 'edit', oldText: 'two', newText: 'TWO', all: false }])).toBe('one\ntwo\nthree\n');
    expect(textBefore(now, [{ kind: 'write', text: 'one\n' }, { kind: 'edit', oldText: 'x', newText: 'TWO', all: false }])).toBeNull();
    expect(textBefore('a b a', [{ kind: 'edit', oldText: 'c', newText: 'a', all: true }])).toBe('c b c');
    expect(textBefore('one\r\nTWO\r\n', [{ kind: 'edit', oldText: 'one\ntwo', newText: 'one\nTWO', all: false }])).toBe('one\r\ntwo\r\n');
    expect(textBefore(null, [{ kind: 'edit', oldText: 'a', newText: 'b', all: false }, { kind: 'delete', text: 'b\n' }])).toBe('a\n');
  });

  test('a text the calls no longer find, or a call that did not say what it did, cannot be undone', () => {
    expect(textBefore('xyz', [{ kind: 'edit', oldText: 'a', newText: 'b', all: false }])).toBeUndefined();
    expect(textBefore('x', [{ kind: 'unknown' }])).toBeUndefined();
    expect(textBefore(null, [{ kind: 'delete', text: null }])).toBeUndefined();
  });

  test('Claude, ACP, Codex and pi calls all name their files and changes', () => {
    expect(fileOps(tool('Edit', { file_path: 'a.ts', old_string: 'x', new_string: 'y', replace_all: true }, [{ kind: 'diff', path: 'a.ts', oldText: 'x', newText: 'y' }])))
      .toEqual([{ path: 'a.ts', op: { kind: 'edit', oldText: 'x', newText: 'y', all: true } }]);
    expect(fileOps(tool('Write', { file_path: 'b.ts', content: 'b\n' })))
      .toEqual([{ path: 'b.ts', op: { kind: 'write', text: 'b\n' } }]);
    expect(fileOps(tool('ApplyPatch', { changes: [
      { path: 'new.txt', kind: { type: 'add' }, diff: 'hello\n' },
      { path: 'old.txt', kind: { type: 'delete' }, diff: 'bye\n' },
      { path: 'mod.txt', kind: { type: 'update', move_path: null }, diff: '@@ -1,2 +1,2 @@\n keep\n-old\n+new\n' },
    ] }))).toEqual([
      { path: 'new.txt', op: { kind: 'write', text: 'hello\n' } },
      { path: 'old.txt', op: { kind: 'delete', text: 'bye\n' } },
      { path: 'mod.txt', op: { kind: 'edit', oldText: 'keep\nold', newText: 'keep\nnew', all: false } },
    ]);
    expect(fileOps(tool('edit', { path: 'c.ts', old_string: 'p', new_string: 'q' })))
      .toEqual([{ path: 'c.ts', op: { kind: 'edit', oldText: 'p', newText: 'q', all: false } }]);
    expect(fileOps({ ...tool('Edit', { file_path: 'a.ts', old_string: 'x', new_string: 'y' }), status: 'error' })).toEqual([]);
    expect(fileOps(tool('Bash', { command: 'ls' }))).toEqual([]);
  });

  test('a unified diff reads as one edit per hunk', () => {
    expect(hunkEdits('--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n c\n-d\n\\ No newline at end of file\n'))
      .toEqual([{ kind: 'edit', oldText: 'a', newText: 'b', all: false }, { kind: 'edit', oldText: 'c\nd', newText: 'c', all: false }]);
  });

  test('lines are counted as a line diff counts them', () => {
    expect(lineCounts(null, 'a\nb\n')).toEqual({ additions: 2, deletions: 0 });
    expect(lineCounts('a\nb\nc\n', 'a\nB\nc\nd\n')).toEqual({ additions: 2, deletions: 1 });
    expect(lineCounts('a\n', null)).toEqual({ additions: 0, deletions: 1 });
  });
});

describe('reading what the calls did, in the hard cases', () => {
  test('a removed line that reads as a header stays in its hunk when the hunk counts its lines', () => {
    expect(hunkEdits('--- a/q.sql\n+++ b/q.sql\n@@ -1,3 +1,2 @@\n a\n--- old note\n c\n'))
      .toEqual([{ kind: 'edit', oldText: 'a\n-- old note\nc', newText: 'a\nc', all: false }]);
    expect(hunkEdits('--- a/q.sql\n+++ b/q.sql\n@@ -1,1 +1,2 @@\n a\n+++ new note\n'))
      .toEqual([{ kind: 'edit', oldText: 'a', newText: 'a\n++ new note', all: false }]);
  });

  test('an edit whose new text shows more than once cannot be undone, rather than undo the wrong one', () => {
    expect(textBefore('flag = true\nother = true\n', [{ kind: 'edit', oldText: 'false', newText: 'true', all: false }])).toBeUndefined();
  });
});

describe('files.changes and files.changeDiff', () => {
  let harness: TestCore;
  let client: CoreClient;

  beforeEach(async () => {
    harness = await startTestCore();
    client = await harness.connect();
  });

  afterEach(async () => {
    await harness.stop();
  });

  async function threadIn(path: string): Promise<string> {
    const project = await client.call('projects.add', { path, name: 'plain' });
    const accounts = await client.call('accounts.list', {});
    const account = accounts.find((entry) => entry.providerId === 'echo');
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', title: 'plain' });
    await client.call('threads.subscribe', { threadId: thread.id });
    return thread.id;
  }

  test('outside Git, the file the agent edited is listed and diffed against what it held before', async () => {
    const root = join(harness.dataDir, 'plain');
    mkdirSync(join(root, 'src'), { recursive: true });
    const old = 'export function boot() {\n  return start();\n}';
    const edited = "export function boot() {\n  return start({ warm: true });\n  log('booted');\n}";
    // What the echo agent's edit leaves on disk: the file it names, with its new text in place.
    writeFileSync(join(root, 'src', 'app.ts'), `// head\n${edited}\n// tail\n`);
    const threadId = await threadIn(root);
    expect((await rejection(client.call('git.status', { threadId }))).reason).toMatchObject({ rpc: { data: { reason: 'not-a-repository' } } });
    expect(await client.call('files.changes', { threadId })).toEqual({ changes: [] });

    const { finished } = await startTurn(client, threadId, '[diff]', 10_000);
    expect((await finished).status).toBe('done');

    expect(await client.call('files.changes', { threadId })).toEqual({ changes: [
      { path: 'src/app.ts', status: 'modified', oldPath: null, staged: false, additions: 2, deletions: 1 },
    ] });
    expect(await client.call('files.changeDiff', { threadId, path: 'src/app.ts' })).toEqual({
      path: 'src/app.ts', oldPath: null, status: 'modified',
      oldText: `// head\n${old}\n// tail\n`, newText: readFileSync(join(root, 'src', 'app.ts'), 'utf8'),
      binary: false, truncated: false, partial: false,
    });

    // Changed again by hand, the calls' text is gone: their own edit is what is left to show.
    writeFileSync(join(root, 'src', 'app.ts'), 'rewritten\n');
    expect((await client.call('files.changes', { threadId })).changes).toEqual([
      { path: 'src/app.ts', status: 'modified', oldPath: null, staged: false, additions: null, deletions: null },
    ]);
    expect(await client.call('files.changeDiff', { threadId, path: 'src/app.ts' })).toMatchObject({ oldText: old, newText: edited, partial: true });

    // Gone from the disk, it reads as deleted.
    rmSync(join(root, 'src', 'app.ts'));
    expect((await client.call('files.changes', { threadId })).changes.map((change) => change.status)).toEqual(['deleted']);

    expect((await rejection(client.call('files.changeDiff', { threadId, path: 'other.ts' }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused, message: expect.stringContaining('other.ts') } });
    expect((await rejection(client.call('files.changeDiff', { threadId, path: '../outside.ts' }))).reason).toMatchObject({ message: expect.stringContaining('leaves the thread') });
  });
});
