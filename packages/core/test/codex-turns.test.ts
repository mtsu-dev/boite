import { inspectJournal } from '../src/journal/integrity.ts';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import type { FileAttachment, MessagePart, RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { getDriver, probedModelsOf } from '../src/drivers/index.ts';
import { toolFreeInference } from '../src/drivers/tool-free.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { lastUserInput } from '../src/threads/inputs.ts';
import { readOnlyEnv } from '../src/drivers/codex/protocol.ts';
import { nativeScopeOf } from '../src/platform/scoped.ts';
import { memoryLimitOfJob, cpuRateOfGlobalJob } from '../src/platform/windows/jobs.ts';
import { startTurn, waitFor } from './harness.ts';
import { TITLE_RETRY } from '../src/threads/retitle.ts';
import { countLogLines, countProcesses, delayStderrAfterExit, expectBackgroundRecovery, expectLossAfterFinalResult, expectLossInNextPrompt } from './scripted-provider.ts';
import { thrown } from './settle.ts';
import { FAKE_SERVER, harness, holdLateUsage, holdUsageDrain, startCore, startThread, stopCore, fakeLog, threadConfigs, codexAccount, codexThread, keepTitle, countLines, runTurn, closeCodexCore } from './codex-fixture.ts';

afterEach(closeCodexCore);

// What a turn takes, streams, asks and ends with, its hooks, and native forks and rewinds.
test('native collaboration is journalled and appears in Team without using Boite delegation', async () => {
  const { client, threadId } = await startThread();
  const { finished } = await startTurn(client, threadId, '[agents]');
  expect((await finished).status).toBe('done');
  const thread = await client.call('threads.get', { threadId });
  expect(JSON.stringify(thread.messages)).not.toContain('Private child work');
  expect(JSON.stringify(thread.messages)).not.toContain('Private command output');
  expect(thread.messages.flatMap(m => m.parts).filter(p => p.type === 'tool' && p.name === 'Agent')).toHaveLength(4);
  const team = await client.call('delegation.get', { threadId });
  expect(team.agents).toHaveLength(0);
  expect(team.nativeAgents).toEqual([
    expect.objectContaining({ id: 'native-reviewer', task: 'Review parser boundaries', model: 'fake-smart', status: 'done', result: 'Parser checked' }),
    expect.objectContaining({ id: 'native-other', name: '/root/research', status: 'done' }),
  ]);
});

test('a crashed Codex app-server reports live exec handles and subagents while a descendant holds its pipes', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  const procs = harness!.core.procs;
  const spawn = procs.spawnChild.bind(procs);
  let release: (() => void) | undefined;
  const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
    const child = spawn(...args);
    if (!release) release = delayStderrAfterExit(child, 0, true);
    return child;
  });
  try {
    await expectBackgroundRecovery(client, threadId, ['watch the build', 'subagent: Review the async parser']);
  } finally {
    release?.();
    intercepted.mockRestore();
  }
});

test('a prompt sent while an idle Codex app-server drains its exit carries the work that exit lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  await expectLossInNextPrompt(harness!, client, threadId, ['watch the build', 'subagent: Review the async parser']);
});

test('a Codex app-server that exits before its final turn result is read still reports the work it lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await expectLossAfterFinalResult(harness!, client, threadId, ['watch the build', 'subagent: Review the async parser'], '"turn/completed"');
});

test('Send now during Codex startup stops the old turn and starts one new native turn before output', async () => {
  const { client, threadId } = await startThread();
  const startupGate = join(harness!.dataDir, 'codex-startup-ready');
  const outputGate = join(harness!.dataDir, 'codex-output-ready');
  process.env['CODEX_FAKE_STARTUP_GATE'] = startupGate;
  process.env['CODEX_FAKE_OUTPUT_GATE'] = outputGate;
  const turn = await client.call('turns.start', { threadId, prompt: '[slow] Keep working' });
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy='));
  expect(harness!.core.threads.progress.get(threadId)?.phase).toBe('starting');
  const stopping = spyOn(harness!.core.threads.runner.handles.get(threadId)!, 'stop');
  try {
    await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0, sendNow: true,
      value: { input: { text: 'still typing', attachments: [], paused: false,
        queued: [{ id: 'codex-startup-followup', text: 'also check the mochis', attachments: [] }] } } });
    await waitFor(() => stopping.mock.calls.length > 0);
    expect(fakeLog()).not.toContain('turn/start ');
  } finally {
    stopping.mockRestore();
    writeFileSync(startupGate, 'ready');
  }
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
  await waitFor(() => harness!.core.composer.storage.get('inputs', threadId).value?.input.queued.length === 0);
  await waitFor(() => fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).length === 1);
  expect(fakeLog()).not.toContain('turn/steer');
  const turns = harness!.core.journal.listTurns(threadId);
  expect(turns).toHaveLength(2);
  expect(turns[1]?.status).toBe('running');
  expect(harness!.core.journal.listMessages(threadId).filter(message => message.role === 'user').at(-1)).toMatchObject({ turnId: turns[1]!.id, parts: [{ type: 'text', text: 'also check the mochis' }] });
  expect(harness!.core.composer.storage.get('inputs', threadId).value?.input.text).toBe('still typing');
  expect(fakeLog()).not.toContain('waiting for interrupt');
  writeFileSync(outputGate, 'ready');
  await waitFor(() => harness!.core.journal.getTurn(turns[1]!.id)?.status === 'done');
  expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start '))).toHaveLength(1);
  expect(harness!.core.journal.listMessages(threadId).flatMap(message => message.parts).some(part => part.type === 'tool')).toBe(false);
});

test('coordination steers the current Codex turn without creating a user turn', async () => {
  const { client, threadId } = await startThread();
  await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  await waitFor(() => harness!.core.journal.listMessages(threadId).some(m => m.role === 'assistant'));
  expect(await harness!.core.threads.steer(threadId, 'Boite agent coordination. Wait for the VM.')).toBe(true);
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 Boite agent coordination');
  const turn = harness!.core.journal.listTurns(threadId)[0]!;
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'User correction [steer-delta]',
    attachments: [{ kind: 'image', mimeType: 'image/png', data: 'aGVsbG8=', name: 'sample.png' }], clientRequestId: 'codex_steer_01' })).toEqual({ accepted: true });
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 User correction');
  expect(fakeLog()).toContain('steer-images 1 data:image/png;base64,');
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
  expect(harness!.core.journal.listMessages(threadId).filter(m => m.role === 'user')).toHaveLength(2);
  expect(harness!.core.journal.listMessages(threadId).some(m => m.role === 'system')).toBe(true);
  const replied = () => harness!.core.journal.listMessages(threadId).findIndex(m => m.parts.some(part => part.type === 'text' && part.text.includes('Steer answered')));
  await waitFor(() => replied() >= 0);
  expect(replied()).toBeGreaterThan(harness!.core.journal.listMessages(threadId).findLastIndex(m => m.role === 'user'));
  await client.call('turns.stop', { threadId });
});

/** A short WAV header and silence: what the composer uploads for a recorded sound. */
const WAV = Buffer.concat([Buffer.from('RIFF\x24\x00\x00\x00WAVEfmt ', 'latin1'), Buffer.alloc(28)]).toString('base64');

/** A thread on `model`, after the probe that lists the server's models, as the picker does. */
async function hearingThread(model: string): Promise<{ client: CoreClient; threadId: string }> {
  process.env['CODEX_FAKE_MODALITIES'] = JSON.stringify({ 'fake-smart': ['text', 'image', 'audio'] });
  const client = await startCore();
  const { projectId, accountId } = await codexAccount(client);
  const probed = await client.call('providers.probe', { providerId: 'codex-fake', accountId });
  expect(probed.models.find(entry => entry.id === 'fake-smart')?.media).toEqual(['audio']);
  expect(probed.models.find(entry => entry.id === 'fake-fast')?.media).toBeUndefined();
  const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'codex sound', model });
  await keepTitle(client, thread.id);
  await client.call('threads.subscribe', { threadId: thread.id });
  return { client, threadId: thread.id };
}

async function soundTurn(client: CoreClient, threadId: string, prompt: string, sound: FileAttachment): Promise<string> {
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
  await client.call('turns.start', { threadId, prompt, attachments: [sound] });
  return (await finished).status;
}

function localAudioPaths(): string[] {
  return fakeLog().split('\n').filter(line => line.startsWith('localAudio ')).map(line => line.slice('localAudio '.length));
}

test('a sound goes to a Codex model that hears it as localAudio, beside its file line; a model that does not gets the file only', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  const { providerId, accountId } = harness!.core.threads.require(threadId);
  expect((await client.call('drafts.media', { providerId, accountId, model: 'fake-smart' })).audio).toContain('webm');
  expect(await client.call('drafts.media', { providerId, accountId, model: 'fake-fast' })).toEqual({});
  const sound = { kind: 'file' as const, mimeType: 'audio/wav', name: 'note.wav', data: WAV };
  expect(await soundTurn(client, threadId, 'what do you hear', sound)).toBe('done');
  const [path] = localAudioPaths();
  expect(localAudioPaths()).toHaveLength(1);
  expect(readFileSync(path!).toString('base64')).toBe(WAV);
  const prompt = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').flatMap(m => m.parts)
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(prompt).toContain(JSON.stringify({ name: 'note.wav', path, mimeType: 'audio/wav', bytes: Buffer.from(WAV, 'base64').length, sentAs: 'audio' }));

  // The same sound to a model whose catalog lists no audio: a file line only, which any model reads with its tools.
  await client.call('threads.update', { threadId, model: 'fake-fast' });
  expect(await soundTurn(client, threadId, 'and now', sound)).toBe('done');
  expect(localAudioPaths()).toHaveLength(1);
  const after = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').at(-1)!.parts
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(after).toContain('"name":"note.wav"');
  expect(after).not.toContain('sentAs');
});

