import { mkdirSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, expect, spyOn, test } from 'bun:test';
import type { ImageAttachment } from '@boite/contracts';
import { createAcpDriver } from '../src/drivers/acp.ts';
import { AcpSession } from '../src/drivers/acp/session.ts';
import { forgetProbes, getDriver, setDriver } from '../src/drivers/index.ts';
import * as threadCwd from '../src/threads/cwd.ts';
import { startTurn, waitFor } from './harness.ts';
import { countLogLines } from './scripted-provider.ts';
import { FAKE_AGENT, acpThread, closeAcpCore, fakeLog, harness, logFile, replaceDriver, startCore, startThread } from './acp-fixture.ts';

afterEach(closeAcpCore);

test.each([
  'antigravity', 'hermes', 'vibe', 'opencode', 'opencode-v2', 'local ACP',
  'hermes with split delegation output', 'antigravity with a paused queue', 'antigravity without image support', 'antigravity ignoring cancellation',
  'local ACP switching back to an account', 'local ACP reporting its first result', 'local ACP rejecting cancellation',
  'local ACP rejecting cancellation with a paused follow-up', 'antigravity at capacity after cancellation with a paused follow-up',
  'local ACP with an expired session', 'local ACP carrying a manually stopped prompt',
  'local ACP receiving tool updates for a different session',
  'local ACP reloading the same session after cancellation', 'local ACP with a blocked upload', 'local ACP with a disabled provider',
  'local ACP rediscovering its model',
  // Windows can lock a running process's working directory against renames.
  ...(process.platform === 'win32' ? [] : ['local ACP whose working directory moved']),
])('%s handles queued input when its parallel tools finish', async scenario => {
  const client = await startCore({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const detached = scenario === 'hermes with split delegation output';
  const paused = scenario === 'antigravity with a paused queue';
  const noImages = scenario === 'antigravity without image support';
  const ignoresCancel = scenario === 'antigravity ignoring cancellation';
  const switchesBack = scenario === 'local ACP switching back to an account';
  const spawned = scenario === 'local ACP reporting its first result';
  const capacityAfterCancel = scenario === 'antigravity at capacity after cancellation with a paused follow-up';
  const pausesOnCancel = capacityAfterCancel || scenario === 'local ACP rejecting cancellation with a paused follow-up';
  const rejectsCancel = scenario === 'local ACP rejecting cancellation' || pausesOnCancel;
  const expires = scenario === 'local ACP with an expired session';
  const reloads = scenario === 'local ACP reloading the same session after cancellation';
  const foreignTools = scenario === 'local ACP receiving tool updates for a different session';
  const carriesStopped = reloads || scenario === 'local ACP carrying a manually stopped prompt';
  const blockedUpload = scenario === 'local ACP with a blocked upload';
  const disableProvider = scenario === 'local ACP with a disabled provider';
  const rediscoverModel = scenario === 'local ACP rediscovering its model';
  const movedFolder = scenario === 'local ACP whose working directory moved';
  const refusesAtBoundary = noImages || blockedUpload || disableProvider;
  const refusesInput = refusesAtBoundary || movedFolder;
  const holds = detached || paused || refusesInput || ignoresCancel || switchesBack || spawned || rediscoverModel;
  const provider = detached ? 'hermes' : scenario.startsWith('local ACP') ? 'local ACP' : holds || capacityAfterCancel ? 'antigravity' : scenario;
  if (noImages) process.env['ACP_FAKE_NO_IMAGES'] = '1';
  if (expires) process.env['ACP_FAKE_FORGET'] = '1';
  let threadId: string;
  if (provider === 'local ACP') {
    const projectPath = movedFolder ? join(harness!.dataDir, 'project') : undefined;
    if (projectPath) mkdirSync(projectPath);
    threadId = await acpThread(client, rediscoverModel ? 'fake-fast' : undefined, undefined, projectPath);
  }
  else {
    if (provider === 'opencode-v2') replaceDriver(setDriver('acp', createAcpDriver({
      loadSdk: () => import('@agentclientprotocol/sdk/unstable'),
      agentShim: process.execPath,
    })));
    const profile = { detect: {}, isolation: {}, executable: [{ kind: 'file' as const, value: process.execPath }], launch: { args: [FAKE_AGENT] } };
    Object.assign(core.providers.require(provider), { auth: { kind: 'none' }, env: {}, seedFiles: undefined, profiles: { windows: profile, linux: profile, macos: profile } });
    await client.call('providers.setEnabled', { providerId: provider, enabled: true });
    const account = await client.call('accounts.add', { providerId: provider, label: 'Fixture' });
    const project = await client.call('projects.add', { path: harness!.dataDir });
    threadId = (await client.call('threads.create', { projectId: project.id, providerId: provider, accountId: account.id })).id;
    await client.call('threads.subscribe', { threadId });
  }
  if (switchesBack) {
    const { accountId } = core.threads.require(threadId);
    const other = { ...core.accounts.require(accountId), id: 'second-account', label: 'Second' };
    core.journal.putAccount(other);
    await (await startTurn(client, threadId, 'Original account')).finished;
    await client.call('threads.update', { threadId, accountId: other.id });
    await (await startTurn(client, threadId, 'While the original account was away')).finished;
    await client.call('threads.update', { threadId, accountId });
  }
  if (carriesStopped) {
    await (await startTurn(client, threadId, 'Establish the session')).finished;
    const manual = await startTurn(client, threadId, 'Previously stopped manual request [slow]');
    await waitFor(() => fakeLog().includes('waiting for cancel'));
    await client.call('turns.stop', { threadId });
    expect((await manual.finished).status).toBe('stopped');
  }
  const priorTurns = switchesBack || carriesStopped ? 2 : 0;
  if (spawned || scenario === 'local ACP') core.coordination.configure(threadId, { mode: 'brief', resources: '', remote: false, paused: false });
  const pause = scenario === 'local ACP' ? spyOn(core.coordination, 'pause') : null;
  const directives = [
    detached && '[detached-delegation]', holds && '[finish-on-gate]', ignoresCancel && '[ignore-cancel]',
    rejectsCancel && (capacityAfterCancel ? '[capacity-on-cancel]' : '[error-on-cancel]'),
    expires && '[expire-on-cancel]', (reloads || pausesOnCancel) && '[confirm-on-gate]',
    foreignTools && '[foreign-tools]',
  ].filter(Boolean);
  const prompt = ['[parallel-tools]', ...directives].join(' ');
  const starterId = spawned ? threadId : null;
  const prompts = countLogLines(fakeLog(), 'session/prompt');
  let turnId: string;
  if (starterId) {
    const child = await core.threads.spawns.spawn({ threadId: starterId, project: 'acp', prompt, requestId: 'first-acp-result' });
    threadId = child.thread.id;
    await client.call('threads.subscribe', { threadId });
    turnId = child.turnId;
  } else turnId = (await client.call('turns.start', { threadId, prompt })).id;
  // Give the tools their own wait once the cold agent has received this prompt.
  await waitFor(() => countLogLines(fakeLog(), 'session/prompt') > prompts);
  await waitFor(() => core.journal.listMessages(threadId).some(message => message.turnId === turnId && message.parts.some(part => part.type === 'tool' && part.toolId === 'second')));
  const originalSession = core.threads.require(threadId).sessionId;
  expect(originalSession).toBeString();
  const priorLoads = countLogLines(fakeLog(), `loaded:${originalSession}`);
  const attachment: ImageAttachment = { kind: 'image', mimeType: 'image/png', name: 'shot.png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' };
  const uploadRefusal = 'shared file policy: secret uploads require publication from an exact authorized host source';
  if (blockedUpload) spyOn(core.sharedAccess, 'uploads').mockImplementation((id, files) => {
    if (id === threadId && files.some(file => file.name === attachment.name)) throw new Error(uploadRefusal);
  });
  const { assetId } = await client.call('composer.asset.put', { attachment });
  const firstTool = foreignTools
    ? client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool'
      && event.part.toolId === 'first' && event.part.status === 'done', 10_000)
    : client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
  const queued = [{
    id: 'parallel-tools-follow-up', text: 'Use the new instructions',
    attachments: provider === 'opencode' ? [] : [{ kind: attachment.kind, mimeType: attachment.mimeType, name: attachment.name, assetId }],
  }];
  const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused, queued } } });
  expect(saved.accepted).toBe(true);
  writeFileSync(`${logFile}.first`, 'ready');
  await firstTool;
  expect(core.journal.getTurn(turnId)?.status).toBe('running');
  expect(fakeLog()).not.toContain('session/cancel');
  if (foreignTools) {
    const tools = core.journal.listMessages(threadId).filter(message => message.turnId === turnId)
      .flatMap(message => message.parts).filter(part => part.type === 'tool');
    expect(tools.map(part => [part.toolId, part.status])).toEqual([['first', 'done'], ['second', 'running']]);
  }
  if (disableProvider) await client.call('providers.setEnabled', { providerId: 'acp-fake', enabled: false });
  if (rediscoverModel) forgetProbes({ providerId: 'acp-fake', accountId: core.threads.require(threadId).accountId });
  if (movedFolder) {
    const { cwd } = core.threads.require(threadId);
    renameSync(cwd, `${cwd}-moved`);
  }
  const lastTool = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
  writeFileSync(`${logFile}.second`, 'ready');
  await lastTool;
  if (reloads || pausesOnCancel) {
    await waitFor(() => fakeLog().includes('session/cancel'));
    const setPaused = async (paused: boolean) => {
      const record = core.composer.storage.get('inputs', threadId);
      const result = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: record.revision,
        value: { input: { text: '', attachments: [], paused, queued } } });
      expect(result.accepted).toBe(true);
    };
    await setPaused(true);
    writeFileSync(`${logFile}.end`, 'ready');
    await waitFor(() => core.threads.runner.retryOf(threadId) !== null || !core.scheduler.state().running.some(item => item.turnId === turnId));
    if (pausesOnCancel) {
      expect(core.threads.runner.retryOf(threadId)).toBeNull();
      expect(core.journal.getTurn(turnId)?.status).toBe('error');
      expect(core.journal.getTurn(turnId)?.execution?.queuedInputInterrupted).toBe(true);
      expect(core.threads.resumes.planned(threadId)).toBe(false);
      expect(core.journal.listTurns(threadId)).toHaveLength(1);
    } else {
      expect(core.journal.getTurn(turnId)?.status).toBe('stopped');
      getDriver('acp').releaseThread?.(threadId);
      await waitFor(() => core.procs.liveCount(threadId) === 0);
    }
    await setPaused(false);
  }
  if (paused) {
    const record = core.composer.storage.get('inputs', threadId);
    await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: record.revision,
      value: { input: { text: '', attachments: [], paused: false, queued } } });
  }
  if (refusesAtBoundary) {
    await waitFor(() => fakeLog().includes('session/cancel') || core.composer.storage.get('inputs', threadId).value?.input.paused === true);
    expect(fakeLog()).not.toContain('session/cancel');
    expect(core.journal.getTurn(turnId)?.status).toBe('running');
    const reason = disableProvider ? 'Fake ACP agent is turned off on this machine' : blockedUpload ? uploadRefusal : 'takes no images';
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued[0]?.request?.failed).toContain(reason);
  }
  if (holds) {
    if (ignoresCancel) {
      await waitFor(() => fakeLog().includes('session/cancel'));
      // Outlast the manual ACP Stop grace while keeping the original prompt alive.
      await Bun.sleep(3200);
      expect(core.journal.getTurn(turnId)?.status).toBe('running');
    } else {
      await Bun.sleep(150);
      expect(fakeLog()).not.toContain('session/cancel');
    }
    writeFileSync(`${logFile}.end`, 'ready');
  }
  await waitFor(() => core.journal.listTurns(threadId)[priorTurns + (refusesInput ? 0 : 1)]?.finishedAt != null);
  if (movedFolder) {
    await waitFor(() => core.composer.storage.get('inputs', threadId).value?.input.paused === true);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued[0]?.request?.failed).toContain('does not exist any more');
  }
  const current = await client.call('threads.get', { threadId });
  expect(current.turns.slice(priorTurns).map(at => at.status)).toEqual(refusesInput ? ['done'] : [holds ? 'done' : rejectsCancel || expires ? 'error' : 'stopped', 'done']);
  const finishedTools = current.messages.filter(message => message.turnId === turnId).flatMap(message => message.parts)
    .flatMap(part => part.type === 'tool' && ['first', 'second'].includes(part.toolId) ? [part.status] : []);
  expect(finishedTools).toEqual(['done', 'done']);
  if (expires) {
    expect(current.sessionId).toBeString();
    expect(current.sessionId).not.toBe(originalSession);
    expect(fakeLog()).toContain(`load-refused:${originalSession}`);
    expect(fakeLog()).not.toContain(`prompt-refused:${originalSession}`);
    const answer = current.messages.at(-1)?.parts[0];
    expect(answer).toMatchObject({ type: 'text', text: expect.stringContaining('[parallel-tools]') });
  } else expect(current.sessionId).toBe(originalSession);
  if (!holds) expect(countLogLines(fakeLog(), `loaded:${originalSession}`)).toBe(priorLoads + (reloads || capacityAfterCancel ? 1 : 0));
  if (rediscoverModel) expect(current.turns.at(-1)?.execution?.model).toBe('fake-fast');
  if (switchesBack) expect(countLogLines(fakeLog(), 'account catch-up')).toBe(1);
  if (carriesStopped) expect(countLogLines(fakeLog(), 'manual request catch-up')).toBe(reloads ? 2 : 1);
  if (starterId) {
    await waitFor(() => core.coordination.get(starterId).messages.some(letter => letter.from.threadId === threadId));
    expect(core.coordination.get(starterId).messages.find(letter => letter.from.threadId === threadId)?.text).toContain(': done');
  }
  if (pause) expect(pause.mock.calls.some(([id, reason]) => id === threadId && (reason ?? 'stop') === 'stop')).toBe(false);
  expect(countLogLines(fakeLog(), 'session/cancel')).toBe(!holds || ignoresCancel ? 1 : 0);
  expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(reloads || rejectsCancel ? 1 : 0);
  expect(countLogLines(fakeLog(), `image image/png ${attachment.data.length}`)).toBe(provider === 'opencode' || refusesInput ? 0 : 1);
  expect(current.messages.filter(message => message.role === 'user')).toHaveLength(priorTurns + (refusesInput ? 1 : 2));
  expect(core.composer.storage.get('inputs', threadId).value?.input.queued.map(item => item.id)).toEqual(refusesInput ? ['parallel-tools-follow-up'] : []);
}, 20_000);

