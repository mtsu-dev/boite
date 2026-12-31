import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import { afterEach, describe, expect, test } from 'bun:test';
import type { MessagePart, RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { runAcpLogin } from '../src/drivers/acp/login.ts';
import { toolOutputText } from '../src/drivers/acp/turn.ts';
import { sessionNotificationOf } from '../src/drivers/acp/updates.ts';
import { stderrLines } from '../src/drivers/lines.ts';
import { getDriver } from '../src/drivers/index.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, countProcesses, expectBackgroundRecovery } from './scripted-provider.ts';
import { thrown } from './settle.ts';
import { FAKE_AGENT, acpAccount, acpThread, closeAcpCore, fakeLog, harness, logFile, releaseHarness, setModeCount, startCore, startThread, collectLogs, initializeCount, runTurn } from './acp-fixture.ts';

test('ACP named task calls reach the native team without exposing the side conversation', async () => {
  const { client, threadId } = await startThread();
  // The file's first turn starts the fake agent and the ACP driver cold: 1.3
  // to 4.1 s on passing Windows runners, past the client's 5 s default on a slow one.
  const { finished } = await startTurn(client, threadId, '[agents]', 20000);
  expect((await finished).status).toBe('done');
  expect((await client.call('delegation.get', { threadId })).nativeAgents).toEqual([
    expect.objectContaining({ toolId: 'native-acp', name: 'reviewer', task: 'Review parser boundaries', status: 'done', result: 'Parser checked' }),
  ]);
});

test('ACP takes an effort change while its prompt runs, as the same config option', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
  const turn = await client.call('turns.start', { threadId, prompt: '[slow]' });
  await waitFor(() => fakeLog().includes('waiting for cancel'));
  await client.call('threads.update', { threadId, effort: 'high' });
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'high');
  expect(countLogLines(fakeLog(), 'set_config_option thought_level high')).toBe(1);
  expect((await client.call('threads.get', { threadId })).turns[0]).toMatchObject({ id: turn.id, status: 'running' });
  expect(fakeLog().split('session/prompt').length - 1).toBe(1);
  await client.call('turns.stop', { threadId });
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
});

test('ACP replaces an idle warm process before the next turn once its agent changed outside Boite', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  // What the agent reads its models from: an edit or an update may add a model the running process does not know.
  const models = join(harness!.dataDir, 'agent-models');
  mkdirSync(models);
  const provider = harness!.core.providers.require('acp-fake');
  provider.modelSources = [{ variable: 'ACP_FAKE_MODELS', path: 'models.json' }];
  profileFor(provider)!.env = { ...profileFor(provider)!.env, ACP_FAKE_MODELS: models };
  await (await startTurn(client, threadId, 'Before the change')).finished;
  await (await startTurn(client, threadId, 'Nothing changed')).finished;
  expect(countLogLines(fakeLog(), 'initialize')).toBe(1);
  writeFileSync(join(models, 'models.json'), '{"models":["fake-new"]}');
  await (await startTurn(client, threadId, 'After the change')).finished;
  expect(countLogLines(fakeLog(), 'initialize')).toBe(2);
  // The new process carries on the same conversation.
  expect(fakeLog()).toContain('loaded:');
  expect(fakeLog().split('new:').length - 1).toBe(1);
  await (await startTurn(client, threadId, 'Nothing changed since')).finished;
  expect(countLogLines(fakeLog(), 'initialize')).toBe(2);
});

test('ACP keeps an idle process whose earlier prompt left a delegation working, even once its agent changed', async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  const core = harness!.core;
  const models = join(harness!.dataDir, 'agent-models');
  mkdirSync(models);
  const profile = { detect: {}, isolation: {}, env: { ACP_FAKE_MODELS: models }, executable: [{ kind: 'file' as const, value: process.execPath }], launch: { args: [FAKE_AGENT] } };
  Object.assign(core.providers.require('hermes'), { auth: { kind: 'none' }, env: {}, seedFiles: undefined, profiles: { windows: profile, linux: profile, macos: profile },
    modelSources: [{ variable: 'ACP_FAKE_MODELS', path: 'models.json' }] });
  await client.call('providers.setEnabled', { providerId: 'hermes', enabled: true });
  const account = await client.call('accounts.add', { providerId: 'hermes', label: 'Fixture' });
  const project = await client.call('projects.add', { path: harness!.dataDir });
  const threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'hermes', accountId: account.id })).id;
  await client.call('threads.subscribe', { threadId });
  // Hermes ends its prompt with a delegation still running in the process.
  for (const gate of ['first', 'second', 'end']) writeFileSync(`${logFile}.${gate}`, '');
  expect((await (await startTurn(client, threadId, '[parallel-tools] [detached-delegation]')).finished).status).toBe('done');
  expect(countLogLines(fakeLog(), 'initialize')).toBe(1);
  writeFileSync(join(models, 'models.json'), '{"models":["fake-new"]}');
  await (await startTurn(client, threadId, 'After the change')).finished;
  // Replacing the process would end the delegation with it.
  expect(countLogLines(fakeLog(), 'initialize')).toBe(1);
});

