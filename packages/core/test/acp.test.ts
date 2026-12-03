import { spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import type { SessionNotification } from '@agentclientprotocol/sdk/unstable';
import type { ComposerRecord, ImageAttachment, MessagePart, PermissionMode, RpcEvents, Settings, WorkflowRun } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { hasComposerResult } from '../src/delegation/composer-results.ts';
import { createAcpDriver } from '../src/drivers/acp.ts';
import { runAcpLogin } from '../src/drivers/acp/login.ts';
import type { AcpSdk } from '../src/drivers/acp/protocol.ts';
import { AcpSession } from '../src/drivers/acp/session.ts';
import { toolOutputText } from '../src/drivers/acp/turn.ts';
import { sessionNotificationOf } from '../src/drivers/acp/updates.ts';
import { stderrLines } from '../src/drivers/lines.ts';
import { forgetProbes, getDriver, setDriver } from '../src/drivers/index.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { withVacantCheckout } from '../src/checkout-removal.ts';
import * as threadCwd from '../src/threads/cwd.ts';
import { CAPACITY_CONTINUE_PROMPT, CAPACITY_RETRY, STOP_DEADLINE } from '../src/threads/turn-attempts.ts';
import { echoThread, recordReadings, startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, countProcesses, expectBackgroundRecovery, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';
import { thrown } from './settle.ts';

/** The fake ACP agent: a real ACP process over stdio, run by bun. */
const FAKE_AGENT = fileURLToPath(new URL('./fixtures/acp-agent.ts', import.meta.url));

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
    if (provider === 'opencode-v2') restoreDriver = setDriver('acp', createAcpDriver({
      loadSdk: () => import('@agentclientprotocol/sdk/unstable'),
      agentShim: process.execPath,
    }));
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
  let turnId: string;
  if (starterId) {
    const child = await core.threads.spawns.spawn({ threadId: starterId, project: 'acp', prompt, requestId: 'first-acp-result' });
    threadId = child.thread.id;
    await client.call('threads.subscribe', { threadId });
    turnId = child.turnId;
  } else turnId = (await client.call('turns.start', { threadId, prompt })).id;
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

test.each([
  ['permission restart', 'acknowledged'], ['permission restart', 'rejected'], ['permission restart', 'capacity'], ['agent update', 'capacity'],
  ['core restart', 'acknowledged'], ['core restart', 'completed'], ['core restart', 'explicit stop'], ['core restart', 'explicit stop before acknowledgement'],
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
  ['core restart of a subagent', 'acknowledged'],
  ['core restart of a subagent followed by Stop', 'acknowledged'],
  ['core restart of a subagent followed by Stop while its team is paused', 'acknowledged'],
  ['core restart of a subagent followed by team Stop while paused', 'acknowledged'],
  ['core restart while delivering the subagent Stop result', 'acknowledged'],
  ['core restart while delivering the subagent Stop result to a paused team', 'acknowledged'],
  ['targeted subagent Stop', 'acknowledged after persistence rollback'],
  ['targeted subagent Stop before restart', 'acknowledged after persistence rollback'],
  ['targeted subagent Stop before restart', 'acknowledged with terminal persistence unavailable'],
  ['core restart of a subagent', 'acknowledged during handoff with terminal persistence unavailable'],
  ['core restart of a workflow step', 'acknowledged'],
  ['core restart of a workflow step followed by a queued goal', 'acknowledged'],
  ['core restart of a workflow step after goal admission', 'acknowledged'],
  ['core restart of a workflow step after prompt admission', 'acknowledged'],
  ['core restart of a workflow step after loop admission', 'acknowledged'],
  ['workflow step completion with a clean checkout', 'completed'],
  ['workflow step completion during checkout removal', 'completed'],
  ['workflow step completion during checkout removal followed by discard', 'completed'],
  ['core restart of a workflow step', 'acknowledged during handoff with terminal persistence unavailable'],
  ['core restart of a workflow step', 'completed with terminal persistence unavailable'],
  ['core restart of a paused workflow step', 'completed with terminal persistence unavailable'],
  ['core restart of a workflow step', 'explicit stop before acknowledgement with terminal persistence unavailable'],
  ['core restart', 'rejected with terminal persistence unavailable'],
  ['core restart', 'rejected with a blocked working-folder check'],
  ['direct Stop', 'explicit stop before acknowledgement'],
] as const)('ACP leaves the queue paused after cancellation during %s (%s)', async (interruption, outcome) => {
  const shutdown = Promise.withResolvers<void>();
  let client = await startCore({ warmProcessMinutes: 0 }, shutdown.resolve);
  const noLoad = interruption === 'core restart without session/load';
  const lateStop = interruption === 'core restart with late Stop';
  const switchAgain = interruption === 'core restart after switching away again';
  const switchAway = interruption === 'core restart after switching away' || switchAgain;
  const switchBack = interruption === 'core restart after switching back' || switchAgain;
  const restartAfterStop = interruption.startsWith('core restart while delivering the subagent Stop result');
  const restartPausedTeam = interruption === 'core restart while delivering the subagent Stop result to a paused team';
  const targetedStop = interruption.startsWith('targeted subagent Stop');
  const restartTargetedStop = interruption === 'targeted subagent Stop before restart';
  const subagent = interruption.startsWith('core restart of a subagent') || restartAfterStop || targetedStop;
  const stopPausedTeam = interruption === 'core restart of a subagent followed by team Stop while paused';
  const stopWhilePaused = stopPausedTeam || interruption === 'core restart of a subagent followed by Stop while its team is paused';
  const stopFollowUp = interruption.startsWith('core restart of a subagent followed by Stop') || restartAfterStop || stopPausedTeam;
  const restartGoal = interruption === 'core restart of a workflow step after goal admission';
  const restartLoop = interruption === 'core restart of a workflow step after loop admission';
  const restartPrompt = interruption === 'core restart of a workflow step after prompt admission' || restartLoop;
  const removingCheckout = interruption.startsWith('workflow step completion during checkout removal');
  const discardDuringRemoval = interruption.endsWith('checkout removal followed by discard');
  const checkout = interruption === 'workflow step completion with a clean checkout' || removingCheckout;
  const queuedGoal = interruption === 'core restart of a workflow step followed by a queued goal' || restartGoal;
  const pausedWorkflow = interruption === 'core restart of a paused workflow step';
  const workflow = interruption.startsWith('core restart of a workflow step') || pausedWorkflow || checkout ? await acpWorkflowStep(client, checkout) : undefined;
  if (noLoad) process.env['ACP_FAKE_NO_LOAD'] = '1';
  const threadId = workflow?.threadId ?? await (subagent ? acpSubagent(client) : acpThread(client));
  const first = harness!;
  let { core } = first;
  const capacity = outcome === 'capacity';
  const completed = outcome.startsWith('completed');
  const rejected = outcome.startsWith('rejected');
  const unavailable = outcome.endsWith('terminal persistence unavailable');
  const reportsUsage = completed || (unavailable && !rejected);
  const explicitStop = outcome.startsWith('explicit stop');
  const { accountId } = core.threads.require(threadId);
  const otherAccountId = 'second-account';
  if (switchAway || switchBack) {
    core.journal.putAccount({ ...core.accounts.require(accountId), id: otherAccountId, label: 'Other ACP' });
    await (await startTurn(client, threadId, 'Earlier answer on the original account')).finished;
  }
  const previousTurns = core.journal.listTurns(threadId).length;
  const originalSession = core.threads.require(threadId).sessionId;
  if (capacity) Object.assign(core.providers.require('acp-fake'), { quirks: ['antigravity'] });
  const directive = capacity ? ' [capacity-on-cancel]' : rejected ? ' [error-on-cancel]'
    : completed ? ' [ignore-cancel] [finish-on-gate]'
    : outcome === 'explicit stop' ? ' [ignore-cancel] [finish-on-gate]' : '';
  const prompt = `[parallel-tools] [confirm-on-gate]${directive}${reportsUsage ? ' [usage]' : ''} Original request before the restart`;
  const { id } = await client.call('turns.start', { threadId, prompt });
  if (workflow) expect(core.workflows.get(workflow.rootId, workflow.runId).status).toBe('running');
  if (!noLoad) await waitFor(() => core.threads.require(threadId).sessionId !== null);
  const queued = [{ id: 'permission-race-follow-up', text: reportsUsage ? 'Queued after the mode change [usage]' : 'Queued after the mode change', attachments: [] }];
  const setPaused = async (paused: boolean, entries = queued) => {
    const current = core.composer.storage.get('inputs', threadId);
    const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: current.revision,
      value: { input: { text: '', attachments: [], paused, queued: entries } } });
    expect(saved.accepted).toBe(true);
  };
  await setPaused(false);
  writeFileSync(`${logFile}.first`, 'ready');
  writeFileSync(`${logFile}.second`, 'ready');
  await waitFor(() => fakeLog().includes('session/cancel'));
  if (noLoad) expect(core.threads.require(threadId).sessionId).toBeNull();
  if (queuedGoal) queued[0]!.text = '/goal Read the follow-up';
  if (restartLoop) queued[0]!.text = '/loop 1x Read the follow-up';
  await setPaused(true);
  if (workflow && pausedWorkflow) {
    const paused = await client.call('workflows.control', { threadId: workflow.rootId, runId: workflow.runId, action: 'pause' });
    expect(paused.status).toBe('paused');
  }
  const stop = spyOn(core.threads.runner.handles.get(threadId)!, 'stop');
  const duringHandoff = outcome === 'acknowledged during handoff with terminal persistence unavailable' || (explicitStop && unavailable);
  const blockedFolderCheck = outcome === 'rejected with a blocked working-folder check';
  const retrySettlement = unavailable || outcome === 'acknowledged after persistence rollback';
  const rolledBack = Promise.withResolvers<void>();
  const checkingFolder = Promise.withResolvers<void>();
  const folder = Promise.withResolvers<boolean>();
  const check = blockedFolderCheck ? spyOn(threadCwd, 'folderPresent').mockImplementationOnce(() => {
    checkingFolder.resolve();
    return folder.promise;
  }) : undefined;
  const checkoutReserved = Promise.withResolvers<void>();
  const releaseCheckout = Promise.withResolvers<void>();
  const removeCheckout = core.worktrees.remove.bind(core.worktrees);
  const remove = removingCheckout ? spyOn(core.worktrees, 'remove').mockImplementation(async (...args) => {
    if (args[0] === threadId) await withVacantCheckout(core, args[1], args[2].path, async () => {
      checkoutReserved.resolve();
      await releaseCheckout.promise;
    }, [], threadId);
    return removeCheckout(...args);
  }) : undefined;
  const putTurn = core.journal.putTurn.bind(core.journal);
  let handoff: unknown;
  let terminalWrites = 0;
  const persist = retrySettlement || blockedFolderCheck ? spyOn(core.journal, 'putTurn').mockImplementation(turn => {
    if (turn.id === id && (turn.status === 'stopped' || turn.status === 'error' || turn.status === 'done')) {
      terminalWrites += 1;
      if (retrySettlement && (terminalWrites === 1 || unavailable)) {
        rolledBack.resolve();
        throw new Error('injected terminal write failure');
      }
    }
    putTurn(turn);
  }) : undefined;
  let restartCore: Promise<void> | undefined;
  if (interruption === 'permission restart') {
    const refusal = `${logFile}.refuse-mode`;
    writeFileSync(refusal, 'ready');
    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    await waitFor(() => stop.mock.calls.length > 0);
    rmSync(refusal);
  } else if (interruption === 'agent update') {
    spyOn(core.updates, 'wantsPause').mockReturnValueOnce(true);
    expect(core.threads.runner.requestPause(threadId, 'acp-fake')).toBe(true);
    await waitFor(() => stop.mock.calls.length > 0);
  } else if ((retrySettlement && !targetedStop) || blockedFolderCheck) {
    const restart = async () => {
      if (switchAway || switchBack) await client.call('threads.update', { threadId, accountId: otherAccountId });
      if (switchBack) expect(await client.call('threads.update', { threadId, accountId, requireSavedSession: true })).toMatchObject({ sessionId: originalSession });
      if (switchAgain) await client.call('threads.update', { threadId, accountId: otherAccountId });
      const deadline = { ...STOP_DEADLINE };
      try {
        // An agent still answering over stdio needs time to report cancellation.
        if (unavailable || blockedFolderCheck) Object.assign(STOP_DEADLINE, { ms: duringHandoff ? 2_000 : 20, forceMs: 20 });
        expect(core.requestHandoffShutdown(0)).toBe('accepted');
      } finally { Object.assign(STOP_DEADLINE, deadline); }
      if (lateStop) expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
      await shutdown.promise;
      if (unavailable || blockedFolderCheck) expect(core.journal.getTurn(id)?.status).toBe('running');
      handoff = core.journal.getSetting('restart-handoff');
      if (blockedFolderCheck) await core.drain(0);
      await closeForHandoff(first);
    };
    restartCore = duringHandoff ? restart() : (blockedFolderCheck ? checkingFolder.promise : rolledBack.promise).then(restart);
  } else if (checkout || targetedStop) {
    // Let the turn finish on its own while the composer is paused.
  } else if (interruption === 'core restart' || subagent || workflow) {
    restartCore = closeForHandoff(first);
    await waitFor(() => stop.mock.calls.length > 0);
    if (explicitStop) expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
  } else expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
  if (explicitStop && unavailable) expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
  writeFileSync(`${logFile}.end`, 'ready');
  let next: TestCore | undefined;
  let last: TestCore | undefined;
  try {
    if (targetedStop) {
      await rolledBack.promise;
      const rootId = core.threads.require(threadId).parentThreadId!;
      const settling = Promise.withResolvers<void>();
      const settle = restartTargetedStop && !unavailable
        ? spyOn(core.delegation.worktrees, 'settle').mockReturnValueOnce(settling.promise) : undefined;
      try {
        expect(await client.call('delegation.stop', { threadId: rootId, agentId: threadId })).toEqual({ stopped: 1 });
        if (!unavailable) await waitFor(() => core.journal.getTurn(id)?.finishedAt != null);
        if (restartTargetedStop) {
          const draining = core.drain(0);
          if (unavailable) core.journal.db.query("UPDATE delegation_messages SET status = 'received', data = json_set(data, '$.status', 'received') WHERE root_id = ? AND sender_id = ?").run(rootId, threadId);
          await draining;
          await first.server.stop();
          const closing = first.core.close();
          try { await waitFor(() => core.stopping); }
          finally { settling.resolve(); await closing; }
          last = await startTestCore({ dataDir: first.dataDir });
          core = last.core;
          if (unavailable) {
            expect(core.delegation.config(rootId)).toMatchObject({ paused: true, pausedBy: 'restart' });
            client = await last.connect();
            await client.call('delegation.configure', { threadId: rootId, config: { ...core.delegation.config(rootId), paused: false } });
          }
        }
      } finally { settling.resolve(); settle?.mockRestore(); }
      const letters = () => core.journal.db.query('SELECT request_id FROM delegation_messages WHERE sender_id = ? AND request_id = ?').all(threadId, `result:${id}`);
      expect(core.journal.getTurn(id)).toMatchObject({ status: 'stopped' });
      expect(core.journal.getTurn(id)?.execution?.queuedInputSession).toBeUndefined();
      expect(core.delegation.get(rootId).settlement).toBe('settled');
      if (restartTargetedStop) await waitFor(() => letters().length > 0);
      expect(letters()).toHaveLength(1);
      return;
    }
    if (restartCore !== undefined) {
      await restartCore;
      if (blockedFolderCheck) {
        folder.resolve(true);
        await waitFor(() => first.core.scheduler.state().running.length === 0);
      }
      next = await startTestCore({ dataDir: first.dataDir });
      core = next.core;
      client = await next.connect();
    } else await waitFor(() => core.journal.getTurn(id)?.finishedAt != null);
    if (retrySettlement || blockedFolderCheck) await waitFor(() => !core.journal.getSetting('restart-handoff'));
    expect(core.journal.getTurn(id)?.status).toBe(completed && !lateStop ? 'done' : capacity ? 'error' : 'stopped');
    expect(core.composer.storage.get('inputs', threadId).value?.input).toMatchObject({ paused: true, queued });
    if (workflow) expect(core.workflows.get(workflow.rootId, workflow.runId).nodes[0]?.instances[0]?.status).toBe(completed ? 'done' : explicitStop ? 'stopped' : 'running');
    expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 1);
    const execution = core.journal.getTurn(id)?.execution;
    expect(execution?.queuedInputSession).toEqual(outcome.startsWith('acknowledged') ? expect.any(String) : undefined);
    expect(execution?.queuedInputInterrupted).toBe(rejected || capacity ? true : undefined);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(previousTurns + 1);
    expect(countLogLines(fakeLog(), 'session/cancel')).toBe(1);
    expect(core.threads.runner.retryOf(threadId)).toBeNull();
    if (noLoad && !completed) expect(core.threads.require(threadId)).toMatchObject({ sessionId: execution?.queuedInputSession });
    if (reportsUsage && unavailable) {
      expect(core.journal.getTurn(id)?.usage).toMatchObject({
        inputTokens: 8, outputTokens: 4, cacheReadTokens: 2, cacheWriteTokens: 0, buckets: 1, costUsdEquivalent: 0.0042,
      });
    }
    // Older cores understand interruption and can still read the rest of the handoff.
    if (lateStop || (explicitStop && unavailable)) expect(handoff).toMatchObject({ turns: [] });
    else if (completed && unavailable) expect(handoff).toMatchObject({
      turns: [expect.objectContaining({ turnId: id, queuedInput: expect.objectContaining({ queuedInputInterrupted: true }) })],
    });
    if (unavailable) expect(terminalWrites).toBeGreaterThan(1);
    else if (retrySettlement) expect(terminalWrites).toBe(2);
    else if (blockedFolderCheck) expect(terminalWrites).toBe(0);

    if (checkout) {
      const worktree = core.delegation.worktrees.get(threadId)!;
      if (removingCheckout) {
        await checkoutReserved.promise;
        expect(core.worktrees.reservations.holder(worktree.path)).toBe(worktree.path);
        await setPaused(false);
        const checked = Promise.withResolvers<void>();
        const off = core.bus.onCommitted((name, payload) => {
          if (name === 'composer.updated' && (payload as ComposerRecord).id === threadId && (payload as ComposerRecord).value?.input.paused) checked.resolve();
        });
        try {
          await Promise.race([checked.promise, Bun.sleep(100)]);
          expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 1);
          if (discardDuringRemoval) await setPaused(false, []);
        } finally { off(); releaseCheckout.resolve(); }
        if (discardDuringRemoval) {
          await core.delegation.worktrees.settle(threadId);
          expect(core.composer.storage.get('inputs', threadId).value?.input.queued).toEqual([]);
          expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 1);
          return;
        }
      } else {
        await waitFor(() => core.delegation.worktrees.get(threadId)?.state === 'removed');
        expect(existsSync(worktree.path)).toBe(false);
        await setPaused(false);
      }
      await waitFor(() => core.journal.listTurns(threadId)[previousTurns + 1]?.status === 'done'
        || core.composer.storage.get('inputs', threadId).value?.input.paused === true);
      expect(core.journal.listTurns(threadId)[previousTurns + 1]?.status).toBe('done');
      return;
    }
    if (workflow && restartPrompt) {
      const hold = spyOn(core.updates, 'holds').mockImplementation(provider => provider === 'acp-fake');
      try {
        await setPaused(false);
        await waitFor(() => core.composer.storage.get('inputs', threadId).value?.input.queued.length === 0);
        if (restartLoop) await waitFor(() => core.activity.get(threadId).loop?.history?.[0]?.status === 'running');
        const admitted = core.journal.listTurns(threadId).at(-1)!;
        expect(admitted).toMatchObject({ status: 'queued', startedAt: null });
        await closeForHandoff(next!);
        last = await startTestCore({ dataDir: first.dataDir });
        core = last.core;
        await waitFor(() => ['done', 'error', 'stopped'].includes(core.journal.getTurn(admitted.id)?.status ?? ''));
        expect(core.journal.getTurn(admitted.id)?.status).toBe('done');
        expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 2);
        const messages = [...core.journal.walkTurnMessages(threadId, admitted.id)];
        expect(messages.find(message => message.role === 'user')?.parts).toEqual([
          expect.objectContaining({ type: 'text', text: expect.stringContaining(restartLoop ? '/loop Read the follow-up' : queued[0]!.text) }),
        ]);
        if (restartLoop) expect(core.activity.get(threadId).loop).toMatchObject({
          status: 'complete', iterations: 1, history: [{ turnId: admitted.id, status: 'done' }],
        });
        expect(core.workflows.get(workflow.rootId, workflow.runId).status).toBe('done');
      } finally { hold.mockRestore(); }
      return;
    }
    if (workflow && restartGoal) {
      const closing = Promise.withResolvers<Promise<void>>();
      const off = core.bus.onCommitted((name, payload) => {
        const record = payload as ComposerRecord;
        if (name === 'composer.updated' && record.id === threadId && record.value?.input.queued.length === 0) {
          off();
          closing.resolve(closeForHandoff(next!));
        }
      });
      try {
        await setPaused(false);
        await closing.promise;
      } finally { off(); }
      last = await startTestCore({ dataDir: first.dataDir });
      core = last.core;
      expect(core.activity.get(threadId).goal).toMatchObject({ status: 'paused', iterations: 0 });
      expect(core.workflows.get(workflow.rootId, workflow.runId)).toMatchObject({ status: 'running', nodes: [{ instances: [{ status: 'running' }] }] });
      expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 1);
      client = await last.connect();
      await client.call('threads.activity.control', { threadId, kind: 'goal', action: 'resume' });
      await waitFor(() => core.workflows.get(workflow.rootId, workflow.runId).status === 'done');
      return;
    }
    if (stopFollowUp) {
      const rootId = core.threads.require(threadId).parentThreadId!;
      const letters = () => (core.journal.db.query('SELECT data FROM delegation_messages WHERE sender_id = ? AND request_id = ?').all(threadId, `result:${id}`) as { data: string }[])
        .map(row => JSON.parse(row.data));
      expect(letters()).toEqual([]);
      if (restartAfterStop) {
        const settling = Promise.withResolvers<void>();
        const settle = spyOn(core.delegation.worktrees, 'settle').mockReturnValueOnce(settling.promise);
        try {
          expect(await client.call('delegation.stop', { threadId: rootId, agentId: threadId })).toEqual({ stopped: 1 });
          expect(letters()).toEqual([]);
          const closing = restartPausedTeam ? (async () => {
            const draining = core.drain(0);
            core.journal.db.query("UPDATE delegation_messages SET status = 'received', data = json_set(data, '$.status', 'received') WHERE root_id = ? AND sender_id = ?").run(rootId, threadId);
            await draining;
            await next!.server.stop();
            await core.close();
          })() : closeForHandoff(next!);
          await waitFor(() => core.stopping);
          settling.resolve();
          await closing;
        } finally { settling.resolve(); settle.mockRestore(); }
        last = await startTestCore({ dataDir: first.dataDir });
        core = last.core;
        client = await last.connect();
        if (restartPausedTeam) {
          expect(core.delegation.config(rootId)).toMatchObject({ paused: true, pausedBy: 'restart' });
          expect(letters()).toEqual([]);
          await client.call('delegation.configure', { threadId: rootId, config: { ...core.delegation.config(rootId), paused: false } });
        }
        await waitFor(() => letters().length > 0);
      } else {
        const config = core.delegation.config(rootId);
        if (stopWhilePaused) core.journal.setSetting(`delegation:${rootId}`, { ...config, paused: true, pausedBy: 'restart' });
        expect(await client.call('delegation.stop', { threadId: rootId, ...(!stopPausedTeam ? { agentId: threadId } : {}) })).toEqual({ stopped: 1 });
        if (stopWhilePaused) {
          expect(hasComposerResult(core, id)).toBe(!stopPausedTeam);
          expect(letters()).toEqual([]);
          await client.call('delegation.configure', { threadId: rootId, config });
          if (!stopPausedTeam) await waitFor(() => letters().length > 0);
        }
      }
      expect(letters()).toEqual(stopPausedTeam ? [] : [expect.objectContaining({ origin: 'result', to: { coreId: 'local', threadId: rootId } })]);
      await setPaused(true, []);
      expect(letters()).toHaveLength(stopPausedTeam ? 0 : 1);
      expect(core.journal.listTurns(threadId)).toHaveLength(previousTurns + 1);
      return;
    }
    if (workflow && pausedWorkflow) {
      await waitFor(() => core.workflows.get(workflow.rootId, workflow.runId).delivered === true);
      expect(core.workflows.get(workflow.rootId, workflow.runId)).toMatchObject({ status: 'done', delivered: true, nodes: [{ status: 'done' }] });
    }
    if (workflow && queuedGoal) {
      const statuses: string[] = [];
      const off = core.bus.onCommitted((name, payload) => {
        if (name === 'workflows.changed' && (payload as RpcEvents['workflows.changed']).threadId === workflow.rootId) {
          statuses.push(core.workflows.get(workflow.rootId, workflow.runId).status);
        }
      });
      try {
        await setPaused(false);
        await waitFor(() => core.journal.listTurns(threadId)[previousTurns + 1]?.status === 'done');
        expect(statuses).not.toContain('failed');
        expect(core.composer.storage.get('inputs', threadId).value?.input.queued).toEqual([]);
      } finally { off(); }
      return;
    }
    if (switchAway) {
      expect(core.threads.require(threadId)).toMatchObject({ accountId: otherAccountId, sessionId: null });
      expect(core.threads.accountSessions.saved(threadId, accountId)?.after.turnId).toBe(id);
      const restored = await client.call('threads.update', { threadId, accountId, requireSavedSession: true });
      expect(restored.sessionId).toBe(originalSession);
    }
    await setPaused(false);
    await waitFor(() => core.journal.listTurns(threadId)[previousTurns + 1]?.status === 'done');
    if (workflow) await waitFor(() => core.workflows.get(workflow.rootId, workflow.runId).status === 'done');
    if (reportsUsage) expect(core.journal.listTurns(threadId)[previousTurns + 1]?.usage?.costUsdEquivalent).toBeCloseTo(0.0042, 10);
    if (noLoad) {
      const thread = await client.call('threads.get', { threadId });
      const answer = thread.messages.at(-1)?.parts.find(part => part.type === 'text');
      const text = answer?.type === 'text' ? answer.text : '';
      expect(text).toContain('<conversation-history>');
      expect(text).toContain('Original request before the restart');
    }
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(previousTurns + 2);
    if (switchAway || switchBack) expect(fakeLog()).not.toContain('account catch-up');
    expect(countLogLines(fakeLog(), 'replayed interrupted prompt')).toBe(noLoad || (completed && !lateStop) ? 0 : 1);
    expect(setModeCount('plan')).toBe(interruption === 'permission restart' ? 1 : 0);
  } finally {
    folder.resolve(true);
    releaseCheckout.resolve();
    remove?.mockRestore();
    check?.mockRestore();
    persist?.mockRestore();
    await last?.stop();
    await next?.stop();
  }
}, 20_000);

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