test('a sound sent while a Codex turn runs steers it as localAudio when the model hears it', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  await client.call('turns.start', { threadId, prompt: '[slow] Listen for the cue' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  const turn = harness!.core.journal.listTurns(threadId)[0]!;
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'This is the cue',
    attachments: [{ kind: 'file', mimeType: 'audio/wav', data: WAV, name: 'cue.wav' }], clientRequestId: 'codex_steer_sound' })).toEqual({ accepted: true });
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 This is the cue');
  const [path] = localAudioPaths();
  expect(localAudioPaths()).toHaveLength(1);
  expect(readFileSync(path!).toString('base64')).toBe(WAV);
  await client.call('turns.stop', { threadId });
});

test('a voice note sent alone after a stopped Codex turn still reaches the model as the request', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  await client.call('turns.start', { threadId, prompt: '[slow] Keep listening' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  // Wait for the stopped turn's own event: the journal records it first, and soundTurn would take that late event for the note's.
  const stopped = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
  await client.call('turns.stop', { threadId });
  expect((await stopped).status).toBe('stopped');
  expect(await soundTurn(client, threadId, '', { kind: 'file', mimeType: 'audio/wav', name: 'note.wav', data: WAV })).toBe('done');
  expect(localAudioPaths()).toHaveLength(1);
  const echoed = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').at(-1)!.parts
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(echoed).toContain('Keep listening');
  expect(echoed).toContain("The user's message is the attached voice note, sent without text.");
  // The thread shows what was sent: a note, no text.
  const sent = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'user').at(-1)!;
  expect(sent.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('')).toBe('');
});

test('a voice note sent alone after a thread move stays the request after the move note', async () => {
  const { threadId } = await hearingThread('fake-smart');
  harness!.core.journal.putMessage({ id: 'msg_moved_note', threadId, turnId: 'turn-moved', role: 'user', state: 'complete', createdAt: Date.now(), parts: [
    { type: 'text', text: '', moved: { note: '[Moved to /tmp/elsewhere]\n' } } as MessagePart,
    { type: 'file', name: 'note.wav', mimeType: 'audio/wav', data: WAV },
  ] });
  expect(lastUserInput(harness!.core, threadId, 'turn-moved', { audio: ['wav'] }).prompt)
    .toBe("[Moved to /tmp/elsewhere]\nThe user's message is the attached voice note, sent without text. Listen to it, then answer what it says as their request, in the language they speak.");
  // A model that does not hear it: the move note alone, the file line follows as before.
  expect(lastUserInput(harness!.core, threadId, 'turn-moved').prompt).toBe('[Moved to /tmp/elsewhere]\n');
});