test.each(['another tool finishes', 'the user sends now'])('ACP delivers queued input when %s during a working-folder check', async action => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const sendNow = action === 'the user sends now';
  const { id: turnId } = await client.call('turns.start', { threadId, prompt: sendNow ? '[parallel-tools]' : '[parallel-tools] [third-tool]' });
  const { accepted } = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'third-tool-follow-up', text: 'Use the new instructions', attachments: [] }] } } });
  expect(accepted).toBe(true);
  const folder = Promise.withResolvers<boolean>();
  const nextFolder = Promise.withResolvers<boolean>();
  const check = spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => folder.promise);
  if (!sendNow) check.mockImplementationOnce(() => nextFolder.promise);
  try {
    const first = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
    writeFileSync(`${logFile}.first`, 'ready');
    await first;
    writeFileSync(`${logFile}.second`, 'ready');
    await waitFor(() => check.mock.calls.length === 1);
    if (sendNow) {
      const record = core.composer.storage.get('inputs', threadId);
      const forced = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: record.revision, value: record.value, sendNow: true });
      expect(forced.accepted).toBe(true);
    } else {
      const completed = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
      writeFileSync(`${logFile}.third`, 'ready');
      await completed;
      await waitFor(() => check.mock.calls.length === 2);
      expect(fakeLog()).not.toContain('session/cancel');
      nextFolder.resolve(true);
    }
    await waitFor(() => core.journal.listTurns(threadId)[1]?.finishedAt != null);
    folder.resolve(true);
    expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['stopped', 'done']);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued ?? []).toEqual([]);
  } finally {
    folder.resolve(true);
    nextFolder.resolve(true);
    check.mockRestore();
  }
}, 20_000);