async function closeForHandoff(current: TestCore): Promise<void> {
  await current.core.threads.handoff.begin(0);
  await current.core.drain();
  await current.server.stop();
  await current.core.close();
}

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

let harness: TestCore | null = null;
let logFile = '';
let restoreDriver: (() => void) | null = null;
let unsubscribeWorkflow: (() => void) | null = null;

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

afterEach(async () => {
  // Closing the core can settle the workflow a timed-out test is still awaiting.
  unsubscribeWorkflow?.();
  unsubscribeWorkflow = null;
  const open = harness;
  harness = null;
  delete process.env['ACP_FAKE_LOG'];
  delete process.env['ACP_FAKE_NO_MODES'];
  delete process.env['ACP_FAKE_REFUSE_MODES'];
  delete process.env['ACP_FAKE_MODE_OPTION'];
  delete process.env['ACP_FAKE_LATE_MODEL'];
  delete process.env['ACP_FAKE_REFUSE_SMART'];
  delete process.env['ACP_FAKE_HANG_SMART'];
  delete process.env['ACP_FAKE_NO_IMAGES'];
  delete process.env['ACP_FAKE_VIBE'];
  delete process.env['ACP_FAKE_HANG_INIT'];
  delete process.env['ACP_FAKE_EXIT_AT_START'];
  delete process.env['ACP_FAKE_FORGET'];
  delete process.env['ACP_FAKE_NO_LOAD'];
  delete process.env['ACP_FAKE_LOAD_AUTH'];
  delete process.env['ACP_FAKE_LOAD_BROKEN'];
  delete process.env['ACP_FAKE_COST_PER_PROCESS'];
  delete process.env['ACP_FAKE_OPENCODE2'];
  try {
    if (open !== null) await open.stop();
  } finally {
    restoreDriver?.();
    restoreDriver = null;
  }
});