test('ACP reads as waiting for the provider once its prompt is out, not as starting', async () => {
  const { client, threadId } = await startThread();
  const turn = await client.call('turns.start', { threadId, prompt: '[slow]' });
  await waitFor(() => fakeLog().includes('waiting for cancel'));
  expect(harness!.core.threads.get(threadId).progress).toMatchObject({ turnId: turn.id, phase: 'waiting' });
  await client.call('turns.stop', { threadId });
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
});

test('ACP changes the running session mode without another prompt', async () => {
  const { client, threadId } = await startThread();
  const turn = await client.call('turns.start', { threadId, prompt: '[slow]' });
  await waitFor(() => fakeLog().includes('waiting for cancel'));
  await client.call('threads.update', { threadId, permissionMode: 'yolo' });
  await waitFor(() => setModeCount('yolo') === 1);
  await client.call('threads.update', { threadId, permissionMode: 'default' });
  await waitFor(() => setModeCount('default') === 1);
  expect((await client.call('threads.get', { threadId })).turns[0]).toMatchObject({ id: turn.id, status: 'running' });
  expect(fakeLog().split('session/prompt').length - 1).toBe(1);
  await client.call('turns.stop', { threadId });
});

afterEach(closeAcpCore);

test('a crashed ACP process reports commands that outlived their prompt', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await expectBackgroundRecovery(client, threadId, ['Watch the build', 'Review the async parser']);
});

test('an explicit background tool an ACP prompt left pending counts once it starts between prompts, and its loss is reported', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await client.call('threads.subscribe', { threadId });
  const processes = countProcesses(client, threadId);
  const shown: string[][] = [];
  client.on('thread.background', event => { if (event.threadId === threadId) shown.push(event.tasks.map(task => task.id)); });
  const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
    && message.parts.some(part => part.type === 'text' && part.text.startsWith('Background work did not finish')), 6_000);
  void notice.catch(() => undefined);
  expect((await (await startTurn(client, threadId, '[background-work][late-start]')).finished).status).toBe('done');
  // Still pending when the prompt answered: kept for its start, not shown as running.
  expect((harness!.core.threads.get(threadId).background ?? []).map(task => task.id)).toEqual(['async-shell', 'async-child']);
  writeFileSync(`${logFile}.late-start`, '');
  await waitFor(() => fakeLog().includes('late start sent'));
  process.kill(processes.started[0]!.pid, 'SIGKILL');
  expect((await notice).parts).toEqual([expect.objectContaining({
    type: 'text', text: 'Background work did not finish before the agent process exited: "Watch the build", "Review the async parser", "Never started".',
  })]);
  expect(shown).toContainEqual(['async-shell', 'async-child', 'unstarted-child']);
}, 20_000);

/** Past the driver's own tick after the exit, well inside `EXIT_GRACE_MS`. */
const LATE_FRAME_MS = 100;

/**
 * Hold the next agent process's stdout open past its exit and inject the `async-child` completion.
 * A grandchild inheriting the pipe delivered that frame on Linux, but the Windows runner never saw it.
 * `afterExit` runs once the exit is seen and the real pipe ended, while the driver still waits for the held one.
 * `late` replaces the injected frames, given the session and the last `session/prompt` request's id.
 */
function completeAfterExit(
  h: TestCore,
  threadId: string,
  afterExit: () => Promise<unknown> = async () => undefined,
  late?: (sessionId: string | null, promptId: unknown) => object[],
): void {
  const procs = h.core.procs;
  const launch = procs.spawnChild;
  procs.spawnChild = (scope, cmd, args, opts) => {
    const child = launch.call(procs, scope, cmd, args, opts);
    if (scope !== threadId) return child;
    procs.spawnChild = launch;
    // Read through the real stream first, so the exit does not resume a reader of its own.
    const real = child.stdout;
    const held = new PassThrough();
    let sessionId: string | null = null;
    real.on('data', (chunk: Buffer) => {
      sessionId ??= /"sessionId":"([^"]+)"/.exec(chunk.toString())?.[1] ?? null;
    });
    real.pipe(held, { end: false });
    let promptId: unknown = null;
    const write = child.stdin.write.bind(child.stdin) as (chunk: unknown, ...rest: unknown[]) => boolean;
    child.stdin.write = ((chunk: unknown, ...rest: unknown[]) => {
      for (const line of String(chunk instanceof Uint8Array ? Buffer.from(chunk) : chunk).split('\n')) {
        if (line.includes('"session/prompt"')) promptId = (JSON.parse(line) as { id: unknown }).id;
      }
      return write(chunk, ...rest);
    }) as typeof child.stdin.write;
    const exited = new Promise(resolve => child.once('exit', resolve));
    const drained = new Promise(resolve => real.once('end', resolve));
    void Promise.all([exited, drained]).then(afterExit).then(() => setTimeout(() => {
      const frames = late?.(sessionId, promptId)
        ?? [{ jsonrpc: '2.0', method: 'session/update', params: { sessionId, update: { sessionUpdate: 'tool_call_update', toolCallId: 'async-child', status: 'completed' } } }];
      held.end(frames.map(frame => `${JSON.stringify(frame)}\n`).join(''));
    }, LATE_FRAME_MS));
    // A child closes once all its stdio closed, the held stdout included.
    const emit = child.emit.bind(child);
    let closing: unknown[] | null = null;
    let heldClosed = false;
    held.once('close', () => {
      heldClosed = true;
      if (closing !== null) emit('close', ...closing);
    });
    child.emit = ((event: string | symbol, ...rest: unknown[]) => {
      if (event !== 'close' || heldClosed) return emit(event, ...rest);
      closing = rest;
      return true;
    }) as typeof child.emit;
    Object.defineProperty(child, 'stdout', { value: held });
    return child;
  };
}