test.each([
  ['a manual grant during the working-folder check', 'default', false],
  ['a manual grant before the other tool finishes', 'default', true],
  ['a YOLO grant before the other tool finishes', 'yolo', true],
] as const)('ACP waits for the permitted tool after %s', async (_scenario, mode, beforeCompletion) => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, undefined, mode);
  const core = harness!.core;
  const prompt = '[parallel-tools] [third-tool] [third-tool-permission]' + (beforeCompletion ? ' [permission-before-second]' : '');
  const { id: turnId } = await client.call('turns.start', { threadId, prompt });
  const { accepted } = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'third-tool-follow-up', text: 'Use the new instructions', attachments: [] }] } } });
  expect(accepted).toBe(true);
  const folder = Promise.withResolvers<boolean>();
  const check = spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => folder.promise);
  const cancel = spyOn(AcpSession.prototype, 'cancelForQueuedInput');
  try {
    const first = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
    writeFileSync(`${logFile}.first`, 'ready');
    await first;
    const finishSecondTool = async () => {
      writeFileSync(`${logFile}.second`, 'ready');
      await waitFor(() => check.mock.calls.length === 1);
    };
    if (!beforeCompletion) await finishSecondTool();
    const requested = mode === 'yolo' ? null : client.next('permission.requested', request => request.threadId === threadId, 10_000);
    writeFileSync(`${logFile}.permission`, 'ready');
    if (requested !== null) await client.call('permissions.answer', { requestId: (await requested).id, decision: 'allow' });
    await waitFor(() => fakeLog().includes('third tool allowed'));
    if (beforeCompletion) await finishSecondTool();
    folder.resolve(true);
    await new Promise<void>(resolve => setImmediate(resolve));
    if (beforeCompletion) expect(cancel).not.toHaveReturnedWith(true);
    else expect(cancel).not.toHaveBeenCalled();

    writeFileSync(`${logFile}.third`, 'ready');
    await waitFor(() => core.journal.listTurns(threadId)[1]?.finishedAt != null);
    expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['stopped', 'done']);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued ?? []).toEqual([]);
  } finally {
    folder.resolve(true);
    check.mockRestore();
    cancel.mockRestore();
  }
}, 20_000);