test('permission changes restart the active native turn immediately inside the same Boite turn', async () => {
  const { client, threadId } = await startThread(undefined, 'bypassPermissions');
  const turn = await client.call('turns.start', { threadId, prompt: '[slow] Keep working' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  await client.call('threads.update', { threadId, permissionMode: 'yolo' });
  await waitFor(() => fakeLog().split('waiting for interrupt').length === 3);
  expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  await client.call('threads.update', { threadId, permissionMode: 'default' });
  await waitFor(() => /thread\/resume .* approvalPolicy=on-request sandbox=workspace-write/.test(fakeLog()));
  await waitFor(() => fakeLog().split('waiting for interrupt').length === 4);
  const snapshot = await client.call('threads.get', { threadId });
  expect(snapshot.turns).toHaveLength(1);
  expect(snapshot.turns[0]).toMatchObject({ id: turn.id, status: 'running' });
  expect(snapshot.messages.filter(message => message.role === 'user')).toHaveLength(1);
  const finished = client.next('turn.finished', ended => ended.threadId === threadId);
  await client.call('turns.stop', { threadId });
  expect((await finished).status).toBe('stopped');
});

test.each([false, true])('a permission change during Codex startup sends the prompt only under the new mode (lost=%s)', async lost => {
  process.env['CODEX_FAKE_SLOW_START'] = '300';
  if (lost) process.env['CODEX_FAKE_LOST'] = '1';
  const { client, threadId } = await startThread(undefined, 'bypassPermissions');
  const { finished } = await startTurn(client, threadId, 'Keep working');
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy=never sandbox=danger-full-access'));
  await client.call('threads.update', { threadId, permissionMode: 'default' });
  expect((await finished).status).toBe('done');
  expect(fakeLog()).toMatch(/thread\/resume .* approvalPolicy=on-request sandbox=workspace-write/);
  if (lost) expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write');
  expect(fakeLog().split('turn/start model=').length - 1).toBe(1);
});

test('Codex reasoning without summaries remains visible through tool completion and reconnect without creating text', async () => {
  const client = await startCore(), threadId = await codexThread(client);
  const thinking = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'thinking');
  await client.call('turns.start', { threadId, prompt: '[silent-reasoning]' });
  expect((await thinking).progress?.at).toEqual(expect.any(Number));
  await waitFor(() => fakeLog().includes('silent tool complete'));
  const reopened = await harness!.connect();
  await reopened.call('threads.subscribe', { threadId });
  const snapshot = await reopened.call('threads.get', { threadId });
  expect(snapshot.progress?.phase).toBe('waiting');
  const parts = snapshot.messages.filter(message => message.role === 'assistant').flatMap(message => message.parts);
  expect(parts.filter(part => part.type === 'text')).toEqual([{ type: 'text', text: 'Message already stored.', complete: true }]);
  expect(parts.filter(part => part.type === 'thinking')).toEqual([]);
  expect(parts.filter(part => part.type === 'tool')).toHaveLength(1);
  expect(parts.find(part => part.type === 'tool')).toMatchObject({ status: 'done', output: 'Filesystem copied' });
  expect(JSON.stringify(snapshot)).not.toContain('opaque-do-not-render');
  const at = snapshot.progress!.at;
  await Bun.sleep(1100);
  const afterSignal = await reopened.call('threads.get', { threadId });
  expect(afterSignal.progress?.at).toBe(at);
  expect(afterSignal.progress?.providerAt).toBeGreaterThan(snapshot.progress!.providerAt!);
  expect(afterSignal.messages).toEqual(snapshot.messages);
  await client.call('turns.stop', { threadId });
});

describe('codex driver', () => {
  test('a plain prompt streams back as one text part, and the codex thread id is kept', async () => {
    const { client, threadId } = await startThread(undefined, undefined, 'high');

    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const prompt = 'the fake codex server echoes this back';
    const { finished } = await startTurn(client, threadId, prompt, 20000);

    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
    expect(deltas.length).toBeGreaterThan(0);
    expect(deltas.join('')).toBe(prompt);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toMatch(/^codex-fake-/);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);
    // The thread's model and effort ride on `turn/start`.
    expect(fakeLog()).toContain('turn/start model=fake-codex effort=high');
    // The client says hello the way the protocol asks, request then notification.
    expect(fakeLog()).toContain('initialize\n');
    expect(fakeLog()).toContain('initialized\n');
  });

  test('an image attachment rides turn/start as a data url', async () => {
    const { client, threadId } = await startThread();

    const PNG =
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: PNG, name: 'pixel.png' }],
    });
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');

    expect(fakeLog()).toContain(`image data:image/png;base64,${PNG}`);
  });

  test('a reasoning delta becomes a thinking part ahead of the answer', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[thought]the answer', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test.each([['command', 'done', 0], ['command-failed', 'error', 128]] as const)('a %s item preserves its status and exit code in live and saved parts', async (directive, status, exitCode) => {
    const { client, threadId } = await startThread();

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, `[${directive}]`, 20000);
    expect((await finished).status).toBe('done');

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ name: 'Bash', status: 'running', output: null });
    expect(tools[0]).toMatchObject({ input: { command: 'echo hello' } });
    expect(tools[1]).toMatchObject({ name: 'Bash', status, output: 'ok', exitCode });
    const saved = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    expect(saved.find(part => part.type === 'tool')).toMatchObject({ status, exitCode });
  });

  test.each([
    ['[approve]', 'allowed'], ['[elicit]', 'elicit accept'], ['[permissions]', 'permissions granted'],
  ])('YOLO accepts %s without a permission card and keeps native hooks', async (prompt, expected) => {
    const { client, threadId } = await startThread(undefined, 'yolo');
    const requested: string[] = [];
    client.on('permission.requested', request => {
      requested.push(request.id);
      void client.call('permissions.answer', { requestId: request.id, decision: 'deny' });
    });
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    expect((await finished).status).toBe('done');
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    expect(parts.filter(part => part.type === 'text').map(part => part.text).join('')).toContain(expected);
    expect(parts.filter(part => part.type === 'permission')).toEqual([]);
    expect(requested).toEqual([]);
    expect(fakeLog()).toContain('approvalPolicy=never sandbox=danger-full-access');
    expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  });

  test('leaving YOLO restarts Codex and restores approval cards, hooks on in both', async () => {
    const { client, threadId } = await startThread(undefined, 'yolo');
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '[approve]', 20000);
    expect((await finished).status).toBe('done');
    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    expect((await answerApproval(client, threadId, 'deny')).text).toBe('denied');
    expect(countLines('initialize')).toBe(2);
    const processes = (await client.call('trace.get', { threadId }))
      .filter(process => process.commandLine?.includes(FAKE_SERVER)).sort((a, b) => a.startedAt - b.startedAt);
    expect(processes).toHaveLength(2);
    // An ordinary conversation leaves Codex's deprecated `--config` alone: its settings go with the thread.
    for (const process of processes) expect(process.commandLine).not.toContain('--config');
    expect(threadConfigs()).toHaveLength(2);
    for (const config of threadConfigs()) {
      expect(config).not.toHaveProperty(['features.hooks']);
      // Codex's own subagents stay off in every mode: subagents are Boite conversations.
      expect(config).toMatchObject({ 'agents.enabled': false, 'features.multi_agent': false, 'features.multi_agent_v2': false });
    }
  });

  test('an approval is asked, answered, and the decision reaches the agent', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerApproval(client, threadId, 'allow');
    expect(allowed.status).toBe('done');
    expect(allowed.text).toBe('allowed');
    expect(allowed.permission).toMatchObject({ type: 'permission', toolName: 'Bash', decision: 'allow' });
    expect(allowed.tool).toMatchObject({ name: 'Bash', status: 'done' });

    const denied = await answerApproval(client, threadId, 'deny');
    expect(denied.status).toBe('done');
    expect(denied.text).toBe('denied');
    expect(denied.permission).toMatchObject({ type: 'permission', toolName: 'Bash', decision: 'deny' });
    expect(denied.tool).toMatchObject({ name: 'Bash', status: 'denied' });
  });

  test.each(['default', 'acceptEdits'] as const)('in %s, every approval request reaches the user, on a new Codex thread and a resumed one', async mode => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, mode);
    const cards: string[] = [];
    client.on('permission.requested', request => {
      cards.push(request.id);
      void client.call('permissions.answer', { requestId: request.id, decision: 'allow' });
    });
    for (const open of ['thread/start', 'thread/resume']) {
      cards.length = 0;
      await runTurn(client, threadId, '[approve] [permissions] [elicit]');
      expect(fakeLog()).toContain(`${open} `);
      expect(cards).toHaveLength(3);
    }
    expect(fakeLog()).not.toContain('auto_review');
  });

  async function answerApproval(
    client: CoreClient,
    threadId: string,
    decision: 'allow' | 'deny',
  ): Promise<{ status: string; text: string; permission: MessagePart | undefined; tool: MessagePart | undefined }> {
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[approve]', 20000);

    const request = await requested;
    expect(request.toolName).toBe('Bash');
    expect(request.input).toMatchObject({ command: 'echo hello' });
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
      tool: parts.find((part) => part.type === 'tool'),
    };
  }

  /** Starts a turn on `prompt`, answers its one permission card, and returns what the agent said. */
  async function answerCard(
    client: CoreClient,
    threadId: string,
    prompt: string,
    decision: 'allow' | 'deny',
  ): Promise<{ request: RpcEvents['permission.requested']; text: string; permission: MessagePart | undefined }> {
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    const request = await requested;
    await client.call('permissions.answer', { requestId: request.id, decision });
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    return { request, text: text?.type === 'text' ? text.text : '', permission: parts.find((part) => part.type === 'permission') };
  }

  test('an MCP tool approval elicited by a server is a permission card, answered accept or decline', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerCard(client, threadId, '[elicit]', 'allow');
    expect(allowed.request.toolName).toBe('mcp:fake-mcp');
    expect(allowed.request.input).toMatchObject({ message: 'Allow the fake tool to run?', tool_title: 'Fake tool', tool_params: { path: 'a.txt' } });
    expect(allowed.text).toBe('elicit accept');
    expect(allowed.permission).toMatchObject({ type: 'permission', toolName: 'mcp:fake-mcp', decision: 'allow' });

    const denied = await answerCard(client, threadId, '[elicit]', 'deny');
    expect(denied.text).toBe('elicit decline');
    expect(denied.permission).toMatchObject({ type: 'permission', toolName: 'mcp:fake-mcp', decision: 'deny' });
    expect(fakeLog()).toContain('elicit {"action":"accept","content":{}}');
    expect(fakeLog()).toContain('elicit {"action":"decline"}');
  });

  test('a stop during a pending elicitation cancels it', async () => {
    const { client, threadId } = await startThread();
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[elicit][slow]', 20000);
    await requested;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    await waitFor(() => fakeLog().includes('elicit {"action":"cancel"}'), 3000);
  });

  test('an elicitation boite cannot show is declined without a card', async () => {
    const { client, threadId } = await startThread();
    let cards = 0;
    client.on('permission.requested', (request) => {
      if (request.threadId === threadId) cards += 1;
    });
    const { finished } = await startTurn(client, threadId, '[elicit-url]', 20000);
    const done = await finished;
    expect(done.status).toBe('done');
    expect(cards).toBe(0);
    expect(fakeLog()).toContain('elicit-url {"action":"decline"}');
  });

  test('a permissions request is a card, granted for the turn or refused', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerCard(client, threadId, '[permissions]', 'allow');
    expect(allowed.request.input).toMatchObject({ permissions: { network: { enabled: true } } });
    expect(allowed.request.description).toBe('the fake wants the network');
    expect(allowed.text).toBe('permissions granted');

    const denied = await answerCard(client, threadId, '[permissions]', 'deny');
    expect(denied.text).toBe('permissions refused');
    expect(fakeLog()).toContain('permissions {"permissions":{"network":{"enabled":true},"fileSystem":null},"scope":"turn"}');
    expect(fakeLog()).toContain('permissions {"permissions":{}}');
  });

  test('currentTime/read is answered in whole Unix seconds', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[time]', 20000);
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: 'time ok' }]);
  });

  test('reasoning summary sections are kept apart, the deltas of one section are not', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[summary][thought]the answer', 20000);
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it\n\n**Reading** the file\n\n**Editing** it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test('context reported after completion is retained, including a missing total', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    holdUsageDrain();
    const sendUsage = holdLateUsage();
    const { finished } = await startTurn(client, threadId, '[late-context]', 20000);
    await finished;
    sendUsage();
    await waitFor(() => harness?.core.journal.getThread(threadId)?.context?.tokens === 90);
    const thread = await client.call('threads.get', {threadId});
    expect(thread.context?.window).toBe(200000);
    expect(thread.context?.breakdown).toEqual({input:60,cache:20,output:10});
    expect(thread.turns.at(-1)?.usage).toMatchObject({inputTokens:60,cacheReadTokens:20,outputTokens:10});
  });

  test('a cold Codex turn keeps a second usage snapshot after completion', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    holdUsageDrain();
    const sendUsage = holdLateUsage();
    const { finished } = await startTurn(client, threadId, '[partial-usage]', 20000);
    const ended = await finished;
    expect(ended.usage).toMatchObject({ inputTokens: 10, outputTokens: 2 });
    sendUsage();
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 12);
    expect(harness!.core.journal.getTurn(ended.id)?.usage).toMatchObject({ inputTokens: 70, cacheReadTokens: 20, outputTokens: 12 });
  });

  test('a stopped Codex turn keeps usage sent after the interrupt completes', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const sendUsage = holdLateUsage();
    const { finished } = await startTurn(client, threadId, '[slow-usage]', 20000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    await client.call('turns.stop', { threadId });
    const ended = await finished;
    expect(ended.status).toBe('stopped');
    expect(ended.usage).toBeNull();
    sendUsage();
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 10);
    expect(harness!.core.journal.getTurn(ended.id)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
  });

  test('late usage from an older turn uses the journal without changing the current turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const sendUsage = holdLateUsage();
    const { finished: firstFinished } = await startTurn(client, threadId, '[late-context]', 20000);
    const first = await firstFinished;
    for (let i = 0; i < 16; i += 1) {
      const { finished } = await startTurn(client, threadId, `Intervening prompt ${i}`);
      expect((await finished).status).toBe('done');
    }
    const rows = () => harness!.core.journal.db.query(`SELECT count(*) AS total FROM settings WHERE key >= 'native-late-usage:' AND key < 'native-late-usage;'`).get() as { total: number };
    expect(rows().total).toBe(17);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    sendUsage();
    await waitFor(() => harness!.core.threads.get(threadId).context?.tokens === 90);
    await client.call('turns.stop', { threadId });
    expect((await finished).usage).toBeNull();
    expect(harness!.core.journal.getTurn(first.id)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
    await waitFor(() => rows().total === 0);
  }, 20_000);

  test('late usage invalidates an already finished workflow', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const sendUsage = holdLateUsage();
    holdUsageDrain();
    const run = await client.call('workflows.start', { threadId, requestId: 'late-usage', plan: {
      name: 'Late usage', steps: [{ id: 'measure', model: 'codex-fake/fake-codex', task: '[late-context]' }],
    } });
    const { core } = harness!;
    const snapshot = () => core.workflows.get(threadId, run.id);
    const measurements: number[] = [];
    // The retired process drains usage for a while only. Release the fake server
    // on the committed completion, before a slow client can miss that window.
    core.bus.onCommitted((name, payload) => {
      if (name !== 'workflows.changed') return;
      const change = payload as RpcEvents['workflows.changed'];
      if (change.runId !== run.id || change.threadId !== threadId) return;
      const view = snapshot();
      if (view.status !== 'done') return;
      const childId = view.nodes[0]!.instances[0]!.threadId!;
      if (!core.journal.getThread(childId)?.archived) return;
      measurements.push(view.usage?.outputTokens ?? 0);
      if (measurements.length === 1) sendUsage();
    });
    let clientUsage: number | undefined;
    const off = client.on('workflows.changed', change => {
      if (change.runId === run.id && change.threadId === threadId) clientUsage = snapshot().usage?.outputTokens;
    });
    await waitFor(() => ['done', 'failed', 'stopped'].includes(snapshot().status));
    expect(snapshot()).toMatchObject({ status: 'done' });
    expect(measurements[0]).toBe(0);
    const childId = snapshot().nodes[0]!.instances[0]!.threadId!;
    expect(core.journal.getThread(childId)?.archived).toBe(true);
    await waitFor(() => core.journal.getThread(childId)?.context?.tokens === 90);
    expect(core.journal.listTurns(childId).at(-1)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10, buckets: 1 });
    await waitFor(() => measurements.includes(10) && clientUsage === 10);
    off();
    expect(snapshot().nodes[0]?.instances[0]?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
  }, 10000);

  test('the turn usage sums every model request of the turn once, with no price, and keeps its input apart from the cache', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[usage]', 20000);

    const done = await finished;
    expect(done.status).toBe('done');
    // Two requests (8 + 20 input, 2 + 15 cached, 1 written, 4 + 6 output),
    // neither the thread's earlier history nor the repeated update. Codex's
    // input holds both cache counts; the turn keeps only the uncached part,
    // so the four buckets add up to what the model processed once.
    expect(done.usage).toEqual({
      inputTokens: 10,
      outputTokens: 10,
      cacheReadTokens: 17,
      cacheWriteTokens: 1,
      buckets: 1,
      costUsdEquivalent: null,
    });
    // The usage page reads the turn as it was stored.
    const history = await client.call('usage.history', { edges: [0, Date.now() + 60_000] });
    expect(history.rows.map((row) => row.usage.inputTokens)).toEqual([10]);
  });

  test('stopping a turn interrupts it and the agent process is gone', async () => {
    const { client, threadId } = await startThread();

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await started;
    // A turn under way: a stop during the start sends no prompt at all (below).
    await waitFor(() => fakeLog().includes('waiting for interrupt'));

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await exited;

    expect(fakeLog()).toContain('turn/interrupt codex-fake-turn-1');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    const trace = await client.call('trace.get', { threadId });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
  });

  test('a stop the agent never acts on ends the turn stopped after the grace, and the thread goes on', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_DEAF'] = '1';

    const { finished } = await startTurn(client, threadId, '[slow]', 15000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    const stoppedAt = Date.now();
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    // The grace, then the process: never the whole scheduler drain.
    expect(Date.now() - stoppedAt).toBeLessThan(4500);
    expect(fakeLog()).toContain('turn/interrupt codex-fake-turn-1');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    expect((await client.call('threads.get', { threadId })).status).toBe('idle');

    delete process.env['CODEX_FAKE_DEAF'];
    await runTurn(client, threadId, 'still here');
  });

  test('core shutdown during an accepted turn Codex never completes ends it once, before the journal closes', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_DEAF'] = '1';
    const finished: { status: string; error: string | null }[] = [];
    const logs: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name === 'core.log') logs.push((payload as RpcEvents['core.log']).message);
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) finished.push({ status: turn.status, error: turn.error });
    });
    await client.call('turns.start', { threadId, prompt: '[slow]' });
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    const stoppingAt = Date.now();
    // A drain shorter than the stop grace: the driver shutdown is what closes Codex.
    void harness!.core.drain(200);
    await stopCore();
    const stoppedIn = Date.now() - stoppingAt;
    await new Promise((resolve) => setTimeout(resolve, 3_500));
    // The drain stops the turn, Codex ignores the interrupt, and closing the
    // session ends it at once: never the stop grace after the journal closed.
    expect(finished).toEqual([{ status: 'stopped', error: null }]);
    expect(stoppedIn).toBeLessThan(2_500);
    expect(logs.filter((line) => /closed database|database is closed/i.test(line))).toEqual([]);
  }, 20000);

  test('a stop that lands while the thread opens sends no prompt', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_SLOW_START'] = '800';

    const { finished } = await startTurn(client, threadId, 'expensive prompt', 15000);
    await waitFor(() => fakeLog().includes('thread/start'));
    if (process.platform === 'win32') {
      expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, threadId))?.priority).toBe(0x20);
      expect(cpuRateOfGlobalJob()).toEqual({ flags: 5, rate: 7500 });
    }
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    expect(fakeLog()).not.toContain('turn/start');
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, threadId))?.priority).toBe(0x4000);
    // The thread the agent opened is kept for the next turn.
    expect((await client.call('threads.get', { threadId })).sessionId).not.toBeNull();
  });

  test('a server that dies fails the turn with its exit code and stderr, and the next turn works', async () => {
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

  test('a free-form question draws a card, and the answer reaches the agent', async () => {
    const { client, threadId } = await startThread();
    await client.call('threads.subscribe', { threadId });

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[input]', 20000);

    const question = await asked;
    expect(question.text).toBe('Pick: which one?');
    expect(question.options).toEqual([
      { id: 'red', label: 'Red' },
      { id: 'blue', label: 'Blue' },
    ]);
    // `isOther` is the server saying the user may write their own answer.
    expect(question.allowText).toBe(true);
    expect(question.multiple).toBe(false);
    expect(await client.call('questions.list', { threadId })).toHaveLength(1);

    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: ['blue'] });

    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    expect(parts.find((part) => part.type === 'question')).toMatchObject({
      type: 'question',
      questionId: question.id,
      answer: { optionIds: ['blue'] },
    });
    // What the fake server received: the label of what the user picked.
    const text = parts.find((part) => part.type === 'text');
    expect(text?.type === 'text' ? text.text : '').toBe('input answered Blue');
    expect(await client.call('questions.list', {})).toEqual([]);
  });

  test('a warm thread keeps one agent process for two turns, a cold one starts a second', async () => {
    const warmClient = await startCore({ warmProcessMinutes: 5 });
    const warmThread = await codexThread(warmClient);
    const warm = countProcesses(warmClient, warmThread);
    await runTurn(warmClient, warmThread, 'first');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, warmThread))?.priority).toBe(0x4000);
    await runTurn(warmClient, warmThread, 'second');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, warmThread))?.priority).toBe(0x4000);
    // One process, so one `initialize` and one `thread/start` for the two turns.
    expect(countLines('initialize')).toBe(1);
    await stopCore();

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await codexThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('a model and an effort changed on a warm thread ride the next turn/start', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await codexAccount(client);
    // The picker's probe first: `fake-smart` is the server's model, not the
    // descriptor's, so nothing may put it on a thread before the agent listed it.
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'codex switch',
      model: 'fake-codex',
      effort: 'low',
    });
    await keepTitle(client, thread.id);
    await client.call('threads.subscribe', { threadId: thread.id });
    const counted = countProcesses(client, thread.id);

    await runTurn(client, thread.id, 'first');
    expect(countLines('turn/start model=fake-codex effort=low')).toBe(1);

    await client.call('threads.update', { threadId: thread.id, model: 'fake-smart', effort: 'high' });
    await runTurn(client, thread.id, 'second');

    // Neither is in the session key: the same app-server took the new pair on
    // the turn itself, and its thread was neither restarted nor resumed.
    expect(countLines('turn/start model=fake-smart effort=high')).toBe(1);
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
    expect(fakeLog()).not.toContain('thread/resume');
  });

  test.each([false, true])('an effort and a speed changed during a turn reach that turn (server without the request: %s)', async (old) => {
    if (old) process.env['CODEX_FAKE_NO_LIVE_SETTINGS'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'codex live', model: 'fake-smart', effort: 'low' });
    await keepTitle(client, thread.id);
    await client.call('threads.subscribe', { threadId: thread.id });
    const counted = countProcesses(client, thread.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[slow] Deploy' });
    await waitFor(() => fakeLog().includes('waiting for interrupt'));

    // The core sends the difference between the turn and the latest selection, so
    // changes made while one is still on its way to the app-server merge: a fast
    // tier and its removal cancel out. Each one has to reach the server before the
    // next is made, or a slow runner's round trip sends two requests instead of four.
    const settingsSent = (): number => fakeLog().split('\n').filter(line => line.startsWith('turn/settings/update')).length;
    const reached = async (count: number): Promise<void> => {
      if (!old) await waitFor(() => settingsSent() === count);
    };
    await client.call('threads.update', { threadId: thread.id, effort: 'high' });
    await reached(1);
    await client.call('threads.update', { threadId: thread.id, speed: 'fast' });
    await reached(2);
    await client.call('threads.update', { threadId: thread.id, speed: null });
    await reached(3);
    await client.call('threads.update', { threadId: thread.id, effort: 'medium' });
    if (old) {
      // One refusal tells this app-server has no such request; nothing else is sent to it.
      await waitFor(() => harness!.core.threads.runner.handles.has(thread.id));
      await client.call('turns.stop', { threadId: thread.id });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
      expect(fakeLog()).not.toContain('turn/settings/update');
      expect(harness!.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'low', speed: null });
    } else {
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'medium');
      expect(fakeLog().split('\n').filter(line => line.startsWith('turn/settings/update'))).toEqual([
        'turn/settings/update codex-fake-turn-1 effort=high serviceTier=-',
        'turn/settings/update codex-fake-turn-1 effort=- serviceTier=fast',
        'turn/settings/update codex-fake-turn-1 effort=- serviceTier=null',
        'turn/settings/update codex-fake-turn-1 effort=medium serviceTier=-',
      ]);
      expect(harness!.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'medium', speed: null });
      await client.call('turns.stop', { threadId: thread.id });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
    }
    // Never a restart, and never a turn/interrupt before the user's own stop.
    expect(counted.started).toHaveLength(1);
    expect(countLines('turn/start model=fake-smart effort=low')).toBe(1);
    expect(harness!.core.threads.require(thread.id)).toMatchObject({ effort: 'medium', speed: null });
  });

  test('a dropped session is resumed on the codex thread id the first turn minted', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    // The process went with the turn, so the second one resumes on a new one.
    await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`thread/resume ${sessionId} `));
    expect(countLines('initialize')).toBe(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);

    // One startup fails before a third prompt resumes the same native thread.
    process.env['CODEX_FAKE_INIT_FAILURES'] = '3';
    await runTurn(client, threadId, 'third');
    expect(countLines('initialize')).toBe(4);
    expect(countLines('turn/start model=fake-codex effort=')).toBe(3);
    expect(fakeLog().split('\n').filter(line => line.startsWith(`thread/resume ${sessionId} `))).toHaveLength(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
  });

  test('a moved thread resumes its codex session in the new folder, told where it went', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    const path = join(harness!.dataDir, 'elsewhere');
    mkdirSync(path, { recursive: true });
    const target = await client.call('projects.add', { path, name: 'elsewhere' });
    const moved = await client.call('threads.move', { threadId, projectId: target.id });
    expect(moved).toMatchObject({ cwd: path, sessionId });

    await runTurn(client, threadId, 'second');
    // The warm process was started in the old folder: a new one resumes the same thread with the new cwd.
    await waitFor(() => fakeLog().includes(`thread/resume ${sessionId} `));
    expect(fakeLog()).toContain(`cwd=${path}`);
    expect(countLines('initialize')).toBe(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
    const prompt = harness!.core.threads.get(threadId).messages.filter((message) => message.role === 'user').at(-1)?.parts[0];
    expect(prompt?.type === 'text' ? prompt.moved?.to.cwd : null).toBe(path);
  });

  test('a thread whose rollout is gone starts over with the history instead of failing for good', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'remember the word pelican');
    const lost = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(lost).not.toBe('');

    process.env['CODEX_FAKE_LOST'] = '1';
    await runTurn(client, threadId, 'which word?');
    expect(fakeLog()).toContain(`thread/resume ${lost} `);
    // Resume refused, then one fresh start in the same turn.
    expect(countLines('initialize')).toBe(3);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('thread/start'))).toHaveLength(2);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).not.toBe(lost);
    expect(thread.sessionId).not.toBeNull();
    expect(thread.sessionGeneration).toBe(1);
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    // The fake echoes its prompt: the fresh thread was told what the lost one knew.
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    expect(answer?.type === 'text' ? answer.text : '').toContain('remember the word pelican');
  });

  test('a thread archived in the Codex app is unarchived and resumed with its history instead of failing', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    process.env['CODEX_FAKE_ARCHIVED'] = '1';
    await runTurn(client, threadId, 'second');
    const lines = fakeLog().split('\n');
    // Refused, unarchived, then resumed on the same native thread, never started over.
    const resumed = lines.flatMap((line, at) => line.startsWith(`thread/resume ${sessionId} `) ? [at] : []);
    const unarchived = lines.indexOf(`thread/unarchive ${sessionId}`);
    expect(resumed).toHaveLength(2);
    expect(unarchived).toBeGreaterThan(resumed[0]!);
    expect(unarchived).toBeLessThan(resumed[1]!);
    expect(lines.filter(line => line.startsWith('thread/start'))).toHaveLength(1);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe(sessionId);
    expect(thread.sessionGeneration ?? 0).toBe(0);
  });

  test('a stop that lands while a lost thread resumes ends the turn stopped and starts nothing fresh', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'remember the word pelican');
    const lost = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(lost).not.toBe('');

    process.env['CODEX_FAKE_LOST'] = '1';
    process.env['CODEX_FAKE_SLOW_START'] = '800';
    const { finished } = await startTurn(client, threadId, 'expensive prompt', 15000);
    await waitFor(() => fakeLog().includes(`thread/resume ${lost} `));
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    // The resume was refused and nothing followed it: no fresh process, thread or prompt.
    const log = fakeLog();
    const afterResume = log.slice(log.indexOf('thread/resume'));
    expect(afterResume).not.toContain('initialize');
    expect(afterResume).not.toContain('thread/start');
    expect(afterResume).not.toContain('turn/start');
    const stopped = await client.call('threads.get', { threadId });
    expect(stopped.messages.flatMap((message) => message.parts).some((part) => part.type === 'error')).toBe(false);
    // The lost id goes all the same: the next prompt opens a fresh thread with the history.
    expect(stopped.sessionId).toBeNull();
    expect(stopped.sessionGeneration).toBe(1);

    delete process.env['CODEX_FAKE_SLOW_START'];
    await runTurn(client, threadId, 'which word?');
    expect(countLines('initialize')).toBe(3);
    const thread = await client.call('threads.get', { threadId });
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    expect(answer?.type === 'text' ? answer.text : '').toContain('remember the word pelican');
  });

  test('the permission mode becomes the approval policy and the sandbox codex takes', async () => {
    const planning = await startCore();
    const planThread = await codexThread(planning, 'plan');
    await runTurn(planning, planThread, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=read-only');

    await stopCore();

    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write');

    await stopCore();

    const loose = await startCore();
    const looseThread = await codexThread(loose, 'bypassPermissions');
    await runTurn(loose, looseThread, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=danger-full-access');
  });

  test('a probe lists the models the server offers, each with its own effort scale', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'codex-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'codex-fake', accountId });

    expect(result.models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart', 'fake-plain']);
    // The descriptor's own entry stays first and never claims to be the default.
    expect(result.models[0]).toEqual({ id: 'default', name: 'Agent default', default: false });
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-smart');

    // Unlike ACP's one session-wide scale, each Codex model carries its own.
    expect(result.models[1]?.effort).toEqual({
      levels: [
        { id: 'low', label: 'Low', description: 'quick' },
        { id: 'medium', label: 'Medium', description: 'balanced' },
      ],
      default: 'medium',
    });
    expect(result.models[2]?.effort?.default).toBe('high');
    // A model with no reasoning control carries no effort block at all.
    expect(result.models[3]?.effort).toBeUndefined();
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual([
      'default',
      'fake-fast',
      'fake-smart',
      'fake-plain',
    ]);

    // The agent process is gone: nothing is left running for a probe.
    await waitFor(() => harness?.core.procs.liveCount(`probe:codex-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:codex-fake:${accountId}` });
    expect(trace.every((row) => row.exitedAt !== null)).toBe(true);
    expect(countLines('model/list')).toBe(1);
  });

  test('a list already read is answered without a process, and a refresh reads it again', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);
    const first = await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    expect(first.models.map((model) => model.id)).toContain('fake-smart');
    expect((await client.call('providers.probe', { providerId: 'codex-fake', accountId })).probedAt).toBe(first.probedAt);
    expect(countLines('model/list')).toBe(1);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
    expect(countLines('model/list')).toBe(2);
  });

  test('a refreshed catalog uses the compatible prepared host without a disposable process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    const thread = harness!.core.threads.require(threadId);
    process.env['CODEX_FAKE_SLOW_START'] = '200';
    const diagnostics = spyOn(harness!.core.logs, 'record');
    try {
      await client.call('threads.focus', { threadId });
      // The fake logs thread/start before answering it; the host becomes ready after that answer.
      await waitFor(() => diagnostics.mock.calls.some(([, , context]) =>
        context?.threadId === threadId && context.event === 'driver.session.ready'));
      const result = await client.call('providers.probe', { providerId: thread.providerId, accountId: thread.accountId, refresh: true });
      expect(result.models.map(model => model.id)).toContain('fake-smart');
      expect(countLines('initialize')).toBe(1);
      expect(countLines('model/list')).toBe(1);
      expect(harness!.core.procs.liveCount(threadId)).toBe(1);
      expect(harness!.core.procs.liveCount(`probe:${thread.providerId}:${thread.accountId}`)).toBe(0);
      expect(fakeLog()).not.toContain('turn/start');
    } finally {
      diagnostics.mockRestore();
    }
  });

  test.skipIf(process.platform === 'win32')('a warm host started before its program changed answers no catalog read', async () => {
    const client = await startCore({ warmProcessMinutes: 0 });
    const launcher = join(harness!.dataDir, 'codex-launcher');
    const script = (release: string): string => `#!/bin/sh\n# ${release}\nexec "${process.execPath}" "${FAKE_SERVER}" "$@"\n`;
    writeFileSync(launcher, script('old release'), { mode: 0o755 });
    const { projectId, accountId } = await codexAccount(client, launcher);
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'warm host', model: 'fake-codex' });
    await keepTitle(client, thread.id);
    const diagnostics = spyOn(harness!.core.logs, 'record');
    try {
      await client.call('threads.focus', { threadId: thread.id });
      await waitFor(() => diagnostics.mock.calls.some(([, , context]) =>
        context?.threadId === thread.id && context.event === 'driver.session.ready'));
      const refresh = () => client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
      // Nothing changed since the host started: it answers.
      expect((await refresh()).models.map(model => model.id)).toContain('fake-smart');
      expect(countLines('initialize')).toBe(1);
      writeFileSync(launcher, script('a new, longer release'));
      // The host still runs the old release: every read starts the new one, the second included.
      for (const initialized of [2, 3]) {
        expect((await refresh()).models.map(model => model.id)).toContain('fake-smart');
        expect(countLines('initialize')).toBe(initialized);
      }
      expect(harness!.core.procs.liveCount(thread.id)).toBe(1);
    } finally {
      diagnostics.mockRestore();
    }
  });

  test('a refresh keeps the last catalog for model checks until the agent answers', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });

    process.env['CODEX_FAKE_SLOW_MODELS'] = '1500';
    let refreshed = false;
    const refresh = client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true }).then(() => { refreshed = true; });
    await waitFor(() => countLines('model/list') === 2);
    // Picked from the list on screen while the agent reads it again: no wait for that read.
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'during the refresh',
      model: 'fake-smart',
    });
    expect(thread.model).toBe('fake-smart');
    expect(refreshed).toBe(false);
    // So is a plain read of the list.
    expect((await client.call('providers.probe', { providerId: 'codex-fake', accountId })).models.map((model) => model.id)).toContain('fake-smart');
    expect(refreshed).toBe(false);
    await refresh;

    // A changed account still drops the list a refresh keeps.
    const again = client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
    await waitFor(() => countLines('model/list') === 3);
    await client.call('accounts.rename', { accountId, label: 'renamed' });
    expect(probedModelsOf('codex-appserver', 'codex-fake', accountId)).toBeNull();
    await again.catch(() => undefined);
  });

  test('creating a thread discovers its model without opening the picker and sends its effort', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'without the picker',
      model: 'fake-smart',
      effort: 'high',
    });
    expect(thread.model).toBe('fake-smart');
    expect(thread.effort).toBe('high');
    expect(countLines('model/list')).toBe(1);

    let failure: unknown;
    try {
      await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, model: 'missing-model' });
    } catch (error) { failure = error; }
    expect(failure).toMatchObject({ rpc: { message: 'the provider does not offer this model', data: { model: 'missing-model' } } });

    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');
    expect(fakeLog()).toContain('turn/start model=fake-smart effort=high');
  });

  test('a stored model, effort and speed survive a lost catalog, and a new selection discovers it again', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', {
      projectId, providerId: 'codex-fake', accountId, model: 'fake-smart', effort: 'high', speed: 'fast',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    await keepTitle(client, thread.id);
    // A restarted core retains the journal's selection but loses driver catalogs.
    getDriver('codex-appserver').forgetProbes?.({});
    const renamed = await client.call('threads.update', { threadId: thread.id, title: 'Resumed thread', permissionMode: 'plan' });
    expect(renamed).toMatchObject({ model: 'fake-smart', effort: 'high', speed: 'fast', permissionMode: 'plan' });
    expect(countLines('model/list')).toBe(1);
    await runTurn(client, thread.id, 'resume');
    expect(fakeLog()).toContain('turn/start model=fake-smart effort=high');
    expect(fakeLog()).toContain('"serviceTier":"fast"');

    const updated = await client.call('threads.update', { threadId: thread.id, model: 'fake-plain', effort: null, speed: null });
    expect(updated).toMatchObject({ model: 'fake-plain', effort: null, speed: null });
    expect(countLines('model/list')).toBe(2);
  });

  test('model discovery cannot overwrite a selection changed by another client while it waits', async () => {
    const { client, threadId } = await startThread();
    const driver = getDriver('codex-appserver');
    const original = driver.probe!;
    let release!: () => void;
    const blocked = new Promise<void>(resolve => { release = resolve; });
    const probe = spyOn(driver, 'probe').mockImplementation(async ctx => {
      await blocked;
      return original(ctx);
    });
    try {
      // Handle the refusal as soon as it settles, including when the test fails.
      const changing = client.call('threads.update', { threadId, model: 'fake-smart', effort: 'high' }).catch(error => error);
      await waitFor(() => probe.mock.calls.length === 1);
      await client.call('threads.update', { threadId, permissionMode: 'plan' });
      release();
      expect(await changing).toMatchObject({ message: 'the model selection changed; review the selected model and send again' });
      expect(await client.call('threads.get', { threadId })).toMatchObject({ model: 'fake-codex', permissionMode: 'plan' });
    } finally { release(); probe.mockRestore(); }
  });

  test('the model "default" means the agent keeps its own, so no model reaches the wire', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'agent default',
      model: 'default',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');

    expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write model=');
    expect(fakeLog()).toContain('turn/start model= effort=');
    expect(fakeLog()).not.toContain('model=default');
  });

  test('version note translation leaves out project instructions and tools even when the profile enables the shell', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);
    const { core } = harness!;
    const providerId = 'codex-fake';
    profileFor(core.providers.require(providerId))!.launch!.args!.push('--enable', 'shell_tool');
    await toolFreeInference(core, { providerId, accountId, model: 'gpt-6-luna', effort: 'low' },
      'Translate the note', AbortSignal.timeout(10_000), 'version-note');
    // The thread's own config is above the launch arguments, `--enable` included.
    const config = fakeLog().split('\n').find(line => line.startsWith('config:thread/start '))!;
    expect(JSON.parse(config.slice(config.indexOf(' ')))).toMatchObject({ 'features.shell_tool': false, 'features.hooks': false,
      'skills.include_instructions': false, project_doc_max_bytes: 0, web_search: 'disabled' });
  });

  test('the first turn is titled on an ephemeral read-only thread, on the small model at low effort, with no MCP server, hook or plugin', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'remember the word pelican',
      model: 'fake-codex',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    const titled = client.next(
      'thread.updated',
      (summary) => summary.id === thread.id && summary.titleSource === 'agent',
      20000,
    );
    // The user's MCP servers, one already off and one with a dot in its name.
    process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp","enabled":true},"blender.lab":{"command":"blender-mcp"},"__proto__":{"command":"proto-mcp"},"idle":{"command":"idle","enabled":false}}';
    const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', turn => turn.threadId === thread.id, 20000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'remember the word pelican', attachments: [{ kind: 'image', mimeType: 'image/png', data: png, name: 'pelican.png' }] });

    // The core's one cleaning rule: quotes and the closing period go.
    expect((await titled).title).toBe('Pelican notes');
    await finished;
    // No small model was listed by a probe, so the first of Codex's picks goes out.
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=read-only model=gpt-6-luna ephemeral');
    expect(fakeLog()).toContain('turn/start model=gpt-6-luna effort=low');
    expect(countLines(`image data:image/png;base64,${png}`)).toBe(2);
    // No MCP server, plugin or app starts for a title: only the conversation's own thread keeps them.
    expect(fakeLog()).toContain(`config/read cwd=${harness!.dataDir} noPlugins=true`);
    // Nor a hook or a native subagent.
    expect(countLines('config:thread/start {"features.hooks":false,"agents.enabled":false,"features.multi_agent":false,"features.multi_agent_v2":false,"mcp_servers":{"ssh":{"enabled":false},"blender.lab":{"enabled":false},"__proto__":{"enabled":false}}}')).toBe(1);
    expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true');
    // Its app-server is gone with the answer, traced under the thread.
    await waitFor(() => harness?.core.procs.liveCount(thread.id) === 0);
  });

  test('a Codex that cannot read its config writes no title rather than start its MCP servers', async () => {
    const client = await startCore();
    process.env['CODEX_FAKE_CONFIG_READ_ERROR'] = '1';
    TITLE_RETRY.delayMs = 1;
    try {
      const { projectId, accountId } = await codexAccount(client);
      const prompt = 'remember the word pelican';
      const threadId = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: prompt, model: 'fake-codex' })).id;
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, prompt);
      // Three title attempts, each stopped at config/read, and no ephemeral thread opened.
      await waitFor(() => countLogLines(fakeLog().replace(/ cwd=\S+/g, ''), 'config/read noPlugins=true') === 3);
      expect(fakeLog()).not.toContain(' ephemeral');
      expect((await client.call('threads.get', { threadId })).titleSource).not.toBe('agent');
      // The conversation's own thread still gets the grace when config/read is refused.
      expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,');
    } finally {
      TITLE_RETRY.delayMs = 2_000;
    }
  });
});