test('a prompt sent while an idle ACP process drains its exit carries the work that exit lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await client.call('threads.subscribe', { threadId });
  const processes = countProcesses(client, threadId);
  const lost = (text: string) => text.startsWith('Background work did not finish');
  // The fake agent answers what follows a `User request:` delimiter, which the short-answer rule adds.
  await client.call('settings.set', { shortAnswers: true });
  harness!.core.journal.setSetting('brain', { path: null, enabled: false, boiteGuide: true });
  // The user's prompt reaches the core while the dead process's last frames are still being read.
  const sent = Promise.withResolvers<RpcEvents['turn.finished']>();
  completeAfterExit(harness!, threadId, async () => sent.resolve((await startTurn(client, threadId, 'carry on', 20_000)).finished));
  expect((await (await startTurn(client, threadId, '[background-work]')).finished).status).toBe('done');
  expect(processes.started).toHaveLength(1);
  process.kill(processes.started[0]!.pid, 'SIGKILL');
  const next = await sent.promise;
  expect(next.status).toBe('done');
  expect(next.execution?.backgroundRecovery).toBeUndefined();
  const { messages } = await client.call('threads.get', { threadId });
  expect(messages.filter(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && lost(part.text)))
    .map(message => message.parts)).toEqual([[expect.objectContaining({
    type: 'text', text: 'Background work did not finish before the agent process exited: "Watch the build".',
  })]]);
  // That prompt, not a recovery after it, tells the agent what the exit cut.
  const reply = JSON.stringify(messages.filter(message => message.turnId === next.id && message.role === 'assistant'));
  expect(reply).toContain('Watch the build');
  expect(reply).not.toContain('Review the async parser');
});

test('an ACP process dying during its prompt reports the background work its last notifications left running', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await client.call('threads.subscribe', { threadId });
  const lost = (text: string) => text.startsWith('Background work did not finish');
  const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
    && message.parts.some(part => part.type === 'text' && lost(part.text)), 4_000);
  // The background child ends after the exit: that completion is in the pipe, not lost.
  completeAfterExit(harness!, threadId);
  const failed = await (await startTurn(client, threadId, '[background-work][crash]', 20_000)).finished;
  expect(failed.status).toBe('error');
  expect(failed.error).toContain('exited with code 3');
  expect((await notice).parts).toEqual([expect.objectContaining({
    type: 'text', text: 'Background work did not finish before the agent process exited: "Watch the build".',
  })]);
  // A turn that failed starts no recovery: the next prompt carries the loss.
  // The short-answer rule puts Boite's text before a `User request:` delimiter.
  await client.call('settings.set', { shortAnswers: true });
  harness!.core.journal.setSetting('brain', { path: null, enabled: false, boiteGuide: true });
  const next = await (await startTurn(client, threadId, 'carry on', 20_000)).finished;
  expect(next.status).toBe('done');
  const { messages } = await client.call('threads.get', { threadId });
  expect(messages.filter(message => message.role === 'system' && message.parts.some(part => part.type === 'text' && lost(part.text)))).toHaveLength(1);
  const reply = JSON.stringify(messages.filter(message => message.turnId === next.id && message.role === 'assistant'));
  expect(reply).not.toContain('Review the async parser');
  // Boite's notice sits above the user's request, not inside it.
  const carried = reply.indexOf('Watch the build');
  expect(carried).toBeGreaterThan(-1);
  expect(reply.indexOf('User request:')).toBeGreaterThan(carried);
});