/**
 * The real SDK with one seam: the `session/update` handler the driver registers
 * is kept, so a test can hand it a notification at a moment the fake agent
 * cannot reach through the wire, such as between two turns of a warm session.
 * Everything else, the agent process included, stays exactly what it was.
 */
async function sdkWithUpdateSeam(): Promise<{ sdk: AcpSdk; send: (notification: SessionNotification) => void }> {
  const real = await import('@agentclientprotocol/sdk/unstable');
  let handler: ((context: { params: unknown }) => void) | null = null;
  let parse: (params: unknown) => unknown = (params) => params;
  const sdk = {
    ...real,
    client: (options?: Parameters<typeof real.client>[0]) => {
      const app = real.client(options);
      const register = app.onNotification.bind(app);
      app.onNotification = ((method: string, ...given: unknown[]) => {
        if (method === 'session/update') {
          // `(method, handler)`, or `(method, params parser, handler)`.
          handler = given.at(-1) as (context: { params: unknown }) => void;
          if (given.length > 1) parse = given[0] as (params: unknown) => unknown;
        }
        return (register as (...args: unknown[]) => typeof app)(method, ...given);
      }) as typeof app.onNotification;
      return app;
    },
  } as unknown as AcpSdk;
  return {
    sdk,
    send: (notification) => {
      if (handler === null) throw new Error('the driver registered no session/update handler');
      handler({ params: parse(notification) });
    },
  };
}