test('a persistent agent\'s memory pass on Codex runs read-only, asks nothing, and starts no MCP server, plugin, hook or web search; the agent\'s own turns start without the user\'s hooks and instructions', async () => {
  const client = await startCore();
  const { projectId, accountId } = await codexAccount(client);
  process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp"}}';
  const agent = await client.call('agents.profile.save', { value: {
    name: 'Ada', domain: '', instructions: 'Keep notes.', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'codex-fake', accountId, model: 'fake-codex', effort: null, permissionMode: 'yolo' },
  } });
  const self = harness!.core.workforce.sessionOf(agent.id)!.threadId;
  const pass = () => harness!.core.journal.listThreads().find(thread => thread.parentThreadId === self);
  await waitFor(() => pass() !== undefined && harness!.core.journal.listTurns(pass()!.id).length > 0, 20000);
  const child = pass()!;
  expect(child.permissionMode).toBe('plan');
  expect(child.contextMode?.tools).toEqual([]);
  // The agent itself runs with full access; its pass gets the read-only sandbox and never asks.
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy=never sandbox=read-only model=gpt-6-luna\n'), 20000);
  expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=danger-full-access model=fake-codex');
  const passed = threadConfigs().find(config => 'web_search' in config);
  expect(passed).toMatchObject({ mcp_servers: { ssh: { enabled: false } }, 'features.hooks': false, project_doc_max_bytes: 0, web_search: 'disabled' });
  await waitFor(() => harness!.core.procs.liveCount(child.id) > 0 || harness!.core.journal.getTurn(harness!.core.journal.listTurns(child.id)[0]!.id)!.status !== 'running', 20000);
  const launched = (await client.call('trace.get', { threadId: child.id })).find(process => process.commandLine?.includes('app-server') || process.commandLine?.includes('codex-server'));
  for (const flag of ['features.plugins=false', 'features.apps=false']) expect(launched?.commandLine).toContain(flag);
  expect(harness!.core.agents.authenticate(harness!.core.agents.tokenFor(child.id))).toBeNull();
  // Its own turns read neither the user's hooks nor their project instructions, and keep its servers, plugins and web search.
  const appServer = async (threadId: string) => (await client.call('trace.get', { threadId })).find(process => process.commandLine?.includes('app-server') || process.commandLine?.includes('codex-server'));
  const own = await appServer(self);
  expect(own?.commandLine).toBeDefined();
  for (const flag of ['features.plugins=false', 'features.apps=false']) expect(own?.commandLine).not.toContain(flag);
  const [ownConfig] = threadConfigs();
  expect(ownConfig).toMatchObject({ 'features.hooks': false, project_doc_max_bytes: 0 });
  expect(ownConfig).not.toHaveProperty('web_search');
  // Codex would list the user's hooks as skipped; neither thread runs any.
  expect(fakeLog()).not.toContain('hooks/list');
  // An ordinary thread on the same account reads them all.
  const plain = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'plain', model: 'fake-codex' })).id;
  await keepTitle(client, plain);
  const finished = client.next('turn.finished', turn => turn.threadId === plain, 20000);
  await client.call('turns.start', { threadId: plain, prompt: 'hello' });
  await finished;
  const ordinary = threadConfigs().at(-1)!;
  for (const key of ['features.hooks', 'project_doc_max_bytes']) expect(ordinary).not.toHaveProperty([key]);
});