test('ACP delivers queued input after two completed tools arrive in one write', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const { id: turnId } = await client.call('turns.start', { threadId, prompt: '[parallel-tools] [batched-tool-ends]' });
  await waitFor(() => fakeLog().includes('waiting for batched tools'));
  const { accepted } = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'batched-tool-follow-up', text: 'Use the new instructions', attachments: [] }] } } });
  expect(accepted).toBe(true);
  writeFileSync(`${logFile}.batch`, 'ready');
  await waitFor(() => core.journal.listMessages(threadId).filter(message => message.turnId === turnId)
    .flatMap(message => message.parts).filter(part => part.type === 'tool' && part.status === 'done').length === 2);
  await waitFor(() => core.journal.listTurns(threadId)[1]?.finishedAt != null);
  expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['stopped', 'done']);
  expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
  expect(core.composer.storage.get('inputs', threadId).value?.input.queued ?? []).toEqual([]);
}, 20_000);

test.each([
  ['a stop', '[cancel-notice]'],
  ['a queued message', '[cancel-notice]'],
  ['a stop racing an outage', '[failure-on-stop]'],
  ['a stop followed by a rejected prompt', '[failure-on-stop] [internal]'],
] as const)("Antigravity's notice after %s is not drawn as its answer", async (cause, directives) => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  core.providers.require('acp-fake').quirks = ['antigravity'];
  const prompt = `[tool] ${directives} working`;
  const { id: turnId } = await client.call('turns.start', { threadId, prompt });
  await waitFor(() => fakeLog().includes('waiting for cancel'));
  if (cause !== 'a queued message') expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
  else {
    const { accepted } = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
      value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'notice-follow-up', text: 'Use the new instructions', attachments: [] }] } } });
    expect(accepted).toBe(true);
  }
  await waitFor(() => core.journal.listTurns(threadId).at(-1)?.finishedAt != null && core.journal.listTurns(threadId).length === (cause === 'a queued message' ? 2 : 1));
  expect(core.journal.listTurns(threadId)[0]?.status).toBe('stopped');
  const text = core.journal.listMessages(threadId).filter(message => message.turnId === turnId && message.role === 'assistant')
    .flatMap(message => message.parts).map(part => part.type === 'text' ? part.text : '').join('');
  expect(text.trim()).toBe('working');
}, 20_000);