async function startCore(settings?: Partial<Settings>, onShutdown?: () => void): Promise<CoreClient> {
  const started = await startTestCore({ settings, onShutdown });
  harness = started;
  logFile = join(started.dataDir, 'acp-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake agent.
  process.env['ACP_FAKE_LOG'] = logFile;
  return started.connect();
}

function fakeLog(): string {
  return readScriptedLog(logFile);
}

/** A user descriptor for the fake agent: `protocol: "acp"`, launched as `bun <fixture>`. */
function writeDescriptor(dataDir: string, images = true): void {
  writeScriptedProvider(dataDir, FAKE_AGENT, {
    id: 'acp-fake',
    schemaVersion: 1,
    name: 'Fake ACP agent',
    shortName: 'AcpFake',
    protocol: 'acp',
    roots: ['{isolationDir}'],
    auth: { kind: 'none' },
    // One model, like OpenCode's shipped descriptor: the agent owns the list,
    // and `providers.probe` is the only way to learn the rest.
    models: [{ id: 'default', name: 'Agent default', default: true }],
    capabilities: {
      approvals: true,
      hooks: false,
      checkpoint: false,
      images,
      planMode: false,
      resume: true,
    },
  });
}

async function acpAccount(client: CoreClient, projectPath?: string): Promise<{ dataDir: string; projectId: string; accountId: string }> {
  const dataDir = harness?.dataDir ?? '';
  writeDescriptor(dataDir);
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'acp-fake' && provider.available)).toBe(true);

  const project = await client.call('projects.add', { path: projectPath ?? dataDir, name: 'acp' });
  const account = await client.call('accounts.add', {
    providerId: 'acp-fake',
    label: 'Fake',
    useDefaultLocation: true,
  });
  return { dataDir, projectId: project.id, accountId: account.id };
}