test('Codex skills are the thread\'s slash commands, and /name sends the skill to Codex', async () => {
  process.env['CODEX_FAKE_SKILLS'] = JSON.stringify([
    { name: 'standup', description: 'Write the daily standup from the git log.', interface: { shortDescription: 'Daily standup' }, path: '/skills/standup/SKILL.md', scope: 'user', enabled: true },
    { name: 'retired', description: 'Turned off in Codex.', path: '/skills/retired/SKILL.md', scope: 'user', enabled: false },
    { name: 'two words', description: 'Not a command token.', path: '/skills/two/SKILL.md', scope: 'repo', enabled: true },
  ]);
  const { client, threadId } = await startThread();
  const listed = client.next('thread.commands', (event) => event.threadId === threadId, 10000);
  const { finished: first } = await startTurn(client, threadId, 'hello', 10000);
  expect((await listed).commands).toEqual([{ name: 'standup', description: 'Daily standup', hint: null }]);
  expect((await first).status).toBe('done');
  expect(fakeLog()).not.toContain('skill standup');

  const { finished: second } = await startTurn(client, threadId, '/standup since monday', 10000);
  expect((await second).status).toBe('done');
  expect(fakeLog()).toContain('skill standup /skills/standup/SKILL.md text=$standup since monday\n');
  expect((await client.call('threads.get', { threadId })).commands.map((command) => command.name)).toEqual(['standup']);
});