test.each([
  ['text', '[answer-on-gate]'], ['image', '[answer-on-gate] [image-answer]'],
  ['foreign text', '[answer-on-gate] [foreign-answer]'],
  ['native compaction', '[compacting]'], ['native compaction followed by another tool', '[compacting] [third-tool]'],
])('ACP handles %s at the queued-input boundary', async (output, directives) => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const { id: turnId } = await client.call('turns.start', { threadId, prompt: `[parallel-tools] [finish-on-gate] ${directives}` });
  const { accepted } = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'answer-follow-up', text: 'Use the new instructions', attachments: [] }] } } });
  expect(accepted).toBe(true);
  const folder = Promise.withResolvers<boolean>();
  const check = spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => folder.promise);
  try {
    const first = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
    writeFileSync(`${logFile}.first`, 'ready');
    await first;
    writeFileSync(`${logFile}.second`, 'ready');
    await waitFor(() => check.mock.calls.length === 1);
    const foreign = output === 'foreign text';
    if (output === 'text' || output === 'image' || foreign) {
      const answer = output === 'image'
        ? client.next('thread.activity', event => event.threadId === threadId && event.activity.tasks.some(task => task.text === 'Send image'), 10_000)
        : client.next('message.delta', event => event.threadId === threadId && event.text.includes('already streaming'), 10_000);
      writeFileSync(`${logFile}.answer`, 'ready');
      await answer;
    }
    folder.resolve(true);
    await new Promise<void>(resolve => setImmediate(resolve));
    const anotherTool = directives.includes('[third-tool]');
    if (anotherTool) {
      const completed = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
      writeFileSync(`${logFile}.third`, 'ready');
      await completed;
    } else if (!foreign) writeFileSync(`${logFile}.end`, 'ready');
    await waitFor(() => core.journal.listTurns(threadId)[1]?.finishedAt != null);
    expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual([anotherTool || foreign ? 'stopped' : 'done', 'done']);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(anotherTool || foreign ? 1 : 0);
  } finally {
    folder.resolve(true);
    check.mockRestore();
  }
}, 20_000);

