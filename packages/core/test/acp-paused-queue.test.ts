// The ACP queue an interruption leaves paused, across restarts of the core.
// Apart from acp.test.ts so neither file nears the runner's five-minute file deadline (docs/internals/ci.md).
import { rmSync, writeFileSync } from 'node:fs';
import { afterEach, expect, spyOn, test } from 'bun:test';
import type { ImageAttachment } from '@boite/contracts';
import { CAPACITY_CONTINUE_PROMPT, CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines } from './scripted-provider.ts';
import { closeAcpCore, fakeLog, harness, logFile, startThread, writeDescriptor } from './acp-fixture.ts';
import { closeForHandoff, leavesQueuePaused } from './acp-paused-queue-fixture.ts';

afterEach(closeAcpCore);

test.each([
  ['permission restart', 'acknowledged'],
  ['permission restart', 'rejected'],
  ['permission restart', 'capacity'],
  ['agent update', 'capacity'],
  ['core restart', 'acknowledged'],
  ['core restart', 'completed'],
  ['core restart', 'explicit stop'],
  ['core restart', 'explicit stop before acknowledgement'],
  ['core restart', 'acknowledged after persistence rollback'],
  ['core restart', 'acknowledged with terminal persistence unavailable'],
  ['core restart', 'acknowledged during handoff with terminal persistence unavailable'],
  ['core restart', 'completed with terminal persistence unavailable'],
  ['core restart without session/load', 'completed with terminal persistence unavailable'],
  ['core restart without session/load', 'acknowledged with terminal persistence unavailable'],
  ['core restart with late Stop', 'completed with terminal persistence unavailable'],
  ['core restart', 'explicit stop before acknowledgement with terminal persistence unavailable'],
  ['core restart after switching away', 'completed with terminal persistence unavailable'],
  ['core restart after switching back', 'completed with terminal persistence unavailable'],
  ['core restart after switching away again', 'completed with terminal persistence unavailable'],
  ['core restart', 'rejected with terminal persistence unavailable'],
  ['core restart', 'rejected with a blocked working-folder check'],
  ['direct Stop', 'explicit stop before acknowledgement'],
] as const)('ACP leaves the queue paused after cancellation during %s (%s)', leavesQueuePaused, 20_000);

test.each([
  'the final checkpoint', 'a persistence retry', 'the final checkpoint before restart', 'the final checkpoint before a post-settlement restart',
] as const)('an explicit Stop during %s overrides an acknowledged ACP queued cancellation', async phase => {
  const started = await startThread({ warmProcessMinutes: 0 });
  const { threadId } = started;
  const first = harness!;
  let { client } = started;
  let { core } = first;
  const afterSettlement = phase === 'the final checkpoint before a post-settlement restart';
  const restart = phase === 'the final checkpoint before restart' || afterSettlement;
  const { id } = await client.call('turns.start', { threadId, prompt: '[parallel-tools] [confirm-on-gate]' });
  const queued = [{ id: 'late-stop-follow-up', text: 'Queued before Stop', attachments: [] }];
  const setPaused = async (paused: boolean) => {
    const current = core.composer.storage.get('inputs', threadId);
    const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: current.revision,
      value: { input: { text: '', attachments: [], paused, queued } } });
    expect(saved.accepted).toBe(true);
  };
  await setPaused(false);
  writeFileSync(`${logFile}.first`, 'ready');
  writeFileSync(`${logFile}.second`, 'ready');
  await waitFor(() => fakeLog().includes('session/cancel'));
  await setPaused(true);

  const checkpoint = Promise.withResolvers<void>();
  const end = phase !== 'a persistence retry' ? spyOn(core.threads.codeCheckpoints, 'end').mockReturnValueOnce(checkpoint.promise) : undefined;
  const moveFinished = Promise.withResolvers<void>();
  const move = afterSettlement ? spyOn(core.threads.moves, 'applyWaiting').mockReturnValueOnce(moveFinished.promise) : undefined;
  const putTurn = core.journal.putTurn.bind(core.journal);
  let writeFailed = false;
  const persist = phase === 'a persistence retry' ? spyOn(core.journal, 'putTurn').mockImplementation(turn => {
    if (turn.id === id && turn.status === 'stopped') {
      writeFailed = true;
      throw new Error('terminal write unavailable');
    }
    putTurn(turn);
  }) : undefined;
  try {
    writeFileSync(`${logFile}.end`, 'ready');
    if (end) await waitFor(() => end.mock.calls.some(([turnId]) => turnId === id));
    else await waitFor(() => writeFailed);
    expect(core.threads.runner.handles.has(threadId)).toBe(false);
    expect(core.journal.getTurn(id)?.status).toBe('running');
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    if (move) {
      checkpoint.resolve();
      await waitFor(() => move.mock.calls.some(([thread]) => thread === threadId));
      expect(core.journal.getTurn(id)?.status).toBe('stopped');
      expect(core.scheduler.state().running.some(run => run.turnId === id)).toBe(true);
      const handoff = core.threads.handoff.begin(0);
      expect(core.journal.getSetting('restart-handoff')).toMatchObject({ turns: [] });
      await handoff;
    } else if (restart) void core.threads.handoff.begin(0);
  } finally {
    checkpoint.resolve();
    moveFinished.resolve();
    move?.mockRestore();
    end?.mockRestore();
    persist?.mockRestore();
  }
  let next: TestCore | undefined;
  try {
    if (restart) {
      await closeForHandoff(first);
      next = await startTestCore({ dataDir: first.dataDir });
      core = next.core;
      client = await next.connect();
    }
    await waitFor(() => core.journal.getTurn(id)?.status === 'stopped');
    expect(core.journal.getTurn(id)?.execution?.queuedInputSession).toBeUndefined();
    expect(core.journal.listTurns(threadId)).toHaveLength(1);
    expect(core.composer.storage.get('inputs', threadId).value?.input).toMatchObject({ paused: true, queued });

    await setPaused(false);
    await waitFor(() => core.journal.listTurns(threadId)[1]?.status === 'done');
    expect(countLogLines(fakeLog(), 'initialize')).toBe(restart ? 2 : 1);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
    expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(1);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued).toEqual([]);
  } finally { await next?.stop(); }
}, 20_000);