test('a stop while /name waits for the skills list never sends the prompt', async () => {
  process.env['CODEX_FAKE_SLOW_SKILLS'] = '1500';
  const { client, threadId } = await startThread();
  const { finished } = await startTurn(client, threadId, '/standup', 10000);
  await waitFor(() => fakeLog().includes('skills/list'));
  await client.call('turns.stop', { threadId });
  expect((await finished).status).toBe('stopped');
  await Bun.sleep(1700);
  expect(fakeLog()).not.toContain('turn/start');
});

describe('codex hooks', () => {
  test('a prompt a hook refused shows why in the thread, and a hook Codex skips is reported once', async () => {
    process.env['CODEX_FAKE_HOOKS'] = '1';
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[hook-block]', 10000);
    expect((await finished).status).toBe('done');
    await waitFor(() => fakeLog().includes('hooks/list'));

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.at(-1)?.parts).toEqual([
      { type: 'hook', event: 'userPromptSubmit', outcome: 'blocked', message: 'blocked by test hook' },
    ]);
    await waitFor(() => harness!.core.hooks.status().recent.length === 2);
    const status = await client.call('hooks.status', {});
    expect(status.providers.find((provider) => provider.providerId === 'codex-fake'))
      .toMatchObject({ runs: 1, blocked: 1, failed: 0, skipped: 1 });
    expect(status.recent.map((run) => [run.event, run.outcome])).toEqual(
      expect.arrayContaining([['userPromptSubmit', 'blocked'], ['preToolUse', 'skipped']]),
    );
    expect(status.recent.find((run) => run.outcome === 'skipped')?.message).toContain('not reviewed yet');

    // No warm process in tests: the next turn starts a second one, which asks again and adds nothing.
    const { finished: again } = await startTurn(client, threadId, 'hello', 10000);
    expect((await again).status).toBe('done');
    await waitFor(() => fakeLog().split('hooks/list').length === 3);
    expect((await client.call('hooks.status', {})).recent).toHaveLength(2);
  });

  test('a YOLO thread keeps the user hooks: Codex launches with them and the skipped one is reported', async () => {
    process.env['CODEX_FAKE_HOOKS'] = '1';
    const { client, threadId } = await startThread(undefined, 'yolo');
    const { finished } = await startTurn(client, threadId, 'hello', 10000);
    expect((await finished).status).toBe('done');
    await waitFor(() => fakeLog().includes('hooks/list'));
    await waitFor(() => harness!.core.hooks.status().recent.length === 1);
    expect(harness!.core.hooks.status().recent[0]).toMatchObject({ event: 'preToolUse', outcome: 'skipped' });
    expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  });
});