test.each(['succeeds after a pause', 'fails after a pause', 'fails after a move'])('ACP rechecks queued delivery when the working-folder check %s', async change => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const { id: turnId } = await client.call('turns.start', { threadId, prompt: '[parallel-tools]' });
  const queued = [{ id: 'paused-after-cancel', text: 'Use the new instructions', attachments: [] }];
  const originalFolder = core.journal.getThread(threadId)!.cwd;
  const setPaused = async (paused: boolean) => {
    const { revision, value } = core.composer.storage.get('inputs', threadId);
    const input = value?.input ?? { text: '', attachments: [], queued, paused: false };
    const result = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: revision,
      value: { ...value, input: { ...input, paused } } });
    expect(result.accepted).toBe(true);
  };
  await setPaused(false);
  const folder = Promise.withResolvers<void>();
  const check = spyOn(threadCwd, 'ensureThreadCwd').mockImplementationOnce(() => folder.promise);
  try {
    const first = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
    writeFileSync(`${logFile}.first`, 'ready');
    await first;
    writeFileSync(`${logFile}.second`, 'ready');
    await waitFor(() => check.mock.calls.length === 1);
    expect(core.journal.getTurn(turnId)?.status).toBe('stopped');
    if (change === 'fails after a move') {
      const path = join(harness!.dataDir, 'elsewhere');
      mkdirSync(path);
      const project = await client.call('projects.add', { path });
      expect(await client.call('threads.move', { threadId, projectId: project.id })).toMatchObject({ cwd: path });
    } else await setPaused(true);
    if (change === 'succeeds after a pause') folder.resolve();
    else folder.reject(new threadCwd.ThreadCwdGone(threadId, originalFolder));
    if (change !== 'fails after a move') {
      await new Promise<void>(resolve => setImmediate(resolve));
      expect(core.journal.listTurns(threadId)).toHaveLength(1);
      const input = core.composer.storage.get('inputs', threadId).value?.input;
      expect(input).toMatchObject({ paused: true, queued });
      expect(input?.queued[0]?.request?.failed).toBeUndefined();
      expect(core.composer.storage.delivery(queued[0]!.id)).toBeNull();
      await setPaused(false);
    }
    await waitFor(() => core.journal.listTurns(threadId)[1]?.finishedAt != null || core.composer.storage.get('inputs', threadId).value?.input.paused === true);
    expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['stopped', 'done']);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
    expect(core.composer.storage.get('inputs', threadId).value?.input.queued ?? []).toEqual([]);
  } finally {
    folder.resolve();
    check.mockRestore();
  }
}, 20_000);