test('a cold ACP prompt answered after its process exited keeps draining for a tool that starts after the answer', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await client.call('threads.subscribe', { threadId });
  const lost = (text: string) => text.startsWith('Background work did not finish');
  const notices: string[] = [];
  client.on('message.started', (message) => {
    if (message.threadId !== threadId || message.role !== 'system') return;
    for (const part of message.parts) if (part.type === 'text' && lost(part.text)) notices.push(part.text);
  });
  // Both tools are pending at the exit; the answer, then one tool's start, come from the still open stdout.
  completeAfterExit(harness!, threadId, undefined, (sessionId, promptId) => [
    { jsonrpc: '2.0', id: promptId, result: { stopReason: 'end_turn' } },
    { jsonrpc: '2.0', method: 'session/update', params: { sessionId, update: { sessionUpdate: 'tool_call_update', toolCallId: 'late-child', status: 'in_progress' } } },
  ]);
  const done = await (await startTurn(client, threadId, '[pending-work][crash]', 20_000)).finished;
  expect(done.status).toBe('done');
  await waitFor(() => notices.length > 0, 4_000);
  await Bun.sleep(200);
  expect(notices).toEqual(['Background work did not finish before the agent process exited: "Start after the answer".']);
});

describe('acp driver', () => {
  test('native plan events populate thread activity tasks', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[tasks]', 20000);
    expect((await finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).activity?.tasks).toEqual([
      { id: '0', text: 'Inspect source', status: 'completed' },
      { id: '1', text: 'Run checks', status: 'in_progress' },
    ]);
  });
  test('getDriver returns the acp driver', () => {
    expect(getDriver('acp').protocol).toBe('acp');
  });

  test('a plain prompt streams back as one text part, and the session id is kept', async () => {
    const { client, threadId } = await startThread();

    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const prompt = 'the fake acp agent echoes this back';
    const { finished } = await startTurn(client, threadId, prompt, 20000);

    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
    // The agent sent three chunks; the journal coalesces them per thread every
    // 16 ms, so what a client sees is one or more deltas, never a whole part.
    expect(deltas.length).toBeGreaterThan(0);
    expect(deltas.join('')).toBe(prompt);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toMatch(/^acp-fake-/);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);
  });

  test('available_commands_update lists the agent commands, sent right after session/new', async () => {
    const { client, threadId } = await startThread();

    const listed: RpcEvents['thread.commands'][] = [];
    client.on('thread.commands', (event) => {
      if (event.threadId === threadId) listed.push(event);
    });

    const { finished } = await startTurn(client, threadId, 'hello', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.commands).toEqual([
      { name: 'fake-report', description: 'Write a status report', hint: '<summary>' },
      { name: 'fake-ping', description: 'Answer pong', hint: null },
    ]);
    // The fixture sends it from inside its `session/new` handler, before the
    // agent has answered that request, let alone taken a prompt: the session
    // has no turn running yet when the driver hears it.
    expect(listed.length).toBeGreaterThan(0);
  });

  test('a line that is not json on stdout is logged, and the turn goes through anyway', async () => {
    const client = await startCore();
    const logs = collectLogs(client);
    const threadId = await acpThread(client);

    const { finished } = await startTurn(client, threadId, '[noise]the answer', 20000);
    expect((await finished).status).toBe('done');

    // The sign-in link Antigravity prints in the middle of its ndjson stream.
    expect(logs.some((line) => line.includes('acp agent: Open the following link'))).toBe(true);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: 'the answer' }]);
  });

  test('a thought chunk becomes a thinking part ahead of the answer', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[thought]the answer', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test('a tool call arrives running, then done with its output', async () => {
    const { client, threadId } = await startThread();

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, '[tool]', 20000);
    expect((await finished).status).toBe('done');

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ toolId: 'fake-1', name: 'fake_tool', status: 'running', output: null });
    expect(tools[1]).toMatchObject({ toolId: 'fake-1', name: 'fake_tool', status: 'done', output: 'ok' });
  });

  test("a tool call's content becomes the part's documents, and an update with none keeps them", async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[documents]', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    const tools = (thread.messages[1]?.parts ?? []).filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);

    // The diff survived the update that carried no content, and no `oldText`
    // means a new file.
    expect(tools[0]).toMatchObject({ toolId: 'fake-diff', status: 'done', output: 'written' });
    expect(tools[0]?.type === 'tool' ? tools[0].documents : []).toEqual([
      { kind: 'diff', path: '/work/src/app.ts', oldText: '', newText: 'const answer = 42;\n' },
    ]);

    // The text block is a document, not the output: the output stays `rawOutput`.
    expect(tools[1]).toMatchObject({ toolId: 'fake-shot', status: 'done', output: 'captured' });
    const documents = tools[1]?.type === 'tool' ? (tools[1].documents ?? []) : [];
    expect(documents).toHaveLength(2);
    expect(documents[0]).toEqual({ kind: 'markdown', title: null, text: '# the note\nwhat the tool saw' });
    expect(documents[1]).toMatchObject({ kind: 'image', mimeType: 'image/png', alt: null });
    expect(documents[1]?.kind === 'image' ? documents[1].data.startsWith('iVBORw0KGgo') : false).toBe(true);
  });

  test('an image over the 2 MB cap comes back as a line saying so, not as base64', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[big-image]', 30000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    const tool = (thread.messages[1]?.parts ?? []).find((part) => part.type === 'tool');
    const documents = tool?.type === 'tool' ? (tool.documents ?? []) : [];
    expect(documents).toHaveLength(1);
    expect(documents[0]?.kind).toBe('markdown');
    const text = documents[0]?.kind === 'markdown' ? documents[0].text : '';
    expect(text).toContain('too large');
    expect(text).toContain('2.5 MB');
    // Nothing of the payload was journalled.
    expect(text).not.toContain('AAAA');
  });

  test('YOLO accepts an ACP permission without a card even when the agent asks anyway', async () => {
    const { client, threadId } = await startThread(undefined, undefined, 'yolo');
    const requested: string[] = [];
    client.on('permission.requested', request => {
      requested.push(request.id);
      void client.call('permissions.answer', { requestId: request.id, decision: 'deny' });
    });
    const { finished } = await startTurn(client, threadId, '[permission]', 20000);
    expect((await finished).status).toBe('done');
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    expect(parts.filter(part => part.type === 'text').map(part => part.text).join('')).toContain('allowed');
    expect(parts.filter(part => part.type === 'permission')).toEqual([]);
    expect(requested).toEqual([]);
  });

  test('a permission is asked, answered, and the answer reaches the agent', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerPermission(client, threadId, 'allow');
    expect(allowed.status).toBe('done');
    expect(allowed.text).toBe('allowed');
    expect(allowed.permission).toMatchObject({ type: 'permission', toolName: 'fake_tool', decision: 'allow' });

    const denied = await answerPermission(client, threadId, 'deny');
    expect(denied.status).toBe('done');
    expect(denied.text).toBe('denied');
    expect(denied.permission).toMatchObject({ type: 'permission', toolName: 'fake_tool', decision: 'deny' });
  });

  async function answerPermission(
    client: CoreClient,
    threadId: string,
    decision: 'allow' | 'deny',
  ): Promise<{ status: string; text: string; permission: MessagePart | undefined }> {
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[permission]', 20000);

    const request = await requested;
    expect(request.toolName).toBe('fake_tool');
    expect(request.input).toEqual({ echo: true });
    await client.call('permissions.answer', { requestId: request.id, decision });

    const done = await finished;
    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    const parts = assistant?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    return {
      status: done.status,
      text: text?.type === 'text' ? text.text : '',
      permission: parts.find((part) => part.type === 'permission'),
    };
  }

  test('the turn usage carries the agent tokens and the USD cost it reported', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[usage]', 20000);

    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.usage).toEqual({
      inputTokens: 8,
      outputTokens: 4,
      cacheReadTokens: 2,
      cacheWriteTokens: 0,
      buckets: 1,
      costUsdEquivalent: 0.0042,
    });
    // `used` and `size` of the same update are the context meter.
    const thread = await client.call('threads.get', { threadId });
    expect(thread.context).toMatchObject({ tokens: 12, window: 200 });
    expect(thread.context?.at).toBeGreaterThan(0);
  });

  test('an Antigravity interaction keeps the selected option id', async () => {
    const { client, threadId } = await startThread();
    harness!.core.providers.require('acp-fake').quirks = ['antigravity'];
    const requested = client.next('question.asked', (request) => request.threadId === threadId);
    const { finished } = await startTurn(client, threadId, '[question]', 20000);
    const request = await requested;
    expect(request.options.map((option) => option.id)).toEqual(['yes', 'no']);
    // No free field, so no file either: ACP's answer is an option id.
    expect(await thrown(client.call('questions.answer', {
      threadId, questionId: request.id, optionIds: ['no'], attachments: [{ kind: 'file', mimeType: 'text/plain', data: 'aGk=', name: 'a.txt' }],
    }))).toThrow('the question takes no files');
    await client.call('questions.answer', { threadId, questionId: request.id, optionIds: ['no'] });
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.at(-1)?.parts.some((part) => part.type === 'text' && part.text === 'denied')).toBe(true);
  });

  test('stopping a turn cancels the session and the agent process is gone', async () => {
    const { client, threadId } = await startThread();

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    const agent = await started;

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await exited;

    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    // Windows traces exact process events, so a short-lived descendant of the
    // agent can sit beside it (CI saw two records): every one must have exited.
    let trace = await client.call('trace.get', { threadId });
    for (let i = 0; i < 100 && trace.some(record => record.exitedAt === null); i++) {
      await Bun.sleep(50);
      trace = await client.call('trace.get', { threadId });
    }
    expect(trace.map(record => record.pid)).toContain(agent.pid);
    expect(trace.filter(record => record.exitedAt === null)).toEqual([]);
  });

  test('a stop while the agent is still starting ends the turn at once, and the next turn runs', async () => {
    const { client, threadId } = await startThread();
    process.env['ACP_FAKE_HANG_INIT'] = '1';

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, 'never answered', 20000);
    await started;
    await waitFor(() => initializeCount() === 1, 10000);

    const stoppedAt = Date.now();
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    expect(Date.now() - stoppedAt).toBeLessThan(2000);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);

    delete process.env['ACP_FAKE_HANG_INIT'];
    await runTurn(client, threadId, 'after the stop');
  });

  test('a stop on an agent that ignores session/cancel closes it past the grace', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[deaf]', 20000);
    await waitFor(() => fakeLog().includes('deaf'), 10000);

    const stoppedAt = Date.now();
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    expect(Date.now() - stoppedAt).toBeLessThan(6000);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);

    await runTurn(client, threadId, 'after the stop');
  });

  test('a session the agent forgot is replaced in the same turn, carrying the history', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'remember the word apricot');
    const forgotten = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(forgotten).toMatch(/^acp-fake-/);

    process.env['ACP_FAKE_FORGET'] = '1';
    const { finished } = await startTurn(client, threadId, 'second message', 20000);
    const turn = await finished;
    // The core forgot the session and ran the turn again on a fresh one.
    expect(turn.status).toBe('done');
    expect(fakeLog()).toContain(`load-refused:${forgotten}`);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionGeneration).toBe(1);
    expect(thread.sessionId).toMatch(/^acp-fake-/);
    expect(thread.sessionId).not.toBe(forgotten);
    // The fake answers with the prompt it got: the history rode along.
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    const text = answer?.type === 'text' ? answer.text : '';
    expect(text).toContain('<conversation-history>');
    expect(text).toContain('remember the word apricot');
    expect(text).toContain('second message');
  });

  test('an agent without loadSession gets the history on every cold turn', async () => {
    const client = await startCore({ warmProcessMinutes: 0 });
    process.env['ACP_FAKE_NO_LOAD'] = '1';
    const threadId = await acpThread(client);
    await runTurn(client, threadId, 'remember the word apricot');
    await runTurn(client, threadId, 'second message');

    expect(fakeLog()).not.toContain('loaded:');
    const thread = await client.call('threads.get', { threadId });
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    const text = answer?.type === 'text' ? answer.text : '';
    expect(text).toContain('<conversation-history>');
    expect(text).toContain('remember the word apricot');
  });

  test('an agent without loadSession gets the history when a warm process went between turns', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_NO_LOAD'] = '1';
    const threadId = await acpThread(client);
    await runTurn(client, threadId, 'remember the word apricot');
    const first = (await client.call('threads.get', { threadId })).sessionId;
    expect(first).toMatch(/^acp-fake-/);
    // What the idle window does, and an archive, a provider update or shutdown.
    getDriver('acp').releaseThread?.(threadId);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);

    await runTurn(client, threadId, 'second message');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toMatch(/^acp-fake-/);
    expect(thread.sessionId).not.toBe(first);
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    const text = answer?.type === 'text' ? answer.text : '';
    expect(text).toContain('<conversation-history>');
    expect(text).toContain('remember the word apricot');
    expect(text).toContain('second message');

    // The new session is warm now: the next turn is sent no history again.
    await runTurn(client, threadId, 'third message');
    const after = await client.call('threads.get', { threadId });
    const last = after.messages.at(-1)?.parts.find((part) => part.type === 'text');
    expect(last?.type === 'text' ? last.text : '').not.toContain('<conversation-history>');
    expect(after.sessionId).toBe(thread.sessionId);
  });

  test('a load refused for want of a sign-in keeps the session, and the next turn loads it', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'remember the word apricot');
    const kept = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(kept).toMatch(/^acp-fake-/);

    process.env['ACP_FAKE_LOAD_AUTH'] = '1';
    for (let attempt = 0; attempt < 2; attempt += 1) {
      const { finished: failed } = await startTurn(client, threadId, 'second message', 20000);
      const failure = await failed;
      expect(failure.status).toBe('error');
      expect(failure.error).toContain('Authentication required');
      expect(failure.error).not.toContain('no longer has this conversation');
      const thread = await client.call('threads.get', { threadId });
      expect(thread.sessionId).toBe(kept);
      expect(thread.sessionGeneration ?? 0).toBe(0);
    }

    delete process.env['ACP_FAKE_LOAD_AUTH'];
    await runTurn(client, threadId, 'third message');
    expect(fakeLog()).toContain(`loaded:${kept}`);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(kept);
  });

  test('an internal error on load keeps the session once, and the same error twice in a row loses it', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'remember the word apricot');
    const kept = (await client.call('threads.get', { threadId })).sessionId ?? '';

    process.env['ACP_FAKE_LOAD_BROKEN'] = '1';
    const { finished: once } = await startTurn(client, threadId, 'second message', 20000);
    const first = await once;
    expect(first.status).toBe('error');
    expect(first.error).toContain('OpenCode service failure');
    expect(first.error).toContain('The session is kept');
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(kept);

    const { finished: twice } = await startTurn(client, threadId, 'third message', 20000);
    const second = await twice;
    // The second refusal loses the session, and the core runs the turn again
    // on a fresh one.
    expect(second.status).toBe('done');
    const replaced = await client.call('threads.get', { threadId });
    expect(replaced.sessionGeneration).toBe(1);
    expect(replaced.sessionId).toMatch(/^acp-fake-/);
    expect(replaced.sessionId).not.toBe(kept);
  });

  test('an internal error on load that a good load follows is forgotten', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'first');
    const kept = (await client.call('threads.get', { threadId })).sessionId ?? '';

    const refuse = async (): Promise<RpcEvents['turn.finished']> => {
      process.env['ACP_FAKE_LOAD_BROKEN'] = '1';
      const { finished } = await startTurn(client, threadId, 'refused', 20000);
      const done = await finished;
      delete process.env['ACP_FAKE_LOAD_BROKEN'];
      return done;
    };
    expect((await refuse()).error).toContain('The session is kept');
    await runTurn(client, threadId, 'loads again');
    // A transient failure, not the second of a pair: the session stays.
    expect((await refuse()).error).toContain('The session is kept');
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(kept);
  });

  test('an agent that exits during startup names its exit code and stderr: turn, probe and login', async () => {
    const client = await startCore();
    const { accountId, projectId } = await acpAccount(client);
    process.env['ACP_FAKE_EXIT_AT_START'] = '1';

    expect(await thrown(client.call('providers.probe', { providerId: 'acp-fake', accountId }))).toThrow(
      /exited with code 4: not signed in/,
    );

    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'acp-fake',
      accountId,
      title: 'exits',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    const finished = client.next('turn.finished', (turn) => turn.threadId === thread.id, 20000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    const failure = await finished;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('exited with code 4');
    expect(failure.error).toContain('not signed in');

    const lines: string[] = [];
    const login = runAcpLogin({
      methodId: 'none',
      executable: process.execPath,
      args: [FAKE_AGENT],
      cwd: harness?.dataDir ?? '.',
      env: { ...process.env },
      spawnChild: (cmd, args, opts) =>
        spawn(cmd, args, { cwd: opts?.cwd, env: opts?.env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true }),
      onLine: (line) => lines.push(line),
    });
    expect(await thrown(login.done)).toThrow(/exited with code 4 before it authenticated: not signed in/);
    login.kill();
    await login.exited;
  });

  test('a stderr line split across reads is one line: a big glog info line is no warning', async () => {
    const client = await startCore();
    const logs = collectLogs(client);
    const threadId = await acpThread(client);
    await runTurn(client, threadId, '[big-glog]the answer');
    expect(logs.filter((line) => line.startsWith('warn acp agent:'))).toEqual([]);
  });

  test('stderr lines come out whole, whatever the reads cut', async () => {
    const stream = new PassThrough();
    const lines: string[] = [];
    stderrLines(stream, (line) => lines.push(line), 16);
    const bytes = Buffer.from('I0925 first\r\nsecond héllo\n', 'utf8');
    const cut = bytes.indexOf(0xc3) + 1;
    stream.write(bytes.subarray(0, 4));
    stream.write(bytes.subarray(4, cut));
    stream.write(bytes.subarray(cut));
    // Past the cap: cut at 16 characters, the rest of the line dropped.
    stream.write(`${'z'.repeat(40)}\nlast`);
    stream.end();
    await new Promise<void>((resolve) => stream.once('end', resolve));
    expect(lines).toEqual(['I0925 first', 'second héllo', 'z'.repeat(16), 'last']);
  });

  test('a huge tool output and huge documents are cut before they are journalled', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, '[huge-tool]');

    const thread = await client.call('threads.get', { threadId });
    const tool = (thread.messages.at(-1)?.parts ?? []).find((part) => part.type === 'tool');
    expect(tool?.type).toBe('tool');
    if (tool?.type !== 'tool') return;
    expect(tool.output?.length ?? 0).toBeLessThanOrEqual(64 * 1024 + 100);
    expect(tool.output).toContain('[cut at 65536 characters]');
    const documents = tool.documents ?? [];
    expect(documents).toHaveLength(2);
    const note = documents[0];
    expect(note?.kind === 'markdown' ? note.text.length : 0).toBeLessThanOrEqual(64 * 1024 + 100);
    // A diff cut in half would read as a real change: it becomes a line saying so.
    expect(documents[1]).toMatchObject({ kind: 'markdown', title: '/work/src/app.ts' });
    expect(documents[1]?.kind === 'markdown' ? documents[1].text : '').toContain('too large');
  });

  test('a resumed session discovers the controls once, not on every cold turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-smart');
    const { forgetProbes } = await import('../src/drivers/index.ts');
    const created = (): number => fakeLog().split('\n').filter((line) => line.startsWith('new:')).length;

    await runTurn(client, threadId, 'first');
    forgetProbes();
    await runTurn(client, threadId, 'second');
    const afterDiscovery = created();
    await runTurn(client, threadId, 'third');
    expect(created()).toBe(afterDiscovery);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('loaded:'))).toHaveLength(2);

    // Forgotten probes are forgotten controls: the next resume looks again.
    forgetProbes();
    await runTurn(client, threadId, 'fourth');
    expect(created()).toBe(afterDiscovery + 1);
  });

  test('a refusal ends the turn on an error naming the stop reason', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[refuse]', 20000);

    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('the agent stopped: refusal');
  });

  const PNG =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

  test('an image attachment reaches the agent as an image content block', async () => {
    const { client, threadId } = await startThread();

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: PNG, name: 'pixel.png' }],
    });
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');

    expect(fakeLog()).toContain(`image image/png ${PNG.length}`);
  });

  test('an agent that never learned images refuses the turn before it sends anything', async () => {
    const client = await startCore();
    process.env['ACP_FAKE_NO_IMAGES'] = '1';
    const threadId = await acpThread(client);

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: PNG, name: 'pixel.png' }],
    });
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('Fake ACP agent takes no images');
    expect(fakeLog()).not.toContain('image image/png');
  });

  test('an agent that dies fails the turn with its exit code and stderr, and the next turn works', async () => {
    const { client, threadId } = await startThread();

    const { finished: crashed } = await startTurn(client, threadId, '[crash]', 20000);

    const failure = await crashed;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('exited with code 3');
    expect(failure.error).toContain('boom');

    const { finished: again } = await startTurn(client, threadId, 'still here', 20000);
    const done = await again;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  });

  test('a warm thread keeps one agent process for two turns, a cold one starts a second', async () => {
    const warmClient = await startCore({ warmProcessMinutes: 5 });
    const warmThread = await acpThread(warmClient);
    const warm = countProcesses(warmClient, warmThread);
    await runTurn(warmClient, warmThread, 'first');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    await runTurn(warmClient, warmThread, 'second');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    await harness?.stop();
    releaseHarness();

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await acpThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('a prompt the agent fails with only a generic message shows the reason it gave', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[internal]', 20000);
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('no available subscription for this model');
  });

  test('a tool result reads as text, whatever shape the agent wrapped it in', () => {
    expect(toolOutputText('plain')).toBe('plain');
    // Grok: the bytes of the output, plus the text it showed the model.
    expect(toolOutputText({ type: 'Bash', output: [...new TextEncoder().encode('héllo')] })).toBe('héllo');
    expect(toolOutputText({ type: 'Bash', output_for_prompt: 'shown' })).toBe('shown');
    // OpenCode: the text beside its metadata.
    expect(toolOutputText({ output: 'done', metadata: { exit: 0 } })).toBe('done');
    // Anything else stays readable JSON rather than vanishing.
    expect(toolOutputText({ other: 1 })).toContain('"other"');
  });

  test('an update with a missing or mistyped field is dropped, a bad optional field or list entry is left out', () => {
    const of = (update: unknown): unknown => sessionNotificationOf({ sessionId: 's', update })?.update ?? null;
    expect(sessionNotificationOf(null)).toBeNull();
    expect(sessionNotificationOf({ update: { sessionUpdate: 'plan', entries: [] } })).toBeNull();
    expect(of({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 7 } })).toBeNull();
    expect(of({ sessionUpdate: 'usage_update', used: '9', size: 10 })).toBeNull();
    expect(of({ sessionUpdate: 'tool_call', toolCallId: 't' })).toBeNull();
    expect(of({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'hi' } })).toEqual({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'hi' } });
    expect(of({
      sessionUpdate: 'tool_call_update', toolCallId: 't', title: 3, status: 'exploded',
      content: [{ type: 'diff', path: 'a', newText: 'b', oldText: 4 }, { type: 'diff', path: 'a' }, { type: 'content', content: { type: 'image', data: 'x' } }, 'junk'],
    })).toEqual({ sessionUpdate: 'tool_call_update', toolCallId: 't', title: undefined, name: undefined, status: undefined, content: [{ type: 'diff', path: 'a', newText: 'b', oldText: undefined }] });
    expect(of({ sessionUpdate: 'usage_update', used: 9, size: 10, cost: { amount: '1', currency: 'USD' } })).toEqual({ sessionUpdate: 'usage_update', used: 9, size: 10, cost: undefined });
    expect((of({
      sessionUpdate: 'config_option_update',
      configOptions: [
        { id: 'mode', name: 'Mode', type: 'select', category: 'mode', currentValue: 'a', options: [{ value: 'a', name: 'A' }] },
        { id: 'broken', name: 'Broken', type: 'select', currentValue: 'a', options: [{ value: 'a', name: 'A' }, { value: 2 }] },
      ],
    }) as { configOptions: { id: string }[] }).configOptions.map((option) => option.id)).toEqual(['mode']);
  });
});