test.each(['restart', 'agent update on the warm process', 'manual recovery', 'manual recovery with an agent update before dispatch', 'manual recovery with an agent update after dispatch'])('ACP %s during a queued follow-up recovers both requests on the loaded session', async method => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const first = harness!;
  const earlierRequest = 'Earlier request from before the follow-up';
  const currentRequest = 'Follow-up request still running at restart';
  const { id: earlier } = await client.call('turns.start', { threadId, prompt: `[parallel-tools] ${earlierRequest}` });
  await waitFor(() => first.core.threads.require(threadId).sessionId !== null);
  const sessionId = first.core.threads.require(threadId).sessionId;
  const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'restart-follow-up', text: `[slow] ${currentRequest}`, attachments: [] }] } } });
  expect(saved.accepted).toBe(true);
  writeFileSync(`${logFile}.first`, 'ready');
  writeFileSync(`${logFile}.second`, 'ready');
  await waitFor(() => fakeLog().includes('waiting for cancel'));
  expect(first.core.journal.getTurn(earlier)?.status).toBe('stopped');
  const followUp = first.core.journal.lastTurn(threadId)!;
  expect(followUp.status).toBe('running');
  expect(countLogLines(fakeLog(), 'initialize')).toBe(1);
  expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(0);

  const updateBeforePrompt = method === 'manual recovery with an agent update before dispatch';
  const updateDuringResume = updateBeforePrompt || method === 'manual recovery with an agent update after dispatch';
  const updateInFollowUp = method === 'agent update on the warm process';
  let next = first;
  if (method === 'restart') {
    await closeForHandoff(first);
    next = await startTestCore({ dataDir: first.dataDir });
  } else if (updateInFollowUp) {
    spyOn(first.core.updates, 'wantsPause').mockReturnValueOnce(true);
    expect(first.core.threads.runner.requestPause(threadId, 'acp-fake')).toBe(true);
  } else {
    await client.call('turns.stop', { threadId });
    await waitFor(() => !first.core.scheduler.state().running.some(item => item.turnId === followUp.id));
    const stopped = first.core.journal.getTurn(followUp.id)!;
    expect(stopped.status).toBe('stopped');
    first.core.threads.resumes.offer(stopped, { kind: 'interrupted' });
    const hold = `${logFile}.${updateBeforePrompt ? 'hold-load' : 'hold-prompt'}`;
    if (updateDuringResume) writeFileSync(hold, 'ready');
    await client.call('turns.resume', { threadId, turnId: stopped.id });
    if (updateDuringResume) {
      await waitFor(() => updateBeforePrompt ? fakeLog().includes('holding session/load') : countLogLines(fakeLog(), 'waiting for cancel') === 2);
      rmSync(hold);
      const { core } = first;
      spyOn(core.updates, 'wantsPause').mockReturnValueOnce(true);
      expect(core.threads.runner.requestPause(threadId, 'acp-fake')).toBe(true);
    }
  }
  try {
    const { journal } = next.core;
    const index = updateInFollowUp ? 1 : 2;
    await waitFor(() => journal.listTurns(threadId)[index]?.status === 'done');
    const resumed = journal.listTurns(threadId)[index]!;
    expect(resumed.execution?.operation).toBe(updateInFollowUp ? undefined : 'resume');
    expect(countLogLines(fakeLog(), `loaded:${sessionId}`)).toBe(updateDuringResume ? 2 : 1);
    const response = [...journal.walkTurnMessages(threadId, resumed.id)].filter(message => message.role === 'assistant')
      .flatMap(message => message.parts).map(part => part.type === 'text' ? part.text : '').join('');
    expect(response.split(earlierRequest)).toHaveLength(2);
    expect(response.split(currentRequest)).toHaveLength(2);

    const after = await startTurn(await next.connect(), threadId, 'New request after the restart');
    expect((await after.finished).status).toBe('done');
    expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(1);
  } finally { if (next !== first) await next.stop(); }
}, 20_000);