async function acpThread(client: CoreClient, model?: string, permissionMode?: PermissionMode, projectPath?: string): Promise<string> {
  const { projectId, accountId } = await acpAccount(client, projectPath);
  // A model the descriptor does not carry is only accepted once the agent has
  // listed it, which is what the picker does before it offers it.
  if (model !== undefined && model !== 'default') {
    await client.call('providers.probe', { providerId: 'acp-fake', accountId });
  }
  const project = { id: projectId };
  const account = { id: accountId };
  const thread = await client.call('threads.create', {
    projectId: project.id,
    providerId: 'acp-fake',
    accountId: account.id,
    title: 'acp thread',
    ...(model === undefined ? {} : { model }),
    ...(permissionMode === undefined ? {} : { permissionMode }),
  });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

async function acpSubagent(client: CoreClient): Promise<string> {
  const { accountId } = await acpAccount(client);
  const { threadId } = await echoThread(harness!, client, 'Parent');
  await client.call('delegation.configure', { threadId, config: {
    ...harness!.core.delegation.config(threadId),
    profiles: [{ id: 'acp', name: 'ACP', providerId: 'acp-fake', accountId, model: 'default', effort: null }],
  } });
  const { thread } = await client.call('delegation.spawn', { threadId, profileId: 'acp', task: 'First delegated turn', requestId: 'acp-subagent' });
  await waitFor(() => harness!.core.threads.require(thread.id).archived);
  return thread.id;
}

async function acpWorkflowStep(client: CoreClient, worktree = false): Promise<{ rootId: string; runId: string; threadId: string }> {
  const h = harness!;
  const path = worktree ? join(h.dataDir, 'git-project') : undefined;
  if (path) {
    mkdirSync(path);
    for (const args of [['init', '-q'], ['-c', 'user.name=Boite test', '-c', 'user.email=test@boite.invalid', 'commit', '-q', '--allow-empty', '-m', 'fixture']]) {
      const git = Bun.spawnSync(['git', ...args], { cwd: path, stderr: 'pipe' });
      if (!git.success) throw new Error(git.stderr.toString());
    }
  }
  const { accountId, projectId } = await acpAccount(client, path);
  const rootId = worktree ? (await client.call('threads.create', {
    projectId, providerId: 'echo', accountId: (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!.id,
    title: 'Workflow parent',
  })).id : (await echoThread(h, client, 'Workflow parent')).threadId;
  await client.call('delegation.configure', { threadId: rootId, config: {
    ...h.core.delegation.config(rootId),
    profiles: [{ id: 'acp', name: 'ACP', providerId: 'acp-fake', accountId, model: 'default', effort: null }],
  } });
  const run = await client.call('workflows.start', { threadId: rootId, requestId: 'acp-workflow', plan: {
    name: 'ACP workflow', steps: [{ id: 'step', profile: 'acp', task: 'First attempt [internal]', worktree }],
  } });
  // Settlement may already have committed by the time the start reply arrives.
  let settled = h.core.workflows.get(rootId, run.id);
  if (settled.finishedAt === null) {
    const finished = Promise.withResolvers<WorkflowRun>();
    const off = h.core.bus.onCommitted((name, payload) => {
      if (name !== 'workflows.changed') return;
      const change = payload as RpcEvents['workflows.changed'];
      if (change.threadId !== rootId || change.runId !== run.id) return;
      const current = h.core.workflows.get(rootId, run.id);
      if (current.finishedAt !== null) finished.resolve(current);
    });
    unsubscribeWorkflow = off;
    try {
      settled = await finished.promise;
    } finally {
      off();
      unsubscribeWorkflow = null;
    }
  }
  expect(settled.status).toBe('failed');
  const threadId = settled.nodes[0]!.instances[0]!.threadId!;
  if (worktree) {
    // An explicit follow-up opens the managed checkout before starting ACP.
    await h.core.delegation.worktrees.enter(threadId);
  }
  return { rootId, runId: run.id, threadId };
}

/** A fresh core with one ACP thread on it, the opening of most tests here. */
async function startThread(
  settings?: Partial<Settings>,
  ...thread: [model?: string, permissionMode?: PermissionMode]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await acpThread(client, ...thread) };
}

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

/** Everything the core logged on this connection, as `<level> <message>` lines. */
function collectLogs(client: CoreClient): string[] {
  const lines: string[] = [];
  client.on('core.log', (entry) => {
    lines.push(`${entry.level} ${entry.message}`);
  });
  return lines;
}

/** How many times the fake was told to switch to a given mode. */
function setModeCount(modeId: string): number {
  return countLogLines(fakeLog(), `set_mode ${modeId}`);
}

/** How many times a given `<configId> <value>` pair was set on the fake. */
function configCount(pair: string): number {
  return countLogLines(fakeLog(), `set_config_option ${pair}`);
}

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

  test('a compaction empties the context meter at once and the next reading fills it before the turn ends', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    const { finished } = await startTurn(client, threadId, '[compact-usage]', 20000);

    await waitFor(() => fakeLog().includes('compacted'));
    // The pre-compaction reading (150 of 200) no longer describes what the agent holds.
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });

    writeFileSync(`${logFile}.measure`, 'ready');
    await waitFor(() => fakeLog().includes('measured'));
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending !== true);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 40, window: 200 });

    await waitFor(() => fakeLog().includes('repatched'));
    writeFileSync(`${logFile}.end`, 'ready');
    expect((await finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 40, window: 200 });
    // The pre-compaction 150 never reaches the meter, and the compaction's later patch does not empty it again.
    expect(readings).toEqual(['pending', 40]);
  });

  test.each(['late-usage', 'idle-compact'])('between turns, a compaction and the reading after it move the meter (%s)', async (directive) => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const prompt = directive === 'late-usage' ? '[compact-quiet] [late-usage]' : '[usage] [idle-compact]';
    expect((await (await startTurn(client, threadId, prompt, 20000)).finished).status).toBe('done');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    if (directive === 'late-usage') expect(context()).toMatchObject({ tokens: 0, window: 200, pending: true });
    else expect(context()?.pending).toBeUndefined();
    writeFileSync(`${logFile}.later`, 'ready');
    if (directive === 'idle-compact') {
      await waitFor(() => fakeLog().includes('idle-compacted'));
      await waitFor(() => context()?.pending === true);
      expect(context()).toMatchObject({ tokens: 0, window: 200 });
      writeFileSync(`${logFile}.later-measure`, 'ready');
    }
    await waitFor(() => fakeLog().includes('late-measured'));
    await waitFor(() => context()?.pending !== true);
    expect(context()).toMatchObject({ tokens: 70, window: 200 });
  });

  test('a compaction between turns still moves the meter after a permission mode change', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[usage] [idle-compact]', 20000)).finished).status).toBe('done');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    expect(context()?.pending).toBeUndefined();
    // Same agent, same conversation: the mode is no reason to drop what it reports.
    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('idle-compacted'));
    await waitFor(() => context()?.pending === true);
    expect(context()).toMatchObject({ tokens: 0, window: 200 });
  });

  test('a model change while the meter is pending keeps no window of the old model on a warm session', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    // The agent compacts between turns: the session keeps that window for the next turn's first reading.
    await runTurn(client, threadId, '[usage] [idle-compact]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: null });
    await runTurn(client, threadId, '[usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: null });
  });

  test('a session taken back on its account under another model keeps no window of the model it was measured on', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    await runTurn(client, threadId, '[usage] [idle-compact]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    const back = await client.call('threads.update', { threadId, accountId, model: 'fake-smart', requireSavedSession: true });
    expect(back.sessionId).not.toBeNull();
    expect(back.context).toMatchObject({ pending: true, window: null });
    await runTurn(client, threadId, '[usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: null });
  });

  test('a turn that settles after its account was left keeps the model its window was measured on for the switch back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[compact-quiet] [child-usage]', 20000);
    // The agent logs before the core has read what it sent: wait for the meter itself.
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    const back = await client.call('threads.update', { threadId, accountId, model: 'fake-smart', requireSavedSession: true });
    expect(back.context).toMatchObject({ pending: true, window: null });
  });

  test('a turn of a session the thread left and came back from fresh does not fill the new session\'s meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '[child-usage] [usage]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    expect((await client.call('threads.update', { threadId, accountId })).context).toBeNull();
    writeFileSync(`${logFile}.held`, 'ready');
    await finished;
    expect(harness!.core.journal.getThread(threadId)?.context).toBeNull();
  });

  test('a turn whose thread left its account and took the same session back still moves the meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[usage] [child-usage] [compact-quiet]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId, sessionId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    expect(await client.call('threads.update', { threadId, accountId, requireSavedSession: true })).toMatchObject({ sessionId });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });
  });

  test('a compaction a turn ends while the thread is on another account shows once the thread takes that session back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[usage] [child-usage] [compact-quiet]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId, sessionId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toBeNull();
    const back = await client.call('threads.update', { threadId, accountId, requireSavedSession: true });
    expect(back).toMatchObject({ sessionId, context: { tokens: 0, window: 200, pending: true } });
  });

  test('a subagent session\'s reading does not fill the thread\'s pending meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[compact-quiet]', 20000)).finished).status).toBe('done');
    const { finished } = await startTurn(client, threadId, '[child-usage]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    await Bun.sleep(50);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
  });

  test('a compaction left pending by one turn takes the next turn\'s first reading at once', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[compact-quiet]', 20000)).finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, window: 200, pending: true });
    const { finished } = await startTurn(client, threadId, '[usage-held]', 20000);
    await waitFor(() => fakeLog().includes('measured-held'));
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending !== true);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 200 });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
  });

  test('a compaction ending while the next turn is prepared lets that turn\'s first reading fill the meter at once', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[mode-switch yolo] [usage]');
    expect(harness!.core.journal.getThread(threadId)?.context?.pending).toBeUndefined();
    // The next turn puts the mode back first; the agent compacts before it answers.
    writeFileSync(`${logFile}.compact-on-mode`, 'ready');
    const { finished } = await startTurn(client, threadId, '[usage-held]', 20000);
    await waitFor(() => fakeLog().includes('measured-held'));
    expect(fakeLog()).toContain('mode-compacted');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.tokens === 60);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
  });

  test('a window read while a pending turn is prepared is the one its first reading without a size keeps', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[mode-switch yolo] [compact-quiet]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    writeFileSync(`${logFile}.window-on-mode`, 'ready');
    writeFileSync(`${logFile}.compact-on-mode`, 'ready');
    await runTurn(client, threadId, '[usage-nosize]');
    expect(fakeLog()).toContain('mode-compacted');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 400 });
  });

  test('readings that name no window keep the last window the agent named', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ window: 200 });
    await runTurn(client, threadId, '[usage-nosize] [usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 200 });
  });

  test('a compaction just after a failed prompt is not undone when that turn settles', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[fail-compact]', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog()).toContain('raced');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });
  });

  test('a reading between turns on a new window is the window a later compaction keeps', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage] [idle-window]');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    expect(context()).toMatchObject({ window: 200 });
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('window-noted'));
    writeFileSync(`${logFile}.later-compact`, 'ready');
    await waitFor(() => fakeLog().includes('window-compacted'));
    await waitFor(() => context()?.pending === true);
    expect(context()).toMatchObject({ tokens: 0, window: 400 });
  });

  test('a window read between turns is the one a compaction keeps before the next turn reads', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage] [idle-window]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('window-noted'));
    await runTurn(client, threadId, '[compact-first]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 400, pending: true });
  });

  test("the session's running cost is split into what each turn added", async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const costs: number[] = [];
    for (const prompt of ['[usage]first', '[usage]second']) {
      const { finished } = await startTurn(client, threadId, prompt, 20000);
      const done = await finished;
      expect(done.status).toBe('done');
      costs.push(done.usage?.costUsdEquivalent ?? Number.NaN);
    }
    // The agent reported 0.0042, then 0.0084 for the whole session.
    expect(costs[0]).toBeCloseTo(0.0042, 10);
    expect(costs[1]).toBeCloseTo(0.0042, 10);
  });

  /** Each prompt as one turn on its own process; the costs the turns recorded, in order. */
  async function coldCosts(client: CoreClient, threadId: string, prompts: string[]): Promise<number[]> {
    const costs: number[] = [];
    for (const prompt of prompts) {
      const { finished } = await startTurn(client, threadId, prompt, 20000);
      const done = await finished;
      expect(done.error).toBeNull();
      costs.push(done.usage?.costUsdEquivalent ?? Number.NaN);
    }
    return costs;
  }

  test('a cold turn that loads the session is charged what it added to the restored total', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    const costs = await coldCosts(client, threadId, ['[usage]one', '[usage]two', '[usage]three']);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('loaded:'))).toHaveLength(2);
    // The agent reported 0.0042, 0.0084 and 0.0126 for the whole session.
    for (const cost of costs) expect(cost).toBeCloseTo(0.0042, 10);
  });

  test('an agent that counts a loaded session from zero is charged each cold total whole once it shows it', async () => {
    const client = await startCore({ warmProcessMinutes: 0 });
    process.env['ACP_FAKE_COST_PER_PROCESS'] = '1';
    const threadId = await acpThread(client);
    // Each process reports only its own turn: 0.0084, then 0.0042, below the
    // 0.0084 already charged, then 0.0168, above the 0.0126 charged by then.
    const costs = await coldCosts(client, threadId, [
      '[usage][usage]one',
      '[usage]two',
      '[usage][usage][usage][usage]three',
    ]);
    expect(costs[0]).toBeCloseTo(0.0084, 10);
    expect(costs[1]).toBeCloseTo(0.0042, 10);
    expect(costs[2]).toBeCloseTo(0.0168, 10);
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
    harness = null;

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await acpThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('the thread model becomes a config option, and a dropped session is loaded back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-smart');

    await runTurn(client, threadId, 'first');
    const first = await client.call('threads.get', { threadId });
    const sessionId = first.sessionId ?? '';
    expect(sessionId).not.toBe('');
    await waitFor(() => fakeLog().includes('set_config_option model fake-smart'));

      // The session went with the turn, so the second one resumes through session/load.
      harness!.core.providers.load();
      const { forgetProbes } = await import('../src/drivers/index.ts');
      forgetProbes();
      await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`loaded:${sessionId}`));
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
    // A loaded session is put on the thread's model too: the agent keeps the
    // one it was saved with otherwise, and the thread would silently answer on it.
    await waitFor(() => configCount('model fake-smart') === 2);
  });

  test('a warm session follows a model and an effort change without starting a second process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    const counted = countProcesses(client, threadId);

    await runTurn(client, threadId, 'first');

    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'second');
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    await runTurn(client, threadId, 'third');

    await waitFor(() => configCount('model fake-smart') === 1);
    await waitFor(() => configCount('thought_level high') === 1);
    // Neither is part of the session key any more, so the same agent kept the turn.
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
    // Only what moved went out: the session opened on fake-fast, so that model is never sent.
    expect(configCount('model fake-fast')).toBe(0);
  });

  test('on an agent that resets the effort with the model, the effort goes again, and none puts it back on its default', async () => {
    process.env['ACP_FAKE_OPENCODE2'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    // What the thread's own session was sent during a turn; probes reading a model's scale log too.
    const sentDuring = async (prompt: string, line: string): Promise<number> => {
      const before = configCount(line);
      await runTurn(client, threadId, prompt);
      return configCount(line) - before;
    };
    await client.call('threads.update', { threadId, effort: 'high' });
    expect(await sentDuring('first', 'thought_level high')).toBe(1);

    // A new model clears the thread's effort and the user picks high again. OpenCode 2 put
    // itself back on its default with the model: high has to go out again.
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    await client.call('threads.update', { threadId, effort: 'high' });
    expect(await sentDuring('second', 'thought_level high')).toBe(1);

    // No effort is the agent's own level, which it does not take back by itself.
    await client.call('threads.update', { threadId, effort: null });
    expect(await sentDuring('third', 'thought_level default')).toBe(1);

    // Neither does it go back to its own model: the one it opened on is asked for.
    await client.call('threads.update', { threadId, model: 'default' });
    expect(await sentDuring('fourth', 'model fake-fast')).toBe(1);
    expect(configCount('model default')).toBe(0);
  });

  test('a cold resume reads the controls from session/load, and a probe deletes the session it opened', async () => {
    process.env['ACP_FAKE_OPENCODE2'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-smart');
    const { forgetProbes } = await import('../src/drivers/index.ts');
    const created = (): string[] => fakeLog().split('\n').filter((line) => line.startsWith('new:'));
    const deleted = (): string[] => fakeLog().split('\n').filter((line) => line.startsWith('delete:'));

    // The probe behind the thread's model check opened a session to read the catalog, then deleted it.
    expect(deleted()).toEqual(created().map((line) => line.replace('new:', 'delete:')));
    const probes = created().length;
    await runTurn(client, threadId, 'first');
    forgetProbes();
    await runTurn(client, threadId, 'second');
    // One session for the thread, no throwaway before the load: the load answered the options.
    expect(created()).toHaveLength(probes + 1);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('loaded:'))).toHaveLength(1);
  });

  test('a prompt the agent fails with only a generic message shows the reason it gave', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[internal]', 20000);
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('no available subscription for this model');
  });

  test('Vibe: the thinking category is the effort scale, and its three modes map', async () => {
    process.env['ACP_FAKE_VIBE'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const threadId = await acpThread(client, 'fake-fast', 'default');
    const { accountId } = await client.call('threads.get', { threadId });

    const probed = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(probed.models.find((model) => model.id === 'fake-fast')?.effort).toEqual({
      levels: [
        { id: 'off', label: 'Off' },
        { id: 'high', label: 'High' },
      ],
      default: 'off',
    });

    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('thinking high') === 1);
    // Vibe opens in accept-edits; Boite's default is its ask mode.
    await waitFor(() => setModeCount('ask') === 1);

    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    await runTurn(client, threadId, 'second');
    await waitFor(() => setModeCount('auto-approve') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');
  });

  test('a thread on the model "default" lets the agent keep its own', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'default');

    await runTurn(client, threadId, 'first');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.model).toBe('default');
    // The fake offers `default` as a real model value, so a log with no
    // set_config_option line is the driver skipping the call, not missing it.
    expect(fakeLog()).not.toContain('set_config_option');
  });

  test('a probe lists the models the agent offers, the current one flagged', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'acp-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'acp-fake', accountId });

    expect(result.models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart']);
    // The descriptor's own model stays first and never claims to be the default.
    expect(result.models[0]).toMatchObject({ id: 'default', name: 'Agent default', default: false });
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-fast');
    // A session scale only describes its current model.
    expect(result.models[0]?.effort).toBeUndefined();
    expect(result.models.find(model => model.id === 'fake-smart')?.effort).toBeUndefined();
    for (const model of result.models.filter(model => model.id === 'fake-fast')) {
      expect(model.effort).toEqual({
        levels: [
          { id: 'low', label: 'Low' },
          { id: 'medium', label: 'Medium' },
          { id: 'high', label: 'High' },
        ],
        default: 'medium',
      });
    }
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart']);

    // The agent process is gone: nothing is left running for a probe.
    await waitFor(() => harness?.core.procs.liveCount(`probe:acp-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:acp-fake:${accountId}` });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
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

  test('two probes of one account asked together both answer, one after the other', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    // The picker's probe and a model's effort probe leave the UI in the same tick.
    const [plain, named] = await Promise.all([
      client.call('providers.probe', { providerId: 'acp-fake', accountId, refresh: true }),
      client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart', refresh: true }),
    ]);
    expect(plain.models.map((model) => model.id)).toContain('fake-smart');
    expect(named.models.find((model) => model.id === 'fake-smart')?.effort?.default).toBe('high');
  });

  test('a probe naming a model reads the scale the agent gives that model', async () => {
    const client = await startCore();
    const { accountId, projectId } = await acpAccount(client);

    const plain = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(plain.models.find((model) => model.id === 'fake-smart')?.effort).toBeUndefined();

    const named = await client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart' });
    expect(named.models.find((model) => model.id === 'fake-smart')?.effort).toEqual({
      levels: [
        { id: 'low', label: 'Low' },
        { id: 'high', label: 'High' },
        { id: 'max', label: 'Max' },
      ],
      default: 'high',
    });
    // The scale read first stays with its model.
    expect(named.models.find((model) => model.id === 'fake-fast')?.effort?.default).toBe('medium');
    expect(fakeLog()).toContain('set_config_option model fake-smart');

    // Asked again, the same model costs no third agent process.
    await client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart' });
    expect(initializeCount()).toBe(2);

    // The effort the model offers is now accepted on a thread.
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'acp-fake',
      accountId,
      model: 'fake-smart',
      effort: 'max',
      title: 'a scale of its own',
    });
    expect(thread.effort).toBe('max');

    // A restart forgets the probed scales. The effort the thread carries was
    // checked when it was chosen, so its next turn still runs.
    await client.call('providers.reload', {});
    const finished = client.next('turn.finished', (turn) => turn.threadId === thread.id, 20000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect((await finished).status).toBe('done');

    expect(await thrown(client.call('providers.probe', { providerId: 'acp-fake', accountId, model: '' }))).toThrow(/model must be a non-empty string/);
  });

  test('a second probe answers from the cache, an unchanged reload keeps it, and refresh reads again', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    const first = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    const second = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(second.probedAt).toBe(first.probedAt);
    // One agent process for the two calls: the fake logs one line per process.
    expect(initializeCount()).toBe(1);

    // A reload that changes no descriptor tells nobody, so the Accounts page
    // checking on focus keeps the model lists it already read.
    await client.call('providers.reload', {});
    expect((await client.call('providers.probe', { providerId: 'acp-fake', accountId })).probedAt).toBe(first.probedAt);
    expect(initializeCount()).toBe(1);

    const third = await client.call('providers.probe', { providerId: 'acp-fake', accountId, refresh: true });
    expect(third.probedAt).toBeGreaterThanOrEqual(first.probedAt);
    expect(initializeCount()).toBe(2);
  });

  test('creating an ACP thread discovers the model and its selected effort scale', async () => {
    const client = await startCore();
    const { projectId, accountId } = await acpAccount(client);

    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'acp-fake',
      accountId,
      title: 'after the probe',
      model: 'fake-smart',
    });
    expect(thread.model).toBe('fake-smart');
    expect(thread.effort).toBeNull();
    expect((await client.call('threads.update', { threadId: thread.id, effort: 'high' })).effort).toBe('high');
    expect(await thrown(client.call('threads.update', { threadId: thread.id, effort: 'unsupported' }))).toThrow(/does not offer this reasoning effort/);
  });

  test('the thread permission mode becomes a session mode, and the one the agent is on sends nothing', async () => {
    const { client, threadId } = await startThread(undefined, undefined, 'acceptEdits');

    await runTurn(client, threadId, 'first');
    // The fake spells it `accept_edits`; the mapping is what finds it.
    await waitFor(() => setModeCount('accept_edits') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');

    await harness?.stop();
    harness = null;

    const plain = await startCore();
    const plainThread = await acpThread(plain);
    await runTurn(plain, plainThread, 'first');
    // The agent already reports `default`: nothing to ask for.
    expect(fakeLog()).not.toContain('set_mode');
  });

  test.each(['bypassPermissions', 'yolo'] as const)('%s lands on the agent mode yolo', async mode => {
    const { client, threadId } = await startThread(undefined, undefined, mode);
    await runTurn(client, threadId, 'first');
    await waitFor(() => setModeCount('yolo') === 1);

    await harness?.stop();
    harness = null;

    const strict = await startCore();
    const strictThread = await acpThread(strict, undefined, 'dontAsk');
    await runTurn(strict, strictThread, 'first');
    await waitFor(() => setModeCount('yolo') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');
  });

  test('a warm session follows a mode change without starting a second process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const counted = countProcesses(client, threadId);

    await runTurn(client, threadId, 'first');
    expect(fakeLog()).not.toContain('set_mode');

    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    await runTurn(client, threadId, 'second');

    await waitFor(() => setModeCount('plan') === 1);
    // The mode is not part of the session key, so the same agent kept the turn.
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
  });

  test('a session loaded back is put in the thread mode again', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, undefined, 'acceptEdits');

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    await waitFor(() => setModeCount('accept_edits') === 1);

    // The process went with the turn, so the second one resumes through
    // session/load, which does not reliably keep the mode.
    await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`loaded:${sessionId}`));
    await waitFor(() => setModeCount('accept_edits') === 2);
  });

  test('an agent that switched on its own is put back on the next turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const logs = collectLogs(client);

    await runTurn(client, threadId, '[mode-switch yolo]drifting');
    // Nothing was sent yet: the thread and the agent both started on `default`.
    expect(fakeLog()).not.toContain('set_mode ');
    await waitFor(() => logs.some((line) => line.includes('the agent switched to the session mode yolo')));

    await runTurn(client, threadId, 'back to work');
    await waitFor(() => setModeCount('default') === 1);
  });

  test('a mode the agent announces between two turns is not dropped', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const seam = await sdkWithUpdateSeam();
    restoreDriver = setDriver('acp', createAcpDriver({ loadSdk: () => Promise.resolve(seam.sdk) }));
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    await runTurn(client, threadId, 'first');
    // The thread and the agent both started on `default`: nothing was sent.
    expect(fakeLog()).not.toContain('set_mode');

    // The agent switches on its own with no prompt in flight, which is where a
    // `session/update` lands between two turns of a warm session.
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    seam.send({ sessionId, update: { sessionUpdate: 'current_mode_update', currentModeId: 'yolo' } });

    // The next turn has to put the agent back: dropping the update leaves the
    // driver believing `default` is live, and the whole turn runs unattended.
    await runTurn(client, threadId, 'second');
    expect(setModeCount('default')).toBe(1);
    expect(logs.some((line) => line.includes('the agent switched to the session mode yolo'))).toBe(true);
  });

  test('a model of a provider the core injected is asked for though the agent lists none, and again while it loads', async () => {
    const client = await startCore();
    const { projectId, accountId, dataDir } = await acpAccount(client);
    // What the subscription proxy does for OpenCode 2: the account's environment names the
    // prefix of the injected models, and the provider list carries one of them.
    const file = join(dataDir, 'providers', 'acp-fake.json');
    const descriptor = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }>; models: unknown[] };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' };
    descriptor.models.push({ id: 'gateway/kimi', name: 'Kimi' }, { id: 'elsewhere/kimi', name: 'Kimi elsewhere' });
    writeFileSync(file, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    process.env['ACP_FAKE_LATE_MODEL'] = '2';
    const logs = collectLogs(client);

    const thread = await client.call('threads.create', { projectId, providerId: 'acp-fake', accountId, title: 'gateway', model: 'gateway/kimi' });
    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');
    // Refused twice while the agent loads the provider, taken the third time, and nothing is warned about.
    expect(configCount('model gateway/kimi')).toBe(3);
    expect(logs.filter((line) => line.includes('gateway/kimi'))).toEqual([]);

    // A model outside the injected prefix that the agent does not list is never
    // sent, and the prompt does not run on the previous model instead.
    await client.call('threads.update', { threadId: thread.id, model: 'elsewhere/kimi' });
    const prompts = countLogLines(fakeLog(), 'session/prompt');
    const refused = await finishTurn(client, thread.id, 'second');
    expect(refused.status).toBe('error');
    expect(refused.error).toStartWith('thread.model: Fake ACP agent offers no model elsewhere/kimi; it offers default, fake-fast, fake-smart');
    expect(configCount('model elsewhere/kimi')).toBe(0);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts);
  });

  test('an injected model the agent keeps refusing fails each turn before its prompt', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId, dataDir } = await acpAccount(client);
    const file = join(dataDir, 'providers', 'acp-fake.json');
    const descriptor = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }>; models: unknown[] };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' };
    descriptor.models.push({ id: 'gateway/gone', name: 'Gone' });
    writeFileSync(file, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    process.env['ACP_FAKE_LATE_MODEL'] = '99';
    const logs = collectLogs(client);

    const thread = await client.call('threads.create', { projectId, providerId: 'acp-fake', accountId, title: 'gone', model: 'gateway/gone' });
    for (const prompt of ['first', 'second']) {
      const refused = await finishTurn(client, thread.id, prompt);
      expect(refused.status).toBe('error');
      expect(refused.error).toStartWith('thread.model: Fake ACP agent refused the model gateway/gone: ');
    }
    // One call and its four retries while the agent might still be loading the
    // provider, on each turn: a refusal is never remembered as an answer.
    expect(configCount('model gateway/gone')).toBe(10);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(0);
    // The turn's error says it; no warning claims the turn ran anyway.
    expect(logs.filter((line) => line.startsWith('warn acp:'))).toEqual([]);
  }, 20000);

  test('a listed model the agent refuses on a warm session fails the turn, and the same model runs once it is taken', async () => {
    process.env['ACP_FAKE_REFUSE_SMART'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, 'on the default');

    await client.call('threads.update', { threadId, model: 'fake-smart' });
    const prompts = countLogLines(fakeLog(), 'session/prompt');
    const refused = await finishTurn(client, threadId, 'on the smart one');
    expect(refused.status).toBe('error');
    expect(refused.error).toBe('thread.model: Fake ACP agent refused the model fake-smart: Internal error: route to fake-smart is down');
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts);

    // Asked again on the next turn, taken, and only then does a prompt go out.
    await runTurn(client, threadId, 'again');
    expect(configCount('model fake-smart')).toBe(2);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts + 1);
  });

  test('a stop while the agent has not answered a model switch ends the turn as stopped', async () => {
    process.env['ACP_FAKE_HANG_SMART'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, 'on the default');

    await client.call('threads.update', { threadId, model: 'fake-smart' });
    const { finished } = await startTurn(client, threadId, 'never switched', 20000);
    await waitFor(() => configCount('model fake-smart') === 1, 10000);

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
  });

  test('an agent that lists its modes as a config option is moved through that option', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    // `default` is the agent's `build`, which it is already in: nothing goes out.
    await runTurn(client, threadId, 'first');
    expect(configCount('mode build')).toBe(0);

    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    await runTurn(client, threadId, 'second');
    await waitFor(() => configCount('mode plan') === 1);

    // Still in plan: the option's own current value says so, and nothing is sent again.
    await runTurn(client, threadId, 'third');
    expect(configCount('mode plan')).toBe(1);

    // It has no mode of that name: the thread leaves plan for the agent's plain mode, never stays in plan.
    await client.call('threads.update', { threadId, permissionMode: 'acceptEdits' });
    await runTurn(client, threadId, 'fourth');
    await waitFor(() => configCount('mode build') === 1);
    expect(logs.filter((line) => line.includes('no session mode matches'))).toEqual([]);
    expect(fakeLog()).not.toContain('set_mode');
  });

  test('an agent that leaves plan through its mode option is put back on the next turn', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const threadId = await acpThread(client, undefined, 'plan');

    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('mode plan') === 1);

    // The agent goes back to build by itself and says so with its options.
    await runTurn(client, threadId, '[mode-switch build]drifting');
    expect(configCount('mode plan')).toBe(1);

    // The thread still says plan: the mode is sent again instead of trusting the value kept from before.
    await runTurn(client, threadId, 'still planning');
    await waitFor(() => configCount('mode plan') === 2);
  });

  test('an option update for another session of the same connection does not touch the mode kept for this one', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const seam = await sdkWithUpdateSeam();
    restoreDriver = setDriver('acp', createAcpDriver({ loadSdk: () => Promise.resolve(seam.sdk) }));
    const threadId = await acpThread(client, undefined, 'plan');
    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('mode plan') === 1);
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    const options = (mode: string): SessionNotification['update'] => ({
      sessionUpdate: 'config_option_update',
      configOptions: [{ type: 'select', id: 'mode', category: 'mode', name: 'Mode', currentValue: mode, options: [{ value: 'build', name: 'Build' }, { value: 'plan', name: 'Plan' }] }],
    });

    // The session the options were discovered on says build, late: it is not this thread's.
    seam.send({ sessionId: `${sessionId}-discovery`, update: options('build') });
    await runTurn(client, threadId, 'second');
    expect(configCount('mode plan')).toBe(1);

    // This thread's own session says build: the next turn puts plan back.
    seam.send({ sessionId, update: options('build') });
    await runTurn(client, threadId, 'third');
    await waitFor(() => configCount('mode plan') === 2);
  });

  test('an agent with no modes at all is one warning, and the turn still runs', async () => {
    const client = await startCore();
    process.env['ACP_FAKE_NO_MODES'] = '1';
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    await runTurn(client, threadId, 'first');
    expect(fakeLog()).not.toContain('set_mode');
    await waitFor(() =>
      logs.some(
        (line) => line === 'warn acp: no session mode matches the permission mode default; the agent offers none',
      ),
    );
  });

  test('a council member whose agent lists no plan mode, or refuses it, fails before any prompt instead of running outside read-only', async () => {
    const client = await startCore();
    spyOn(harness!.core.council, 'owns').mockReturnValue(true);
    process.env['ACP_FAKE_NO_MODES'] = '1';
    const unlisted = await finishTurn(client, await acpThread(client, undefined, 'plan'), 'first');
    expect(unlisted.status).toBe('error');
    expect(unlisted.error).toContain('native agent offers no exact mode for plan');
    delete process.env['ACP_FAKE_NO_MODES'];
    process.env['ACP_FAKE_REFUSE_MODES'] = '1';
    const refused = await finishTurn(client, await acpThread(client, undefined, 'plan'), 'first');
    expect(refused.status).toBe('error');
    expect(refused.error).toContain('native agent refused plan');
    expect(fakeLog()).not.toContain('session/prompt');
    // Outside plan, where Boite refuses its permissions instead, the turn runs.
    delete process.env['ACP_FAKE_REFUSE_MODES'];
    process.env['ACP_FAKE_NO_MODES'] = '1';
    expect((await finishTurn(client, await acpThread(client), 'first')).status).toBe('done');
  });

  test('a council member refused its plan mode while the turn warms its process names the mode, not the exit code of the process Boite closed', async () => {
    const client = await startCore();
    spyOn(harness!.core.council, 'owns').mockReturnValue(true);
    process.env['ACP_FAKE_NO_MODES'] = '1';
    // A Git project takes a code checkpoint, and the process is prepared beside it.
    const { accountId } = await acpAccount(client);
    const repo = mkdtempSync(join(tmpdir(), 'boite-acp-council-'));
    const init = spawn('git', ['init', '-q', repo], { stdio: 'ignore' });
    await new Promise((resolve) => init.once('exit', resolve));
    const project = await client.call('projects.add', { path: repo, name: 'council' });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'acp-fake', accountId, title: 'council member', permissionMode: 'plan' });
    await client.call('threads.subscribe', { threadId: thread.id });
    const logs = collectLogs(client);
    const finished = await finishTurn(client, thread.id, 'first');
    expect(logs.some((line) => line.includes('preparing the turn failed'))).toBe(true);
    expect(finished.status).toBe('error');
    expect(finished.error).toContain('native agent offers no exact mode for plan');
    expect(finished.error).not.toContain('exited with code');
  });

  /** One `initialize` per agent process, which is what the probe cache saves. */
  function initializeCount(): number {
    return countLogLines(fakeLog(), 'initialize');
  }

  async function finishTurn(client: CoreClient, threadId: string, prompt: string): Promise<RpcEvents['turn.finished']> {
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    return finished;
  }

  async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  }
});