test('ACP compaction activity replayed on load does not block queued input', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  const core = harness!.core;
  const first = await startTurn(client, threadId, 'Create a session', 10_000);
  expect((await first.finished).status).toBe('done');
  const sessionId = core.journal.getThread(threadId)!.sessionId;
  expect(sessionId).not.toBeNull();
  writeFileSync(`${logFile}.replay-compaction`, 'ready');
  const { id: turnId } = await client.call('turns.start', { threadId, prompt: '[parallel-tools]' });
  const queued = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'after-replay', text: 'Use the new instructions', attachments: [] }] } } });
  expect(queued.accepted).toBe(true);
  const completed = client.next('turn.toolCompleted', event => event.turnId === turnId, 10_000);
  writeFileSync(`${logFile}.first`, 'ready');
  await completed;
  writeFileSync(`${logFile}.second`, 'ready');
  await waitFor(() => core.journal.listTurns(threadId)[2]?.finishedAt != null);
  expect(core.journal.listTurns(threadId).map(turn => turn.status)).toEqual(['done', 'stopped', 'done']);
  expect(countLogLines(fakeLog(), `loaded:${sessionId}`)).toBe(1);
  expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
  expect(countLogLines(fakeLog(), 'client advertises compaction summaries')).toBe(0);
}, 20_000);
