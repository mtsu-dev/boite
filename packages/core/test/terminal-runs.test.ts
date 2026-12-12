import { realpathSync } from 'node:fs';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { MAX_THREAD_RUNS, type Message, type MessagePart } from '@boite/contracts';
import { OutputTail, plainOutput, runArgs } from '../src/terminal-runs.ts';
import { echoThread, startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import type { CoreClient } from '../src/client.ts';
import { thrown } from './settle.ts';

type ToolPart = Extract<MessagePart, { type: 'tool' }>;

describe('the output a run keeps', () => {
  test('drops escapes and keeps a rewritten line as it was last drawn', () => {
    expect(plainOutput('\x1b[32mok\x1b[0m\r\n10%\r50%\r100%\ndone\x1b]0;title\x07')).toBe('ok\n100%\ndone');
  });

  test('keeps the end from a line start and counts what went before it', () => {
    const tail = new OutputTail(12);
    tail.push('first line\n');
    tail.push('second\n');
    tail.push('end\n');
    expect(tail.text()).toBe('second\nend\n');
    expect(tail.dropped).toBe('first line\n'.length);
  });

  test('gives each shell the command its own way', () => {
    expect(runArgs({ exe: '/bin/bash', args: [], kind: 'posix' }, 'ls -la')).toEqual(['-c', 'ls -la']);
    expect(runArgs({ exe: 'pwsh', args: ['-NoLogo'], kind: 'powershell' }, 'ls')).toEqual(['-NoLogo', '-NonInteractive', '-Command', 'ls']);
    expect(runArgs({ exe: 'cmd.exe', args: [], kind: 'cmd' }, 'dir')).toEqual(['/d', '/s', '/c', 'dir']);
  });
});

describe('terminals.run', () => {
  let harness: TestCore;
  beforeEach(async () => { harness = await startTestCore(); });
  afterEach(async () => { await harness.stop(); });

  async function threadWithTurn(client: CoreClient): Promise<string> {
    const { threadId } = await echoThread(harness, client);
    await client.call('threads.subscribe', { threadId });
    const { finished } = await startTurn(client, threadId, 'hello');
    await finished;
    return threadId;
  }

  async function ran(client: CoreClient, threadId: string, command: string, stop = false): Promise<Message> {
    const started: Message[] = [];
    const off = client.on('message.started', message => { if (message.threadId === threadId && message.role === 'system') started.push(message); });
    try {
      const { runId, messageId } = await client.call('terminals.run', { threadId, command });
      if (stop) {
        await waitFor(() => harness.core.terminals.threadProcesses(threadId as never) > 0, 10_000);
        expect(await client.call('terminals.runStop', { threadId, runId })).toEqual({ stopped: true });
      }
      await waitFor(() => started.some(message => message.id === messageId), 20_000);
      return started.find(message => message.id === messageId)!;
    } finally { off(); }
  }

  test('runs in the thread folder and records its output and exit code without a turn', async () => {
    const client = await harness.connect();
    const threadId = await threadWithTurn(client);
    const before = await client.call('threads.get', { threadId });
    const message = await ran(client, threadId, 'echo hello && exit 3');
    expect(message.role).toBe('system');
    const part = message.parts[0] as ToolPart;
    expect(part.type).toBe('tool');
    expect(part.userRun).toEqual({});
    expect(part.input).toEqual({ command: 'echo hello && exit 3' });
    expect(part.output?.trim()).toBe('hello');
    expect(part.exitCode).toBe(3);
    expect(part.status).toBe('error');
    const after = await client.call('threads.get', { threadId });
    expect(after.turns.map(turn => turn.id)).toEqual(before.turns.map(turn => turn.id));
    expect(after.messages.at(-1)?.id).toBe(message.id);
    expect(message.turnId).toBe(before.turns.at(-1)!.id);
    if (process.platform === 'win32') return;
    const pwd = await ran(client, threadId, 'pwd -P');
    expect((pwd.parts[0] as ToolPart).status).toBe('done');
    expect((pwd.parts[0] as ToolPart).output?.trim()).toBe(realpathSync(after.cwd));
  });

  test('Stop ends the command and its message says so', async () => {
    const client = await harness.connect();
    const threadId = await threadWithTurn(client);
    const message = await ran(client, threadId, 'sleep 30', true);
    const part = message.parts[0] as ToolPart;
    expect(part.userRun).toEqual({ stopped: 'user' });
    expect(part.exitCode).toBeNull();
    expect(part.status).toBe('error');
    expect(await client.call('terminals.runStop', { threadId, runId: 'run-gone' })).toEqual({ stopped: false });
  });

  test('refuses an empty command, a thread without a turn, an archived one and too many at once', async () => {
    const client = await harness.connect();
    const { threadId: fresh } = await echoThread(harness, client, 'fresh');
    expect(await thrown(client.call('terminals.run', { threadId: fresh, command: 'ls' }))).toThrow(/needs a thread with a turn/);
    const threadId = await threadWithTurn(client);
    expect(await thrown(client.call('terminals.run', { threadId, command: '   ' }))).toThrow(/expected a command line/);
    expect(await thrown(client.call('terminals.run', { threadId: 'thr_missing', command: 'ls' }))).toThrow();
    const runs = await Promise.all(Array.from({ length: MAX_THREAD_RUNS }, () => client.call('terminals.run', { threadId, command: 'sleep 30' })));
    expect(await thrown(client.call('terminals.run', { threadId, command: 'ls' }))).toThrow(/at most/);
    await client.call('threads.archive', { threadId });
    await waitFor(() => harness.core.terminals.runs.running(threadId as never) === 0, 10_000);
    expect(runs).toHaveLength(MAX_THREAD_RUNS);
    expect(await thrown(client.call('terminals.run', { threadId, command: 'ls' }))).toThrow(/is archived/);
  });
});