describe('native Codex fork', () => {
  async function completed(client: CoreClient, threadId: string, prompt: string) {
    const { finished } = await startTurn(client, threadId, prompt);
    expect((await finished).status).toBe('done');
    return (await client.call('threads.get', { threadId })).messages.at(-1)!;
  }
  // A cold source tears its agent process down after the turn finishes, and
  // the child's exit releases its install lease later. Wait for both, so a
  // lease left after a fork is the fork's own.
  async function sourceIdle(threadId: string) {
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0
      && harness!.core.providers.installs.leaseCount('codex-fake') === 0);
  }
  test('native boundary uses the recorded native turn, independent target session and runtime settings', async () => {
    process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp"}}';
    const { client, threadId } = await startThread();
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const isolated = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Fork isolated' });
    await client.call('threads.update', { threadId, accountId: isolated.id });
    const first = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const starts = fakeLog().split('turn/start ').length;
    const fork = await client.call('threads.fork', { threadId, messageId: first.id });
    expect(fakeLog().split('turn/start ').length).toBe(starts);
    expect(fork.sessionId).toBeTruthy();
    expect(fork.sessionId).not.toBe(before.sessionId);
    expect(harness!.core.threads.require(threadId)).toEqual(before);
    const wire = fakeLog().split('\n').find(line => line.startsWith('thread/fork '));
    expect(wire).toContain(`threadId=${before.sessionId} lastTurnId=codex-fake-turn-1`);
    expect(wire).toContain(`cwd=${fork.cwd} model=fake-codex`);
    expect(wire).toContain('approvalPolicy=on-request sandbox=workspace-write approvalsReviewer=user');
    expect(wire).toContain(`accountHome=${isolated.isolationDir}`);
    expect(wire).toContain('excludeTurns=true planEnabled=true');
    // The setup process skips the MCP servers; the fork's own session later keeps them.
    expect(fakeLog()).toContain('config:thread/fork {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,"mcp_servers":{"ssh":{"enabled":false}},"agents.enabled":false,"features.multi_agent":false,"features.multi_agent_v2":false}');
    expect(fakeLog()).toContain(`thread/turns/list threadId=${fork.sessionId} limit=1 sortDirection=desc`);
    // Windows may retain the trace row until its usage event or the 1 s fallback.
    await waitFor(() => harness!.core.procs.liveCount(fork.id) === 0);
    expect(harness!.core.procs.liveCount(fork.id)).toBe(0);
    expect(harness!.core.threads.get(fork.id).messages).toHaveLength(2);
    await client.call('threads.subscribe', { threadId: fork.id });
    await completed(client, fork.id, 'Fork continuation');
    expect(fakeLog()).toContain(`thread/resume ${fork.sessionId}`);
    expect(fakeLog().split('\n').filter(line => line.includes('"mcp_servers"'))).toHaveLength(1);
  });
  test('a fork made through the subscription proxy resumes under the proxy provider', async () => {
    const { client, threadId } = await startThread();
    // The gateway's address reaches the driver in the account's environment, where `subscriptionProxyEnv` puts it.
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    const first = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Second');
    await sourceIdle(threadId);
    const fork = await client.call('threads.fork', { threadId, messageId: first.id });
    await client.call('threads.subscribe', { threadId: fork.id });
    await completed(client, fork.id, 'Fork continuation');
    expect(fakeLog()).toContain(`thread/resume ${fork.sessionId}`);
  });
  test('native fork failure leaves source and journal thread count unchanged', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    const before = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    process.env['CODEX_FAKE_FORK_ERROR'] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('native fork refused'); }
    finally { delete process.env['CODEX_FAKE_FORK_ERROR']; }
    expect(harness!.core.threads.require(threadId)).toEqual(before);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
  });
  test('partial turn falls back to bounded seed without native fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await completed(client, threadId, 'First');
    const prompt = harness!.core.threads.get(threadId).messages[0]!;
    const fork = await client.call('threads.fork', { threadId, messageId: prompt.id });
    expect(fork.sessionId).toBeNull();
    expect(harness!.core.threads.get(fork.id).messages).toHaveLength(1);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('source selection changes during native preparation discard only the new session', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await sourceIdle(threadId);
    const before = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    const driver = getDriver('codex-appserver');
    const original = driver.forkSession!.bind(driver);
    let forkId: string | null = null;
    const fork = spyOn(driver, 'forkSession').mockImplementation(async (ctx, checkpoint, sourceThreadId) => {
      const native = await original(ctx, checkpoint, sourceThreadId);
      forkId = native.sessionId;
      harness!.core.journal.putThread({ ...before, selectionVersion: (before.selectionVersion ?? 0) + 1 });
      return native;
    });
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('source thread changed'); }
    finally { fork.mockRestore(); }
    expect(fakeLog()).toContain(`thread/archive ${forkId}`);
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });
  test.each(['CODEX_FAKE_FORK_IGNORE_CUT', 'CODEX_FAKE_FORK_VERIFY_ERROR'])('unverified native boundary fails closed with %s', async flag => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Later secret');
    await sourceIdle(threadId);
    const source = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    process.env[flag] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow(); }
    finally { delete process.env[flag]; }
    expect(harness!.core.threads.require(threadId)).toEqual(source);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });
  test('unsupported bounded verification seeds fork and rewind only after confirmed native cleanup', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Later secret');
    const source = harness!.core.threads.get(threadId);
    process.env['CODEX_FAKE_FORK_NO_LIST'] = '1';
    try {
      const fork = await harness!.core.threads.fork(threadId, reply.id, false);
      expect(fork.sessionId).toBeNull();
      expect(fork.forkOrigin?.mode).toBe('seeded');
      expect(harness!.core.threads.get(fork.id).messages).toHaveLength(2);
      process.env['CODEX_FAKE_FORK_ARCHIVE_ERROR'] = '1';
      try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow(); }
      finally { delete process.env['CODEX_FAKE_FORK_ARCHIVE_ERROR']; }
      expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...source, load: null });
      const nextPrompt = source.messages.filter(message => message.role === 'user')[1]!;
      const rewind = await harness!.core.threads.rewind(threadId, nextPrompt.id);
      expect(rewind.session).toBe('seeded');
      expect(rewind.thread.sessionId).toBeNull();
      expect(rewind.thread.messages).toHaveLength(2);
      expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    } finally { delete process.env['CODEX_FAKE_FORK_NO_LIST']; }
  });
  test('native fork carries the worktree cwd rather than seeding a different folder', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const path = harness!.dataDir;
    for (const args of [['init', '-q'], ['commit', '-q', '--allow-empty', '-m', 'init']]) {
      const git = Bun.spawnSync({ cmd: ['git', ...args], cwd: path, stdout: 'pipe', stderr: 'pipe', windowsHide: true,
        env: { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' },
      });
      if (!git.success) throw new Error(git.stderr.toString());
    }
    const reply = await completed(client, threadId, 'First');
    const fork = await client.call('threads.fork', { threadId, messageId: reply.id, worktree: true });
    expect(fork.cwd).not.toBe(path);
    expect(fork.sessionId).toBeTruthy();
    expect(fakeLog()).toContain(`cwd=${fork.cwd} model=fake-codex`);
  });

  test('a server returning the source session id is rejected without archiving source', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await sourceIdle(threadId);
    const source = harness!.core.threads.require(threadId);
    process.env['CODEX_FAKE_FORK_SAME'] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('distinct from the source'); }
    finally { delete process.env['CODEX_FAKE_FORK_SAME']; }
    expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    expect(harness!.core.threads.require(threadId)).toEqual(source);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });

  test('native provenance survives a cold core reopen', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
    expect(fork.forkOrigin).toEqual({ threadId, messageId: reply.id, turnId: reply.turnId, mode: 'native' });
    expect(inspectJournal(harness!.core.journal, { limit: 500 }).issues).toEqual([]);
    await harness!.server.stop(); await harness!.core.close();
    const reopened = new Core({ dataDir: harness!.dataDir, token: harness!.token });
    try { expect(reopened.threads.require(fork.id).forkOrigin).toEqual(fork.forkOrigin); }
    finally { await reopened.close(); }
  });

});

