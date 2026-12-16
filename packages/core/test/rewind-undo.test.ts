import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
let client: CoreClient;
let cwd: string;
let threadId: string;
let restore: (() => void) | undefined;
let sessions = 0;
/** What the next turn writes to app.ts: its prompt as typed (a seeded prompt carries the kept history). */
let written = '';
/** The session each turn started on. */
let resumed: (string | null)[] = [];

beforeEach(async () => {
  h = await startTestCore();
  client = await h.connect();
  cwd = join(h.dataDir, 'workspace');
  await mkdir(cwd);
  const project = await client.call('projects.add', { path: cwd, name: 'workspace' });
  const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
  threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id })).id;
  sessions = 0;
  resumed = [];
  restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      resumed.push(ctx.sessionId);
      return { stop() {}, done: (async () => {
        await writeFile(join(cwd, 'app.ts'), written);
        const id = ctx.emit.startMessage('assistant');
        ctx.emit.part(id, 0, { type: 'text', text: `answer to ${written}` });
        ctx.emit.complete(id, 'complete');
        return { status: 'done' as const, sessionId: `session-${++sessions}`, usage: null };
      })() };
    },
  });
});
afterEach(async () => { restore?.(); await h.stop(); });

async function run(prompt: string): Promise<string> {
  written = prompt;
  const turn = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => h.core.journal.getTurn(turn.id)?.finishedAt != null);
  return h.core.threads.get(threadId).messages.find(message => message.turnId === turn.id && message.role === 'user')!.id;
}

function texts(): string[] {
  return h.core.threads.get(threadId).messages.flatMap(message => message.parts.flatMap(part => part.type === 'text' ? [`${message.role}: ${part.text}`] : []));
}

test('an undo kept by the core puts back the same messages, session and files', async () => {
  await writeFile(join(cwd, 'app.ts'), 'initial');
  await run('first');
  const messageId = await run('second');
  const before = h.core.threads.get(threadId);
  expect(before.sessionId).toBe('session-2');
  const shown = texts();
  expect(shown).toEqual(['user: first', 'assistant: answer to first', 'user: second', 'assistant: answer to second']);

  const undone = await client.call('threads.rewind', { threadId, messageId, keep: true });
  expect(undone.files).toEqual({ status: 'restored', count: 1 });
  expect(await readFile(join(cwd, 'app.ts'), 'utf8')).toBe('first');
  expect(texts()).toEqual(shown.slice(0, 2));

  const events: unknown[] = [];
  const watcher = await h.connect();
  await watcher.call('threads.subscribe', { threadId });
  watcher.on('message.restored', payload => events.push(payload));
  const back = await client.call('threads.unrewind', { threadId, messageId });
  expect(back.files).toEqual({ status: 'restored', count: 1 });
  expect(await readFile(join(cwd, 'app.ts'), 'utf8')).toBe('second');
  expect(texts()).toEqual(shown);
  expect(back.thread.messages.map(message => message.id)).toEqual(before.messages.map(message => message.id));
  const thread = h.core.threads.require(threadId);
  expect(thread.sessionId).toBe(before.sessionId);
  expect(thread.sessionGeneration).toBeGreaterThan(undone.thread.sessionGeneration ?? 0);
  await waitFor(() => events.length === 1);
  expect(events[0]).toEqual({ threadId, messageId });
  // The search index has the restored message again.
  expect(h.core.journal.db.query('SELECT 1 FROM message_search_keys WHERE message_id = ?').get(messageId)).not.toBeNull();

  // Taken once: a second put back has nothing to put.
  expect(await thrown(client.call('threads.unrewind', { threadId, messageId }))).toThrow('nothing to put back');
  // The next turn resumes the original session.
  await run('third');
  expect(resumed.at(-1)).toBe(before.sessionId);
});

test('the next send, a rewind without keep and a file changed since end the way back', async () => {
  await run('first');
  let messageId = await run('second');
  await client.call('threads.rewind', { threadId, messageId, keep: true });
  await run('other');
  expect(await thrown(client.call('threads.unrewind', { threadId, messageId }))).toThrow('nothing to put back');

  messageId = await run('again');
  await client.call('threads.rewind', { threadId, messageId });
  expect(await thrown(client.call('threads.unrewind', { threadId, messageId }))).toThrow('nothing to put back');

  messageId = await run('last');
  await client.call('threads.rewind', { threadId, messageId, keep: true });
  await writeFile(join(cwd, 'app.ts'), 'edited by hand');
  expect(await thrown(client.call('threads.unrewind', { threadId, messageId }))).toThrow('app.ts changed since the undo');
  // Nothing was written: the file and the thread stay as they were.
  expect(await readFile(join(cwd, 'app.ts'), 'utf8')).toBe('edited by hand');
  expect(texts().filter(text => text.startsWith('user:'))).toEqual(['user: first', 'user: other']);
  if (process.platform !== 'win32') {
    // A file that became something it cannot read (here a pipe) has changed too, and says so by name.
    await rm(join(cwd, 'app.ts'));
    Bun.spawnSync(['mkfifo', join(cwd, 'app.ts')]);
    expect(await thrown(client.call('threads.unrewind', { threadId, messageId }))).toThrow('app.ts changed since the undo');
    await rm(join(cwd, 'app.ts'));
  }
  // Put back as the undo left it, the exchange comes back.
  await writeFile(join(cwd, 'app.ts'), 'other');
  await client.call('threads.unrewind', { threadId, messageId });
  expect(await readFile(join(cwd, 'app.ts'), 'utf8')).toBe('last');
  expect(texts().filter(text => text.startsWith('user:'))).toEqual(['user: first', 'user: other', 'user: last']);
});

test('an edit looks for a move in the removed messages without reading their tool output back', async () => {
  await run('first');
  const messageId = await run('second');
  const { turnId } = h.core.journal.getMessage(messageId)!;
  const output = 'PASS packages/example/test/file.ts\n'.repeat(1024);
  h.core.journal.putMessage({
    id: 'msg_log', threadId, turnId, role: 'assistant', state: 'complete', createdAt: Date.now(),
    parts: [{ type: 'tool', name: 'Bash', toolId: 'log', input: { command: 'bun test' }, output, status: 'done' }],
  });
  expect(h.core.journal.db.query("SELECT count(*) AS n FROM part_blobs WHERE message_id = 'msg_log'").get()).toEqual({ n: 1 });

  const reads = spyOn(h.core.journal, 'getMessage');
  try {
    await client.call('threads.rewind', { threadId, messageId, keep: true });
    expect(reads.mock.calls.map(([id]) => id).filter(id => id !== messageId)).toEqual([]);
  } finally { reads.mockRestore(); }
  expect(texts()).toEqual(['user: first', 'assistant: answer to first']);
  await client.call('threads.unrewind', { threadId, messageId });
  expect(h.core.journal.getMessage('msg_log')!.parts[0]).toMatchObject({ type: 'tool', output });
});