test.each([
  ['capacity retry', 'loaded'], ['agent update', 'loaded'],
  ['capacity retry', 'lost'], ['agent update', 'lost'],
] as const)('an ACP %s recovers interrupted input when its native session is %s', async (method, session) => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const { core, dataDir } = harness!;
  const image: ImageAttachment = { kind: 'image', mimeType: 'image/png', name: 'pixel.png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' };
  const pictured = client.next('turn.finished', turn => turn.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: 'Earlier image', attachments: [image] });
  expect((await pictured).status).toBe('done');
  const sessionId = core.threads.require(threadId).sessionId ?? '';
  expect(sessionId).not.toBe('');

  if (session === 'loaded') {
    writeDescriptor(dataDir, false);
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  }
  Object.assign(core.providers.require('acp-fake'), { quirks: ['antigravity'] });

  const delays = CAPACITY_RETRY.delaysMs;
  CAPACITY_RETRY.delaysMs = [30];
  try {
    const { id } = await client.call('turns.start', { threadId, prompt: '[parallel-tools] Interrupted request' });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId && turn.id !== id);
    const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
      value: { input: { text: '', attachments: [], paused: false, queued: [
        { id: 'follow-up', text: method === 'capacity retry' ? '[capacity-after-text] Queued follow-up' : '[slow] Queued follow-up', attachments: [] },
      ] } } });
    expect(saved.accepted).toBe(true);
    if (session === 'lost') {
      await waitFor(() => fakeLog().includes(`loaded:${sessionId}`));
      writeFileSync(`${logFile}.forget-load`, 'ready');
    }
    writeFileSync(`${logFile}.first`, 'ready');
    writeFileSync(`${logFile}.second`, 'ready');
    if (method === 'agent update') {
      await waitFor(() => fakeLog().includes('waiting for cancel'));
      spyOn(core.updates, 'wantsPause').mockReturnValueOnce(true);
      expect(core.threads.runner.requestPause(threadId, 'acp-fake')).toBe(true);
    }
    const continued = await finished;
    expect(continued).toMatchObject({ status: 'done', error: null });
    expect(core.journal.getTurn(id)?.execution?.queuedInputSession).toBe(sessionId);
    expect(countLogLines(fakeLog(), `loaded:${sessionId}`)).toBe(session === 'loaded' ? 2 : 1);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(4);
    expect(countLogLines(fakeLog(), `image image/png ${image.data.length}`)).toBe(session === 'loaded' ? 1 : 2);
    if (session === 'loaded') expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(1);
    else {
      expect(countLogLines(fakeLog(), `load-refused:${sessionId}`)).toBe(1);
      const messages = [...core.journal.walkTurnMessages(threadId, continued.id)];
      const answer = messages.filter(message => message.role === 'assistant').at(-1)?.parts
        .map(part => part.type === 'text' ? part.text : '').join('') ?? '';
      const note = method === 'capacity retry' ? CAPACITY_CONTINUE_PROMPT : 'Boite paused this turn between two tool calls';
      expect(answer.split(note)).toHaveLength(2);
      const history = /<conversation-history>\n([\s\S]*?)\n<\/conversation-history>/.exec(answer)?.[1];
      expect(history).toContain('Interrupted request');
      expect(history).toMatch(/\[assistant, (?:complete|error)\]\n[^\n]*Queued follow-up/);
      expect(answer.slice(answer.indexOf('</conversation-history>'))).not.toContain('Queued follow-up');
    }
  } finally { CAPACITY_RETRY.delaysMs = delays; }
}, 20_000);

test('two ACP restarts recover the source attachment after the first resume acquired a native session', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const first = harness!;
  const image: ImageAttachment = { kind: 'image', mimeType: 'image/png', name: 'target.png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' };
  process.env['ACP_FAKE_HANG_INIT'] = '1';
  await client.call('turns.start', { threadId, prompt: 'Use this attachment', attachments: [image] });
  await waitFor(() => fakeLog().includes('initialize'));
  expect(first.core.threads.require(threadId).sessionId).toBeNull();
  await closeForHandoff(first);

  delete process.env['ACP_FAKE_HANG_INIT'];
  const hold = `${logFile}.hold-prompt`;
  writeFileSync(hold, 'ready');
  const second = await startTestCore({ dataDir: first.dataDir });
  let third: TestCore | undefined;
  try {
    await waitFor(() => fakeLog().includes('waiting for cancel') && second.core.threads.require(threadId).sessionId !== null);
    const sessionId = second.core.threads.require(threadId).sessionId;
    const imageLog = `image image/png ${image.data.length}`;
    expect(countLogLines(fakeLog(), imageLog)).toBe(1);
    await closeForHandoff(second);
    rmSync(hold);
    third = await startTestCore({ dataDir: first.dataDir });
    await waitFor(() => third!.core.journal.listTurns(threadId)[2]?.status === 'done');
    expect(countLogLines(fakeLog(), `loaded:${sessionId}`)).toBe(1);
    expect(countLogLines(fakeLog(), imageLog)).toBe(2);
  } finally {
    await third?.stop();
    await second.stop();
  }
}, 20_000);