describe('native Codex rewind', () => {
  async function run(client: CoreClient, threadId: string, prompt: string) {
    const { finished: done } = await startTurn(client, threadId, prompt);
    expect((await done).status).toBe('done');
  }
  test('rewind forks the last kept completed native turn and leaves old session untouched', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const secondPrompt = harness!.core.threads.get(threadId).messages.filter(message => message.role === 'user')[1]!;
    const result = await client.call('threads.rewind', { threadId, messageId: secondPrompt.id });
    expect(result.session).toBe('native');
    expect(inspectJournal(harness!.core.journal, { limit: 500 }).issues).toEqual([]);
    expect(result.thread.sessionId).toBeTruthy();
    expect(result.thread.sessionId).not.toBe(before.sessionId);
    expect(result.thread.sessionResumeAt ?? null).toBeNull();
    expect(result.thread.sessionGeneration).toBe((before.sessionGeneration ?? 0) + 1);
    expect(result.thread.messages).toHaveLength(2);
    expect(fakeLog()).toContain(`thread/fork threadId=${before.sessionId} lastTurnId=codex-fake-turn-1`);
    expect(fakeLog()).not.toContain('thread/rollback');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    await run(client, threadId, 'Replacement');
    expect(fakeLog()).toContain(`thread/resume ${result.thread.sessionId}`);
  });
  test.each([0, 1])('failed file restoration discards only the prepared fork without cutting the thread (warm minutes %s)', async warmProcessMinutes => {
    const client = await startCore({ warmProcessMinutes }); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    // Cold source teardown is asynchronous; a retained warm source owns its
    // lease throughout the failed rewind. Neither belongs to the setup fork.
    // Windows trace exit and the child exit callback release these resources
    // separately, so observing one does not prove the other was released.
    if (warmProcessMinutes === 0) await waitFor(() => harness!.core.procs.liveCount(threadId) === 0
      && harness!.core.providers.installs.leaseCount('codex-fake') === 0);
    const sourcePids = harness!.core.procs.liveOf(threadId).map(process => process.pid);
    const sourceLeases = harness!.core.providers.installs.leaseCount('codex-fake');
    expect(sourcePids).toHaveLength(warmProcessMinutes === 0 ? 0 : 1);
    expect(sourceLeases).toBe(sourcePids.length);
    const before = harness!.core.threads.get(threadId);
    const secondPrompt = before.messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind').mockRejectedValue(new Error('files changed externally'));
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('files changed externally'); }
    finally { restore.mockRestore(); }
    expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...before, load: null });
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    // Child exit releases the lease; Windows trace usage arrives separately.
    // Wait for both while preserving the retained source process and its lease.
    await waitFor(() => harness!.core.procs.liveCount(threadId) === sourcePids.length
      && harness!.core.providers.installs.leaseCount('codex-fake') === sourceLeases);
    expect(harness!.core.procs.liveOf(threadId).map(process => process.pid)).toEqual(sourcePids);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(sourceLeases);
  });
  test('rewinding first prompt stays fresh and does not call native fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const first = harness!.core.threads.get(threadId).messages[0]!;
    const result = await client.call('threads.rewind', { threadId, messageId: first.id });
    expect(result.session).toBe('seeded');
    expect(result.thread.sessionId).toBeNull();
    expect(result.thread.messages).toHaveLength(0);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('a retained point inside a completed native turn stays seeded', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const first = harness!.core.threads.get(threadId).messages[0]!;
    harness!.core.journal.putMessage({ ...first, id: 'mid-followup', createdAt: first.createdAt + 10 });
    harness!.core.journal.putMessage({ ...first, id: 'mid-final-reply', role: 'assistant', createdAt: first.createdAt + 20 });
    const result = await client.call('threads.rewind', { threadId, messageId: 'mid-followup' });
    expect(result.session).toBe('seeded');
    expect(result.thread.sessionId).toBeNull();
    expect(result.thread.messages).toHaveLength(2);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('native failure runs no file restoration and leaves all source records intact', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.get(threadId);
    const secondPrompt = before.messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind');
    process.env['CODEX_FAKE_FORK_ERROR'] = '1';
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('native fork refused'); }
    finally { delete process.env['CODEX_FAKE_FORK_ERROR']; }
    expect(restore).not.toHaveBeenCalled(); restore.mockRestore();
    expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...before, load: null });
  });

  test('source selection changed during file preparation rejects native commit and discards its fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const messages = harness!.core.threads.get(threadId).messages;
    const secondPrompt = messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind').mockImplementation(async (_thread, _turns, _message, cut) => {
      harness!.core.journal.putThread({ ...before, selectionVersion: (before.selectionVersion ?? 0) + 1 });
      return cut({ status: 'unchanged', count: 0 });
    });
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('changed while restoring files'); }
    finally { restore.mockRestore(); }
    expect(harness!.core.threads.get(threadId).messages).toEqual(messages);
    expect(harness!.core.threads.require(threadId).sessionId).toBe(before.sessionId);
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
  });
  test('native capability discovery does not hydrate turn or message histories', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const thread = harness!.core.threads.require(threadId);
    const turns = spyOn(harness!.core.journal, 'listTurns').mockImplementation(() => { throw new Error('Unexpected full turn hydration'); });
    const messages = spyOn(harness!.core.journal, 'walkMessages').mockImplementation(() => { throw new Error('Unexpected transcript hydration'); });
    try {
      expect(harness!.core.threads.branching.nativeForkAvailable(thread)).toBe(true);
      expect(harness!.core.threads.branching.nativeRewindAvailable(thread)).toBe(true);
      expect(harness!.core.threads.branching.nativeForkAvailable({ ...thread, sessionGeneration: (thread.sessionGeneration ?? 0) + 1 })).toBe(false);
    } finally { turns.mockRestore(); messages.mockRestore(); }
  });

});

test('a read-only session on Windows leaves the Store off its PATH only when the Store holds its pwsh', () => {
  const store = 'C:\\Users\\Me\\AppData\\Local\\Microsoft\\WindowsApps';
  const env = { Path: `C:\\Windows\\system32;${store};${store}\\Microsoft.PowerShell_8wekyb3d8bbwe;C:\\Tools`, HOME: 'home' };
  expect(readOnlyEnv(env, 'win32', () => `${store}\\pwsh.exe`)).toEqual({ Path: 'C:\\Windows\\system32;C:\\Tools', HOME: 'home' });
  expect(readOnlyEnv(env, 'win32', () => 'C:\\Program Files\\PowerShell\\7\\pwsh.exe')).toBe(env);
  expect(readOnlyEnv(env, 'win32', () => null)).toBe(env);
  expect(readOnlyEnv(env, 'linux', () => `${store}\\pwsh.exe`)).toBe(env);
});
