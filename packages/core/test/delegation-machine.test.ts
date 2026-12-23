import { afterEach, expect, jest, spyOn, test } from 'bun:test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { LIMIT_SWITCH_NO_QUOTA, mergeWorkingChildren, RpcErrorCode, threadState, workingChildren, type DelegatedAgent, type ModelInfo, type RpcParams, type ThreadSummary } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { Delegation } from '../src/delegation.ts';
import { Outbox } from '../src/delegation/outbox.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { invalidParams } from '../src/errors.ts';
import { PARENT_REFUSED_RESUME } from '../src/delegation/quota-resume.ts';
import { LIMIT_RESUME, LimitResumes } from '../src/threads/limit-resume.ts';
import { echoThread, holdAccountTurns, startTestCore, waitFor, type TestCore } from './harness.ts';
import { scripted } from './agent-fixture.ts';
import { rejection, thrown } from './settle.ts';

/* `boite delegate spawn --machine`: a parent here, its subagent on another machine of the group. */

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

// Let the original failure settle on slow runners before the quota window ends.
const REMOTE_QUOTA_RESET_MS = 1_500;

/** An echo driver that records every prompt and answers with its folder's name; a prompt with HOLD-ON waits until released or stopped, and a stopped turn ends once `stopping` settles. */
function answering(stopping?: () => Promise<void>) {
  const prompts = new Map<string, string[]>();
  const held = new Map<string, (result?: TurnResult) => void>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const answer = () => {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: `Done in ${basename(ctx.thread.cwd)}` });
      ctx.emit.complete(id, 'complete');
    };
    const done: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    if (!ctx.prompt.includes('HOLD-ON')) {
      answer();
      return { done: Promise.resolve(done), stop() {} };
    }
    const finished = Promise.withResolvers<TurnResult>();
    held.set(ctx.thread.id, result => { held.delete(ctx.thread.id); answer(); finished.resolve(result ?? done); });
    const end = () => finished.resolve({ status: 'stopped', sessionId: null, usage: null });
    return { done: finished.promise, setPermissionMode: async () => true, stop() { held.delete(ctx.thread.id); if (stopping) void stopping().then(end); else end(); } };
  } }));
  const wakes = (threadId: string) => (prompts.get(threadId) ?? []).filter(prompt => prompt.includes('Boite delegation messages')).length;
  return { prompts, held, wakes };
}

/** Two machines of one group: a parent thread on `desk` in project test, a project Notes on `pc`, which lets the group start work there. */
async function setup(allow = true) {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId, deskId = desk.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId) && pc.core.group.peers().some(peer => peer.coreId === deskId));
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  const notesPath = join(pc.dataDir, 'notes');
  mkdirSync(notesPath, { recursive: true });
  const notes = await pcOwner.call('projects.add', { path: notesPath, name: 'Notes' });
  if (allow) await pc.core.settings.set({ groupThreads: true });
  const cli = async (args: string[], on: TestCore = desk, as = threadId) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: as, BOITE_CORE_URL: on.url, BOITE_AGENT_TOKEN: on.core.agents.tokenFor(as) }, cwd: on.dataDir });
    return { code, out, err };
  };
  const spawn = async (brief: string, ...rest: string[]) => {
    const started = await cli(['delegate', 'spawn', brief, '--machine', pcId.slice(0, 8), ...rest, '--json']);
    expect(started.err).toBe('');
    return JSON.parse(started.out) as DelegatedAgent;
  };
  const spawnResumingChild = async (held: ReturnType<typeof answering>['held'], prompts: ReturnType<typeof answering>['prompts']) => {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    // The reset, parent confirmation and file checkpoint all precede dispatch to the driver.
    const started = pcOwner.next('turn.started', turn => turn.threadId === agentId && turn.execution?.quotaResume === true, 10_000);
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    const cut = await started;
    await waitFor(() => held.has(agentId));
    expect(prompts.get(agentId)).toHaveLength(2);
    expect(pc.core.journal.listTurns(agentId)[1]?.id).toBe(cut.id);
    return { agentId, cut };
  };
  const childrenOnPc = () => pc.core.journal.listThreads().filter(thread => thread.projectId === notes.id);
  return { desk, pc, owner, pcOwner, threadId, notes, notesPath, pcId, deskId, machine: pcId.slice(0, 8), pcName: pc.core.coordination.identity().name, cli, spawn, spawnResumingChild, childrenOnPc };
}

const TWIN_MODELS: ModelInfo[] = [
  { id: 'twin-a', name: 'Twin A', default: true, effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' } },
  { id: 'twin-b', name: 'Twin B', aliases: [{ id: 'twin-b-max', effort: 'max' }, { id: 'twin-b-low', effort: 'low' }], effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'max', label: 'Max' }], default: 'max' } },
];

test('a remote child leaves project images as links', async () => {
  restores.push(scripted(() => ({ text: '![Picture](pic.png)' })).restore);
  const { pc, notesPath, spawn } = await setup();
  writeFileSync(join(notesPath, 'pic.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'));
  const child = await spawn('Show the image', '--project', 'notes');
  const id = child.thread.id;
  await waitFor(() => pc.core.journal.lastTurn(id)?.status === 'done');
  const parts = [...pc.core.journal.walkTurnMessages(id, pc.core.journal.lastTurn(id)!.id)].flatMap(m => m.parts);
  expect(parts).toContainEqual({ type: 'text', text: '![Picture](pic.png)' });
  expect(parts.some(p => p.type === 'artifact')).toBe(false);
}, 15000);

test('a parent row counts its remote subagent before opening the conversation and clears when it finishes', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, deskId, threadId, spawn } = await setup();
  const updates: ThreadSummary[] = [];
  owner.on('thread.updated', row => { if (row.id === threadId) updates.push(row); });
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  await waitFor(() => {
    const report = desk.core.delegation.remote.members(threadId)[0]?.thread;
    return report?.status === 'running' && report.runningSince != null;
  });
  const rows = await owner.call('threads.list', {});
  const parent = rows.find(row => row.id === threadId)!;
  const children = mergeWorkingChildren(workingChildren(rows).get(threadId) ?? null, parent.remoteSubagents ?? null);
  expect(rows.some(row => row.id === child.thread.id)).toBe(false);
  // On the machine that runs it, its parent said it is not private: it counts in what others see.
  const there = await pcOwner.call('threads.list', {});
  expect(there.find(row => row.id === child.thread.id)?.incognitoParent).toBe(false);
  expect(threadState(parent, children)).toBe('delegating');
  const started = desk.core.delegation.remote.members(threadId)[0]!.thread.runningSince ?? null;
  expect(children).toEqual({ count: 1, asking: 0, blocked: 0, since: started, timed: started === null ? 0 : 1, startSum: started ?? 0 });
  await waitFor(() => updates.at(-1)?.remoteSubagents?.count === 1);

  await owner.call('turns.start', { threadId, prompt: 'Review the glossary HOLD-ON' });
  await waitFor(() => held.has(threadId));
  const selected = await owner.call('threads.update', { threadId, permissionMode: 'yolo' });
  const selectionUpdates = () => updates.filter(row => row.selectionVersion === selected.selectionVersion);
  await waitFor(() => selectionUpdates().length >= 2);
  expect(selectionUpdates().every(row => row.remoteSubagents?.count === 1)).toBe(true);

  await waitFor(() => held.has(child.thread.id));
  held.get(child.thread.id)!();
  await waitFor(() => !desk.core.delegation.remote.busy(threadId));
  expect((await owner.call('threads.list', {})).find(row => row.id === threadId)?.remoteSubagents).toBeNull();
  await waitFor(() => updates.at(-1)?.remoteSubagents === null);

  // Entering the merge queue changes only the watch. No turn wakes to refresh the parent.
  const row = pc.core.threads.require(child.thread.id);
  const seen = { checkedAt: Date.now(), head: 'abc1234', base: 'main', checks: { total: 1, running: 0, failed: 0 }, conflicting: false };
  const watches = spyOn(pc.core.pullRequestWatches, 'of');
  try {
    const update = (queue: { position: number } | null) => {
      const watch = { url: 'https://github.com/example/app/pull/7', repository: 'example/app', number: 7, since: seen.checkedAt, paused: null, seen: { ...seen, queue } };
      watches.mockImplementation(id => id === row.id ? [watch] : []);
      pc.core.bus.emit('thread.updated', { ...row, pullRequestWatches: [watch] });
    };
    update({ position: 1 });
    await waitFor(() => updates.at(-1)?.remoteSubagents?.count === 1);
    expect(updates.at(-1)?.remoteSubagents?.watching).toBe(1);
    update(null);
    await waitFor(() => updates.at(-1)?.remoteSubagents === null);

    // Older members send watches with turn results but never report a watch-only change.
    const peer = pc.core.group.peers().find(peer => peer.coreId === deskId)!;
    const watch = { ...pc.core.pullRequestWatches.of(row.id)[0]!, seen: { ...seen, queue: { position: 1 } } };
    const thread = { ...row, title: 'Legacy result', pullRequestWatches: [watch] };
    const remote = desk.core.delegation.remote;
    const { lastTurn, result } = remote.members(threadId)[0]!;
    let at = Date.now() + 1000;
    const report = (reportsWatchChanges?: true) => pc.core.coordination.request(peer, 'delegation.report', { reports: [{
      key: `state:${row.id}`, parentId: threadId, childId: row.id, requestId: pc.core.delegation.remote.parentOf(row.id)!.requestId,
      at: at++, state: { thread, lastTurn, result, reportsWatchChanges },
    }] });
    await report();
    expect(remote.members(threadId)[0]?.thread.title).toBe(thread.title);
    expect((await owner.call('threads.list', {})).find(row => row.id === threadId)?.remoteSubagents).toBeNull();

    // A retirement ends the wait before the remote machine acknowledges it.
    await report(true);
    const counting = () => workingChildren(remote.members(threadId).map(agent => agent.thread)).get(threadId);
    expect(counting()?.count).toBe(1);
    remote.retire(threadId);
    expect(counting()).toBeUndefined();
  } finally { watches.mockRestore(); }
});

test('the subagents of an incognito conversation, here and on another machine, are marked and leave the public token total', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, machine, notes } = await setup();
  const account = (await owner.call('accounts.list', {})).find(row => row.providerId === 'echo')!;
  const root = await owner.call('threads.create', { projectId: desk.core.projects.drafts().id, providerId: 'echo', accountId: account.id, incognito: true });
  const local = desk.core.delegation.spawn({ threadId: root.id, task: 'Private local work HOLD-ON', requestId: 'private-local' });
  const remote = await desk.core.delegation.remote.spawn({ threadId: root.id, machine, project: 'Notes', task: 'Private remote work HOLD-ON', requestId: 'private-remote' });
  await waitFor(() => held.has(local.thread.id) && held.has(remote.thread.id));
  // Stored as any thread: not incognito itself, so it is not erased, but marked for what others see.
  const here = (await owner.call('threads.list', {})).find(row => row.id === local.thread.id)!;
  const there = (await pcOwner.call('threads.list', {})).find(row => row.id === remote.thread.id)!;
  expect([here.incognito, here.incognitoParent, there.incognito, there.incognitoParent]).toEqual([undefined, true, undefined, true]);
  const finished = pcOwner.next('turn.finished', event => event.threadId === remote.thread.id, 10000);
  held.get(remote.thread.id)!({ status: 'done', sessionId: null, usage: { inputTokens: 100, outputTokens: 20, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } });
  await finished;
  // A workflow step an older core started under it is a child of that child: private too, at any depth.
  const pcAccount = (await pcOwner.call('accounts.list', {})).find(row => row.providerId === 'echo')!;
  const step = await pcOwner.call('threads.create', { projectId: notes.id, providerId: 'echo', accountId: pcAccount.id });
  pc.core.journal.db.query('UPDATE threads SET parent_thread_id = ? WHERE id = ?').run(remote.thread.id, step.id);
  await pcOwner.call('turns.start', { threadId: step.id, prompt: 'An old step HOLD-ON' });
  await waitFor(() => held.has(step.id));
  const stepped = pcOwner.next('turn.finished', event => event.threadId === step.id, 10000);
  held.get(step.id)!({ status: 'done', sessionId: null, usage: { inputTokens: 50, outputTokens: 10, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } });
  await stepped;
  expect((await pcOwner.call('threads.list', {})).find(row => row.id === step.id)?.incognitoParent).toBe(true);
  const edges = [Date.now() - 60_000, Date.now() + 60_000];
  const history = await pcOwner.call('usage.history', { edges });
  expect([history.rows.reduce((sum, row) => sum + row.usage.inputTokens + row.usage.outputTokens, 0), history.incognito?.inputTokens, history.incognito?.outputTokens]).toEqual([180, 150, 30]);
  // It cannot start a workflow whose steps would escape that lineage.
  expect(await thrown(pcOwner.call('workflows.start', { threadId: remote.thread.id, requestId: 'private-steps', plan: { name: 'Steps', steps: [{ id: 'one', task: 'Echo' }] } }))).toThrow('cannot start a workflow');
  // Purged from that machine's trash, they leave no anonymous usage behind either.
  pc.core.journal.deleteThreads([remote.thread.id, step.id], { keepUsage: true });
  expect((await pcOwner.call('usage.history', { edges })).rows).toEqual([]);
  held.get(local.thread.id)!();
});

test('a subagent started by an older caller, which cannot say whether its parent is private, stays out of what others see', async () => {
  const { held } = answering();
  const { desk, pc, pcOwner, spawn } = await setup();
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => {
    if (operation !== 'delegation.start') return request(peer, operation, payload);
    const start = payload as { parent: Record<string, unknown> };
    const { incognito: _said, ...parent } = start.parent;
    return request(peer, operation, { ...start, parent });
  }) as typeof desk.core.coordination.request;
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.thread.id));
  expect((await pcOwner.call('threads.list', {})).find(row => row.id === child.thread.id)).toMatchObject({ incognitoParent: true });
  const finished = pcOwner.next('turn.finished', event => event.threadId === child.thread.id, 10000);
  held.get(child.thread.id)!({ status: 'done', sessionId: null, usage: { inputTokens: 100, outputTokens: 20, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } });
  await finished;
  const edges = [Date.now() - 60_000, Date.now() + 60_000];
  const history = await pcOwner.call('usage.history', { edges });
  expect(history.incognito?.inputTokens).toBe(100);
  // Purged, it still counts on its owner's usage page, and still leaves the public total.
  pc.core.journal.deleteThreads([child.thread.id], { keepUsage: true });
  const kept = await pcOwner.call('usage.history', { edges });
  expect([kept.rows.reduce((sum, row) => sum + row.usage.inputTokens + row.usage.outputTokens, 0), kept.incognito?.inputTokens, kept.incognito?.outputTokens]).toEqual([120, 100, 20]);
});

// Keep the retry visible until the parent has observed it or sent Stop.
// Only the timing changes. The real parent still decides whether to resume.
function holdResumeRequest(pc: TestCore) {
  const gate = Promise.withResolvers<void>();
  const resume = { requestedAt: null as number | null, release: gate.resolve };
  const ask = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.resume') {
      resume.requestedAt ??= Date.now();
      await gate.promise;
    }
    return ask(peer, operation, payload);
  }) as typeof pc.core.coordination.request;
  return resume;
}

test('a remote child stays busy at a usage limit and delivers one result after the reset', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const resetsAt = Date.now() + 1200;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    // Observe the retry even when the reset arrives before the desk checks it.
    await waitFor(() => resume.requestedAt !== null
      && desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    expect(resume.requestedAt).toBeGreaterThanOrEqual(resetsAt);
    expect(desk.core.delegation.remote.busy(threadId)).toBe(true);
    const params = { threadId, agentId, timeoutMs: 5000 };
    expect(await owner.call('delegation.wait', { ...params, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', agents: [{ result: null }] });
    const result = owner.call('delegation.wait', params);
    resume.release();
    await waitFor(() => held.has(agentId));
    expect(prompts.get(agentId)).toHaveLength(2);
    held.get(agentId)!();
    expect(await result).toMatchObject({ state: 'result_available', agents: [{ result: 'Done in notes' }] });
    const letters = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => letters().length > 0);
    expect(letters()).toHaveLength(1);
    expect(letters()[0]!.text).toContain('Done in notes');
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, any agent list announced during the parent's confirmation made the planner read the quota, and an agent with no quota reader never resumed.
test('a remote child resumes on its reset when the agent list changes during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    await waitFor(() => resume.requestedAt !== null && desk.core.delegation.remote.members(threadId)[0]?.thread.retry !== undefined);
    pc.core.bus.emit('providers.updated', pc.core.providers.list());
    resume.release();
    const refusal = () => pc.core.threads.resumes.entry(agentId)?.recovery?.detail;
    await waitFor(() => held.has(agentId) || refusal() !== undefined);
    expect({ prompts: prompts.get(agentId)!.length, refusal: refusal() }).toEqual({ prompts: 2, refusal: undefined });
    held.get(agentId)!();
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

test('a remote child does not resume while its parent\'s Stop is in transit', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const resume = holdResumeRequest(pc);
  LIMIT_RESUME.marginMs = 0;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const resetsAt = Date.now() + 1200;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    await waitFor(() => desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    const request = desk.core.coordination.request.bind(desk.core.coordination);
    desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
      : request(peer, operation, payload)) as typeof desk.core.coordination.request;
    expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
    resume.release();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    expect(Date.now()).toBeGreaterThanOrEqual(resetsAt);
    expect(prompts.get(agentId)).toHaveLength(1);
    expect(pc.core.journal.lastTurn(agentId)?.status).toBe('error');
  } finally { resume.release(); LIMIT_RESUME.marginMs = marginMs; }
});

test('a switched remote child reads its quota again after the parent confirms, under the login signed in then', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const requested = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
    await waitFor(() => pc.core.threads.resumes.planned(agentId));
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    const signIn = (identity: string) => {
      const next = { ...pc.core.accounts.require(account.id), identity };
      pc.core.journal.putAccount(next);
      pc.core.bus.emit('accounts.updated', next);
    };
    signIn('old@example.com');
    // The old login has room, the one signed in during the parent's confirmation has none.
    const reads: (string | null)[] = [];
    pc.core.quotas.readCurrent = async accountId => {
      const identity = pc.core.accounts.require(accountId).identity;
      reads.push(identity);
      return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Switched', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'primary', label: '5 hours', usedPercent: identity === 'old@example.com' ? 10 : 100, resetsAt: Date.now() + 60_000 }] };
    };
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      requested.resolve();
      await release.promise;
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    await pcOwner.call('threads.update', { threadId: agentId, accountId: account.id });
    await requested.promise;
    signIn('new@example.com');
    release.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    expect(reads).toEqual(['old@example.com', 'new@example.com']);
    expect(prompts.get(agentId)).toHaveLength(1);
    expect(pc.core.threads.resumes.entry(agentId)?.recovery?.detail).toBe(LIMIT_SWITCH_NO_QUOTA);
  } finally { release.resolve(); }
});

test.each(['delivered', 'removed', 'archived after removal', 'rejoined'] as const)('a remote quota resume in transit receives a confirmed Stop only when delivered (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawn, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const requested = Promise.withResolvers<void>(), permitted = Promise.withResolvers<unknown>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      requested.resolve();
      if (outcome === 'rejoined') await release.promise;
      const response = await request(peer, operation, payload);
      permitted.resolve(response);
      if (outcome !== 'rejoined') await release.promise;
      return response;
    }) as typeof pc.core.coordination.request;
    const resetsAt = Date.now() + 800;
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt } });
    if (outcome === 'rejoined') {
      // Asked nothing yet, the parent knows the resume only from the child's report of its retry: its Stop waits for one it knows of.
      await requested.promise;
      await waitFor(() => desk.core.delegation.remote.members(threadId)[0]?.thread.retry?.resetsAt === resetsAt);
    } else expect(await permitted.promise).toEqual({ allowed: true });
    if (outcome !== 'delivered') {
      const send = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((peer, operation, payload) => operation === 'group.sync' || operation === 'delegation.stop'
        ? Promise.reject(new Error('Member is unreachable')) : send(peer, operation, payload)) as typeof desk.core.coordination.request;
      desk.core.group.remove(pcId);
      if (outcome === 'rejoined') {
        expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
        expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
        await pc.core.group.leave();
        desk.core.coordination.request = send;
        await pc.core.group.join((await desk.core.group.invite()).invite);
        release.resolve();
        expect(await permitted.promise).toEqual({ allowed: false });
        await waitFor(() => !pc.core.threads.resumes.planned(agentId));
        expect(prompts.get(agentId)).toHaveLength(1);
        return;
      }
      if (outcome === 'removed') {
        expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
        expect(await owner.call('turns.stop', { threadId })).toEqual({ stopped: false, pending: 1 });

        await owner.call('turns.start', { threadId, prompt: 'Review the glossary HOLD-ON' });
        await waitFor(() => held.has(threadId));
        let out = '', err = '';
        const code = await runCli(['thread', 'stop', threadId, '--core', desk.url], {
          out: text => { out += text; }, err: text => { err += text; },
          env: { BOITE_TOKEN: desk.token }, cwd: desk.dataDir,
        });
        expect({ code, err, lines: out.trim().split('\n') }).toEqual({
          code: 0, err: '', lines: ['stopped: yes', 'stops awaiting another machine: 1'],
        });
      } else {
        const archive = () => owner.call('threads.archive', { threadId, archived: true });
        expect(await archive()).toMatchObject({ archived: true, pendingRemoteStops: 1 });
        expect(await archive()).toMatchObject({ archived: true, pendingRemoteStops: 1 });
      }
      expect(pc.core.threads.resumes.planned(agentId)).toBe(true);
      return;
    }
    expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 1 });
    expect(pc.core.threads.resumes.planned(agentId)).toBe(false);
    release.resolve();
    expect((await owner.call('delegation.wait', { threadId, agentId })).state).toBe('result_available');
    expect(prompts.get(agentId)).toHaveLength(1);
  } finally { release.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// The planner's resume of a remote child asks its parent first: a restart's continuation of that resume does too, on
// the seat it ran on as on another. Before, it went at once, past a Stop the parent still had on its way.
test.each(['stopped', 'approved', 'approved after a new agent list'] as const)('a restart continues a remote child\'s cut quota resume only once its parent confirms it (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawnResumingChild, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    expect(pc.core.journal.turnRequest(agentId, `limit-resume_${pc.core.journal.listTurns(agentId)[0]!.id}`)?.turn_id).toBe(cut.id);
    if (outcome === 'stopped') {
      // The parent's Stop of the child waits in its outbox, not yet applied there.
      const request = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
        : request(peer, operation, payload)) as typeof desk.core.coordination.request;
      expect(await owner.call('delegation.stop', { threadId, agentId })).toEqual({ stopped: 0, pending: 1 });
    }
    await pc.core.threads.handoff.begin(0);
    expect(pc.core.journal.getTurn(cut.id)?.status).toBe('stopped');
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (outcome !== 'approved' && operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    const asked = () => confirmations.mock.calls.filter(([, operation]) => operation === 'delegation.resume').length;
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`);
    if (outcome === 'approved') {
      await waitFor(() => receipt() !== null && held.has(agentId), 5_000);
      // Asked at admission, then again by its launch guard once its file checkpoint waited.
      expect({ asked: asked(), prompts: prompts.get(agentId)!.length, turns: next.core.journal.listTurns(agentId).length }).toEqual({ asked: 2, prompts: 3, turns: 3 });
      held.get(agentId)!();
      return;
    }
    if (outcome === 'approved after a new agent list') {
      // The agent has no quota reader: its reset stays the proof under the new list, and nothing reads a room it cannot give.
      await waitFor(() => asked() === 1);
      next.core.bus.emit('providers.updated', next.core.providers.list());
      confirmation.resolve();
      await waitFor(() => next.core.threads.resumes.entry(agentId)?.recovery !== undefined || receipt() !== null, 5_000);
      expect({ receipt: receipt() !== null, refusal: next.core.threads.resumes.entry(agentId)?.recovery?.detail }).toEqual({ receipt: true, refusal: undefined });
      await waitFor(() => prompts.get(agentId)!.length === 3);
      held.get(agentId)!();
      return;
    }
    const remoteState = () => desk.core.delegation.remote.child(threadId, agentId)?.state;
    await waitFor(() => asked() === 1 && remoteState()?.restarting === true);
    // Let startup send its state while confirmation is still pending.
    await waitFor(() => next.core.delegation.remote.waiting(desk.core.coordination.card().coreId).reports === 0);
    confirmation.resolve();
    await waitFor(() => next.core.threads.resumes.entry(agentId)?.recovery !== undefined || receipt() !== null, 5_000);
    await Bun.sleep(100);
    expect({ pendingStop: desk.core.delegation.remote.waiting(pcId).stops, receipt: receipt() !== null, asked: asked(), dispatched: prompts.get(agentId)!.length - 2 })
      .toEqual({ pendingStop: 1, receipt: false, asked: 1, dispatched: 0 });
    await waitFor(() => remoteState()?.lastTurn?.id === cut.id && remoteState()?.restarting !== true);
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a targeted Stop of a remote child whose cut the general handoff carried ended that wait but never sent its parent the stopped turn.
test('a targeted Stop of a remote child while its handoff continuation waits for the parent sends the stopped result once', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, threadId, spawnResumingChild, pcId } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    expect(pc.core.journal.getTurn(cut.id)?.status).toBe('stopped');
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    const letter = spyOn(next.core.delegation.remote, 'letter');
    const sentResults = () => letter.mock.calls.filter(([, sent]) => sent.origin === 'result').length;
    await waitFor(() => confirmations.mock.calls.some(([, operation]) => operation === 'delegation.resume'), 5_000);
    const carried = { general: next.core.threads.handoff.inheritedTurns().get(cut.id) ?? null, cuts: next.core.journal.getSetting('delegation-restart-cut') ?? null };
    const stopped = await owner.call('delegation.stop', { threadId, agentId });
    await waitFor(() => desk.core.delegation.remote.waiting(pcId).stops === 0);
    confirmation.resolve();
    await Bun.sleep(500);
    expect({ carried, stopped, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, sentResults: sentResults() })
      .toEqual({ carried: { general: 'running', cuts: null }, stopped: { stopped: 1 }, receipt: false, dispatched: 0, sentResults: 1 });
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0);
    expect(received()).toHaveLength(1);
    expect(received()[0]!.text).toContain('stopped');
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the child machine's own Stop cleared the handoff first, so the stopped cut owed its parent nothing; with that clearing failing, nothing committed at all.
test.each(['cleared', 'its handoff clearing fails'] as const)('a Stop on the child\'s own machine of a remote child whose cut the handoff carries commits its result first (%s)', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    const confirmations = spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') await confirmation.promise;
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    let next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => confirmations.mock.calls.some(([, operation]) => operation === 'delegation.resume'), 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    if (outcome === 'its handoff clearing fails') journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') throw new Error('injected handoff clearing failure');
      return clear(key);
    }) as typeof journal.deleteSetting;
    const childOwner = await next.connect();
    const letter = spyOn(next.core.delegation.remote, 'letter');
    const stopped = await childOwner.call('turns.stop', { threadId: agentId }).catch(() => 'failed');
    const committed = { marker: journal.stopRequested(cut.id), owedOrSent: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined || letter.mock.calls.some(([, sent]) => sent.origin === 'result') };
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    // Settled in this core, with the parent's answer still pending and no restart.
    await waitFor(() => received().length > 0 && !desk.core.delegation.remote.busy(threadId), 5_000).catch(() => undefined);
    const settled = { received: received().length, busy: desk.core.delegation.remote.busy(threadId), owed: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined };
    journal.deleteSetting = clear;
    // Neither a later restart nor the parent's late answer adds a result or a continuation.
    await next.server.stop();
    await next.core.close();
    next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    confirmation.resolve();
    await Bun.sleep(500);
    expect({ stopped, committed, settled, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ stopped: { stopped: true }, committed: { marker: true, owedOrSent: true }, settled: { received: 1, busy: false, owed: false }, receipt: false, dispatched: 0, received: 1 });
  } finally { confirmation.resolve(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a Stop that committed on a queued continuation but failed before releasing it left that turn in the scheduler, which then ran it.
test('a committed Stop of a queued remote continuation keeps it from running after its queue release failed', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  let block = true;
  let blocked: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const canRun = Delegation.prototype.canRun;
    blocked = spyOn(Delegation.prototype, 'canRun').mockImplementation(function (this: Delegation, id, ...rest) {
      return (id !== agentId || !block) && canRun.call(this, id, ...rest);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null);
    const id = next.core.journal.turnRequest(agentId, `restart_${cut.id}`)!.turn_id;
    expect(next.core.scheduler.stopTarget(agentId)).toBe(id);
    const journal = next.core.journal;
    const release = spyOn(next.core.scheduler, 'stop').mockImplementationOnce(() => { throw new Error('injected queue release failure'); });
    let failure: string | undefined;
    try { next.core.delegation.stop(agentId); } catch (error) { failure = (error as Error).message; }
    const marker = journal.stopRequested(id);
    release.mockRestore();
    block = false;
    next.core.scheduler.retry();
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => journal.getTurn(id)?.status !== 'queued', 5_000).catch(() => undefined);
    await waitFor(() => received().length > 0, 3_000).catch(() => undefined);
    await Bun.sleep(200);
    expect({ failure, marker, status: journal.getTurn(id)?.status, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ failure: 'injected queue release failure', marker: true, status: 'stopped', dispatched: 0, received: 1 });
  } finally { blocked?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the settlement of a Stop made during the restart grace dropped its marker after the handoff write failed: delegation cut the turn again and the next core continued it.
test('a Stop by exact ID of a remote child during the restart grace holds when its handoff write fails', async () => {
  const settle = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => settle.promise);
  const { desk, pc, pcOwner, threadId, spawn } = await setup();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    const running = pc.core.journal.listTurns(agentId)[0]!;
    const handoff = pc.core.threads.handoff.begin(60_000);
    await waitFor(() => !held.has(agentId));
    const journal = pc.core.journal;
    const save = journal.setSetting.bind(journal);
    journal.setSetting = ((key: string, value: unknown) => {
      if (key === 'restart-handoff') throw new Error('injected handoff write failure');
      return save(key, value);
    }) as typeof journal.setSetting;
    const stopped = await pcOwner.call('turns.stop', { threadId: agentId, expectedTurnId: running.id }).catch(() => 'failed');
    journal.setSetting = save;
    settle.resolve();
    await handoff;
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0, 5_000).catch(() => undefined);
    const settled = { status: journal.getTurn(running.id)?.status, received: received().length };
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await Bun.sleep(500);
    expect({ stopped, settled, receipt: next.core.journal.turnRequest(agentId, `restart_${running.id}`) !== null, prompts: prompts.get(agentId)!.length, received: received().length })
      .toEqual({ stopped: { stopped: true }, settled: { status: 'stopped', received: 1 }, receipt: false, prompts: 1, received: 1 });
  } finally { settle.resolve(); }
});

// Before, the parent confirmed a switched cut before its room read, so a Stop or a toggle during the read came too late; and a refusal of a remote cut sent its parent nothing.
test.each(['the parent stops it', 'automatic resume is turned off', 'the new account has no room'] as const)('a remote child\'s cut quota resume on a switched account settles once when, during its room read, %s', async outcome => {
  const { held, prompts } = answering();
  const { desk, pc, owner, pcOwner, threadId, spawnResumingChild } = await setup();
  const { marginMs } = LIMIT_RESUME;
  const read = Promise.withResolvers<{ model?: string } | null>();
  const order: string[] = [];
  LIMIT_RESUME.marginMs = 0;
  let rooms: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    const seat = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    await pcOwner.call('threads.update', { threadId: agentId, accountId: seat.id });
    rooms = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => {
      order.push('read');
      const room = await read.promise;
      order.push('read done');
      return room;
    });
    const peer = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
    spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') order.push('confirm');
      return peer(member, operation, payload);
    });
    await pc.server.stop();
    await pc.core.close();
    const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
    cores.unshift(next);
    await waitFor(() => order.includes('read'), 5_000);
    await Bun.sleep(100);
    if (outcome === 'the parent stops it') {
      // Only the Stop's transport waits.
      const request = desk.core.coordination.request.bind(desk.core.coordination);
      desk.core.coordination.request = ((member, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
        : request(member, operation, payload)) as typeof desk.core.coordination.request;
      await owner.call('delegation.stop', { threadId, agentId });
    }
    if (outcome === 'automatic resume is turned off') await next.core.settings.set({ autoResumeLimitedThreads: false });
    read.resolve(outcome === 'the new account has no room' ? null : {});
    const received = () => desk.core.delegation.get(threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result');
    await waitFor(() => received().length > 0 || next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ order, receipt: next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null, dispatched: prompts.get(agentId)!.length - 2, received: received().length })
      .toEqual({ order: outcome === 'the parent stops it' ? ['read', 'read done', 'confirm'] : ['read', 'read done'], receipt: false, dispatched: 0, received: 1 });
  } finally { read.resolve(null); rooms?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

/** A remote child's usage limit resume, cut by a restart handoff on `pc`, then moved to another seat there: the next core reads that seat's room. */
async function cutOnSwitchedSeat(s: Awaited<ReturnType<typeof setup>>, held: ReturnType<typeof answering>['held'], prompts: ReturnType<typeof answering>['prompts']) {
  const { agentId, cut } = await s.spawnResumingChild(held, prompts);
  await s.pc.core.threads.handoff.begin(0);
  const seat = s.pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  await s.pcOwner.call('threads.update', { threadId: agentId, accountId: seat.id });
  const received = () => s.desk.core.delegation.get(s.threadId).messages.filter(letter => letter.from.threadId === agentId && letter.origin === 'result').length;
  return { agentId, cut, seat, received };
}

async function restartCore(pc: TestCore): Promise<TestCore> {
  await pc.server.stop();
  await pc.core.close();
  const next = await startTestCore({ dataDir: pc.dataDir, port: Number(new URL(pc.url).port) });
  cores.unshift(next);
  return next;
}

// Before, the room read before the parent's confirmation stood after it even when the seat signed in again meanwhile: the continuation ran on credentials nobody read.
test('a remote child\'s cut quota resume reads its room again when its seat reconnects as the same login during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs } = LIMIT_RESUME;
  const confirmation = Promise.withResolvers<void>();
  const order: string[] = [];
  // The login read first has room; after the reconnect, the same login has none.
  const rooms: ({ model?: string } | null)[] = [{}, null];
  LIMIT_RESUME.marginMs = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, seat, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => { order.push('read'); return rooms.shift() ?? null; });
    const peer = s.desk.core.delegation.remote.peer.bind(s.desk.core.delegation.remote);
    spyOn(s.desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
      if (operation === 'delegation.resume') { order.push('confirm'); await confirmation.promise; }
      return peer(member, operation, payload);
    });
    const next = await restartCore(s.pc);
    await waitFor(() => order.includes('confirm'), 5_000);
    const reconnected = next.core.accounts.require(seat.id);
    next.core.journal.putAccount(reconnected);
    next.core.bus.emit('accounts.updated', reconnected);
    confirmation.resolve();
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null;
    await waitFor(() => received() > 0 || receipt(), 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ order, receipt: receipt(), dispatched: prompts.get(agentId)!.length - 2, received: received() })
      .toEqual({ order: ['read', 'confirm', 'read'], receipt: false, dispatched: 0, received: 1 });
  } finally { confirmation.resolve(); reads?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

// Before, the planner read a switched child's room again after its parent confirmed and went on that reading, so a Stop the parent filed during it came too late.
test('a switched remote child whose seat reconnects during the parent\'s confirmation is read and asked again, and a Stop filed during that read refuses it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, owner, pcOwner, threadId, spawn } = await setup();
  const requested = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const agentId = child.thread.id;
    await waitFor(() => held.has(agentId));
    held.get(agentId)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
    await waitFor(() => pc.core.threads.resumes.planned(agentId));
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    const signIn = () => {
      const next = { ...pc.core.accounts.require(account.id), identity: 'seat@example.com' };
      pc.core.journal.putAccount(next);
      pc.core.bus.emit('accounts.updated', next);
    };
    signIn();
    const order: string[] = [];
    let stopped: unknown;
    pc.core.quotas.readCurrent = async accountId => {
      order.push('read');
      if (order.filter(step => step === 'read').length === 2) {
        // Only the Stop's transport waits: the parent refuses a resume while it is in transit.
        const request = desk.core.coordination.request.bind(desk.core.coordination);
        desk.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.stop' ? Promise.reject(new Error('Stop delayed'))
          : request(peer, operation, payload)) as typeof desk.core.coordination.request;
        stopped = await owner.call('delegation.stop', { threadId, agentId });
      }
      return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Switched', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'primary', label: '5 hours', usedPercent: 10, resetsAt: Date.now() + 60_000 }] };
    };
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation !== 'delegation.resume') return request(peer, operation, payload);
      order.push('confirm');
      if (order.filter(step => step === 'confirm').length === 1) {
        requested.resolve();
        await release.promise;
      }
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    await pcOwner.call('threads.update', { threadId: agentId, accountId: account.id });
    await requested.promise;
    // The same login signs in again while the parent answers.
    signIn();
    release.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(agentId));
    await Bun.sleep(200);
    expect({ order, stopped, dispatched: prompts.get(agentId)!.length - 1, detail: pc.core.threads.resumes.entry(agentId)?.recovery?.detail })
      .toEqual({ order: ['read', 'confirm', 'read', 'confirm'], stopped: { stopped: 0, pending: 1 }, dispatched: 0, detail: PARENT_REFUSED_RESUME });
  } finally { release.resolve(); }
});

// Before, a refused remote cut owed its parent the stopped turn before its handoff entry went: with that write failing, the next core sent the result and admitted the cut too.
test('a remote child\'s refused cut whose handoff write fails owes its parent nothing, and a later core that finds room continues it', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs } = LIMIT_RESUME;
  const read = Promise.withResolvers<{ model?: string } | null>();
  LIMIT_RESUME.marginMs = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(() => read.promise);
    let next = await restartCore(s.pc);
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    let failed = 0;
    journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff') { failed++; throw new Error('injected handoff write failure'); }
      return clear(key);
    }) as typeof journal.deleteSetting;
    read.resolve(null);
    await waitFor(() => failed > 0, 5_000).catch(() => undefined);
    await Bun.sleep(300);
    const refused = { failed: failed > 0, owed: journal.getSetting(`delegation-composer-result:${cut.id}`) !== undefined, received: received() };
    journal.deleteSetting = clear;
    reads.mockImplementation(async () => ({}));
    next = await restartCore(next);
    const receipt = () => next.core.journal.turnRequest(agentId, `restart_${cut.id}`) !== null;
    await waitFor(() => receipt() && held.has(agentId), 5_000).catch(() => undefined);
    await Bun.sleep(300);
    expect({ refused, receipt: receipt(), dispatched: prompts.get(agentId)!.length - 2, received: received() })
      .toEqual({ refused: { failed: true, owed: false, received: 0 }, receipt: true, dispatched: 1, received: 0 });
    held.get(agentId)?.();
  } finally { read.resolve(null); reads?.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});

test('remote child questions update the parent question summary and clear after another client answers', async () => {
  answering();
  const { desk, pc, owner, pcOwner, threadId, pcId, spawn } = await setup();
  const child = await spawn('Read the notes', '--project', 'notes', '--request-id', 'chatbar-question');
  await waitFor(() => pc.core.threads.require(child.thread.id).status === 'idle');
  let alerts: unknown;
  owner.on('thread.updated', row => { if (row.id === threadId) alerts = row.subagentQuestions; });
  const question = await pcOwner.call('questions.ask', { threadId: child.thread.id, text: 'Which index?', options: [] });
  await waitFor(() => desk.core.delegation.remote.members(threadId).some(agent => agent.needsInput?.some(input => input.kind === 'question')));
  const row = (await owner.call('threads.list', {})).find(row => row.id === threadId)!;
  const expected = [{ threadId: child.thread.id, title: child.thread.title, machine: { coreId: pcId, name: child.machine!.name } }];
  expect(row.subagentQuestions).toEqual(expected);
  await waitFor(() => Array.isArray(alerts) && alerts.length > 0);
  expect(alerts).toEqual(expected);
  await pcOwner.call('questions.answer', { threadId: child.thread.id, questionId: question.questionId, optionIds: [], text: 'custom index' });
  await waitFor(() => Array.isArray(alerts) && alerts.length === 0);
});

/** A second provider on the echo driver, signed in, that the parent does not run on. */
async function twinProvider(h: TestCore, owner: CoreClient): Promise<void> {
  const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8')) as Record<string, unknown>;
  mkdirSync(join(h.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(h.dataDir, 'providers', 'twin.json'), JSON.stringify({ ...shipped, id: 'twin', name: 'Twin', shortName: 'Twin', models: TWIN_MODELS }));
  expect((await owner.call('providers.reload', {})).rejected).toEqual([]);
  h.core.accounts.ensureDefaults();
}

test('remote delegation keeps the effort encoded in an allowed legacy model', async () => {
  answering();
  const { desk, pc, owner, pcOwner, threadId, machine, cli, spawn } = await setup();
  await twinProvider(desk, owner);
  await twinProvider(pc, pcOwner);
  const account = desk.core.accounts.list().find(row => row.providerId === 'twin')!;
  const thread = desk.core.threads.require(threadId);
  desk.core.journal.putThread({ ...thread, providerId: 'twin', accountId: account.id, model: 'twin-b-low', effort: null });
  const config = desk.core.delegation.config(threadId);
  await owner.call('delegation.configure', { threadId, config: { ...config, anyModel: false } });
  const denied = await cli(['delegate', 'spawn', 'Wrong level', '--machine', machine, '--project', 'notes', '--model', 'twin-b-max']);
  expect(denied.err).toContain('limited subagents');
  const overridden = await cli(['delegate', 'spawn', 'Wrong level alone', '--machine', machine, '--project', 'notes', '--effort', 'max']);
  expect(overridden.err).toContain('limited subagents');
  const child = await spawn('Allowed level', '--project', 'notes', '--model', 'twin-b-low');
  expect(pc.core.threads.require(child.thread.id)).toMatchObject({ model: 'twin-b', effort: 'low' });
});

test('a subagent on another machine runs on the parent\'s model there, or on the one named from that machine\'s list, in the project named like the parent\'s', async () => {
  const { prompts } = answering();
  const { desk, pc, owner, pcOwner, threadId, notes, notesPath, machine, cli, spawn, childrenOnPc } = await setup();
  await twinProvider(pc, pcOwner);
  const parent = desk.core.threads.require(threadId);
  const config = desk.core.delegation.config(threadId);
  await owner.call('delegation.configure', { threadId, config: { ...config, anyModel: false } });
  expect((await owner.call('delegation.models', { threadId, machine })).anyModel).toBe(false);
  await owner.call('delegation.configure', { threadId, config });
  const remoteCatalog = await owner.call('delegation.models', { threadId, machine });
  expect(remoteCatalog.anyModel).toBe(true);
  expect(remoteCatalog.choices.find(row => row.model === 'twin-b')?.aliases).toContainEqual({ id: 'twin-b-max', effort: 'max' });

  // Without --project it takes the project of that machine named like the parent's; the PC has none.
  const unnamed = await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--request-id', 'model-0']);
  expect(unnamed.err).toContain('has no project named test; name one of its projects with --project: Notes');
  expect(desk.core.delegation.remote.holds(threadId, 'model-0')).toBe(false);
  const testPath = join(pc.dataDir, 'test');
  mkdirSync(testPath, { recursive: true });
  const sameName = await pcOwner.call('projects.add', { path: testPath, name: 'test' });
  const plain = await spawn('Read the notes', '--request-id', 'model-1');
  expect(plain.machine).toEqual({ coreId: pc.core.coordination.card().coreId, name: pc.core.coordination.identity().name });
  expect(pc.core.threads.require(plain.thread.id)).toMatchObject({ projectId: sameName.id, cwd: testPath, providerId: parent.providerId, model: parent.model });
  expect(desk.core.journal.getThread(plain.thread.id)).toBeNull();
  await waitFor(() => prompts.has(plain.thread.id));
  const first = prompts.get(plain.thread.id)![0]!;
  expect(first).toContain(`for parent agent ${threadId} on ${desk.core.coordination.identity().name}, another machine of the user's`);
  expect(first).toContain('You cannot start subagents or threads.');
  const message = pc.core.journal.listMessages(plain.thread.id).find(message => message.role === 'user')!;
  expect(message.parts[0]).toMatchObject({ type: 'text', displayText: 'Read the notes', startedBy: {
    threadId, title: parent.title, projectId: parent.projectId, project: 'test', machine: desk.core.coordination.identity().name,
  } });

  const named = await spawn('Read the notes', '--project', 'notes', '--model', 'twin/twin-b-max', '--effort', 'low', '--request-id', 'model-2');
  expect(pc.core.threads.require(named.thread.id)).toMatchObject({ projectId: notes.id, cwd: notesPath, providerId: 'twin', model: 'twin-b', effort: 'low' });
  expect(named.profileId).toBe('twin/twin-b');

  // A model the PC lacks: refused with the PC's list, and no delegation.start is sent.
  // Two machines that just met also swap their mochis, about 2 s later: that request is not counted.
  const asked: string[] = [];
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => { if (operation !== 'bot.roster') asked.push(operation); return request(peer, operation, payload); }) as typeof desk.core.coordination.request;
  const before = pc.core.journal.listThreads().length;
  const missing = await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--model', 'echo/missing', '--request-id', 'model-3']);
  expect(missing.err).toContain(`model: no installed model matches "echo/missing"; run boite delegate models --machine ${machine}`);
  const refusal = await desk.core.delegation.remote.spawn({ threadId, task: 'Read', machine, project: 'notes', model: 'echo/missing', requestId: 'model-4' }).catch((error: unknown) => error);
  expect(refusal).toMatchObject({ data: { field: 'model', expected: expect.arrayContaining(['echo/echo', 'twin/twin-a', 'twin/twin-b']) } });
  expect(asked).toEqual(['delegation.catalog', 'delegation.catalog']);
  expect(pc.core.journal.listThreads()).toHaveLength(before);
  expect(desk.core.delegation.remote.holds(threadId, 'model-3')).toBe(false);
  expect(childrenOnPc()).toHaveLength(1);
});

test('a machine whose model list outgrows a request body still lists it to the rest of its group', async () => {
  answering();
  const { pc, owner, pcOwner, threadId, machine, cli } = await setup();
  // Douane's routes put about 1 200 models on one machine (boite-m3, 2026-11-04): an answer past 256 KiB once sealed.
  const many: ModelInfo[] = Array.from({ length: 1400 }, (_, index) => ({ id: `route-${index}/model-with-a-long-name-${index}`, name: `Routed model number ${index}`, effort: TWIN_MODELS[0]!.effort }));
  const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8')) as Record<string, unknown>;
  mkdirSync(join(pc.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(pc.dataDir, 'providers', 'twin.json'), JSON.stringify({ ...shipped, id: 'twin', name: 'Twin', shortName: 'Twin', models: many }));
  expect((await pcOwner.call('providers.reload', {})).rejected).toEqual([]);
  pc.core.accounts.ensureDefaults();

  const listed = await owner.call('delegation.models', { threadId, machine });
  expect(listed.choices.filter(choice => choice.providerId === 'twin')).toHaveLength(1400);
  const printed = await cli(['delegate', 'models', '--machine', machine]);
  expect(printed.err).toBe('');
  expect(printed.out).toContain('twin/route-1399/model-with-a-long-name-1399');
  expect(Buffer.byteLength(JSON.stringify(listed))).toBeGreaterThan(262_144);
});

test('when no address answers and the owner app relays a readable refusal, the error names the relay, its status and the addresses\' failure', async () => {
  answering();
  const { desk, machine, cli } = await setup();
  const group = desk.core.group as unknown as { routes(coreId: string): string[] | null };
  const routes = group.routes.bind(group);
  group.routes = coreId => routes(coreId) === null ? null : ['http://127.0.0.1:9'];
  const bridge = desk.core.coordination.bridge;
  bridge.available = () => true;
  bridge.request = async () => ({ status: 503, body: 'message body exceeds 262144 bytes', signature: '' });
  const failed = await cli(['delegate', 'models', '--machine', machine]);
  expect(failed.err).not.toContain('in the clear');
  expect(failed.err).toContain('through the owner app: the owner app relay answered HTTP 503: message body exceeds 262144 bytes');
});

test('a machine whose owner did not let the group start work there refuses, with the setting to propose', async () => {
  answering();
  const { desk, pc, owner, threadId, machine, cli, childrenOnPc } = await setup(false);
  const refused = await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--request-id', 'off-1']);
  expect(refused.err).toContain(`boite settings request groupThreads true --machine ${machine} --why`);
  expect(childrenOnPc()).toHaveLength(0);
  expect(pc.core.journal.listThreads().filter(thread => thread.title === 'Read the notes')).toHaveLength(0);
  expect((await owner.call('delegation.get', { threadId })).agents).toHaveLength(0);
  // Nothing is kept of it: the same request id asks again once the owner allows it.
  expect(desk.core.delegation.remote.holds(threadId, 'off-1')).toBe(false);
  await pc.core.settings.set({ groupThreads: true });
  expect((await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--request-id', 'off-1'])).err).toBe('');
  expect(childrenOnPc()).toHaveLength(1);
});

test('the result wakes the parent once, as a result letter from that machine, and delegate wait settles on it', async () => {
  const { held, wakes } = answering();
  const { desk, pc, owner, threadId, pcId, deskId, pcName, cli, spawn } = await setup();
  const reports: unknown[] = [];
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => {
    if (operation === 'delegation.report') reports.push(payload);
    return report(peer, operation, payload);
  }) as typeof pc.core.coordination.request;

  const child = await spawn('Read the notes HOLD-ON', '--project', 'notes', '--title', 'Read the notes', '--request-id', 'result-1');
  await waitFor(() => held.has(child.thread.id));
  // A wait taken while it runs ends when its result crosses back.
  const waited = cli(['delegate', 'wait', child.thread.id, '--timeout', '10']);
  held.get(child.thread.id)!();
  const settled = await waited;
  expect(settled.err).toBe('');
  expect(settled.out).toContain('state: result_available');
  expect(settled.out).toContain('result: Done in notes');

  await waitFor(() => wakes(threadId) === 1 && desk.core.threads.require(threadId).status === 'idle');
  const [result] = (await owner.call('delegation.get', { threadId })).messages.filter(letter => letter.origin === 'result');
  expect(result).toMatchObject({ from: { coreId: pcId, threadId: child.thread.id, machine: pcName }, status: 'delivered' });
  expect(result!.text).toBe('Read the notes: done\nDone in notes');

  // That machine sends the same reports again, as after an answer it did not hear: nothing new is filed or woken.
  const deskPeer = pc.core.group.peers().find(peer => peer.coreId === deskId)!;
  for (const payload of reports) await report(deskPeer, 'delegation.report', payload);
  const filed = desk.core.journal.db.query("SELECT count(*) AS n FROM delegation_messages WHERE sender_id = ? AND request_id GLOB 'result:*'").get(`${pcId}:${child.thread.id}`) as { n: number };
  expect(filed.n).toBe(1);
  expect(desk.core.journal.db.query("SELECT count(*) AS n FROM delegation_messages WHERE root_id = ? AND status = 'received'").get(threadId)).toEqual({ n: 0 });
  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');
  expect(wakes(threadId)).toBe(1);
});

test('a result the member could not send waits there, and arrives once the caller can be reached', async () => {
  const { wakes } = answering();
  const { desk, pc, owner, threadId, deskId, spawn } = await setup();
  let away = true, failures = 0;
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => {
    if (operation === 'delegation.report' && away) { failures++; return Promise.reject(new Error('connect ECONNREFUSED')); }
    return report(peer, operation, payload);
  }) as typeof pc.core.coordination.request;

  const child = await spawn('Read the notes', '--project', 'notes', '--request-id', 'away-1');
  await waitFor(() => failures > 0 && pc.core.threads.require(child.thread.id).status === 'idle' && pc.core.delegation.remote.waiting(deskId).reports > 0);
  expect(wakes(threadId)).toBe(0);
  expect((await owner.call('delegation.get', { threadId })).agents[0]?.result ?? null).toBeNull();

  away = false;
  await pc.core.delegation.remote.flush(deskId);
  expect(pc.core.delegation.remote.waiting(deskId).reports).toBe(0);
  await waitFor(() => wakes(threadId) === 1);
  expect(desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.result).toBe('Done in notes');
});

test('a remote Stop result arrives while the parent team is paused after restart', async () => {
  const { held, wakes } = answering();
  const { desk, pc, pcOwner, threadId, deskId, pcId, spawn } = await setup();
  const past = await spawn('Finish one task', '--project', 'notes', '--request-id', 'past');
  await waitFor(() => wakes(threadId) === 1);
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--title', 'Stopped reader', '--request-id', 'stopped-away');
  await waitFor(() => held.has(child.thread.id));
  const cut = pc.core.journal.runningTurn(child.thread.id)!;

  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = ((peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload)) as typeof pc.core.coordination.request;
  await pcOwner.call('turns.stop', { threadId: child.thread.id });
  await waitFor(() => pc.core.journal.getTurn(cut.id)?.status === 'stopped' && pc.core.delegation.remote.waiting(deskId).reports > 0);

  const draining = desk.core.drain(0);
  desk.core.journal.db.query("UPDATE delegation_messages SET status = 'received', data = json_set(data, '$.status', 'received') WHERE sender_id = ?").run(`${pcId}:${past.thread.id}`);
  await draining;
  await desk.server.stop();
  await desk.core.close();
  const resumed = await startTestCore({ dataDir: desk.dataDir, port: Number(new URL(desk.url).port) });
  cores.unshift(resumed);
  expect(resumed.core.delegation.config(threadId)).toMatchObject({ paused: true, pausedBy: 'restart' });

  const letters = () => resumed.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?').all(`${pcId}:${child.thread.id}`, `result:${cut.id}`) as { status: string }[];
  resumed.core.journal.db.exec(`CREATE TEMP TRIGGER reject_stop_result BEFORE INSERT ON delegation_messages
    WHEN NEW.request_id = 'result:${cut.id}' BEGIN SELECT RAISE(ABORT, 'injected result write failure'); END`);
  away = false;
  try {
    await pc.core.delegation.remote.flush(deskId);
    expect(letters()).toEqual([]);
    expect(pc.core.delegation.remote.waiting(deskId).reports).toBeGreaterThan(0);
  } finally { resumed.core.journal.db.exec('DROP TRIGGER reject_stop_result'); }
  await pc.core.delegation.remote.flush(deskId);
  await waitFor(() => pc.core.delegation.remote.waiting(deskId).reports === 0);
  expect(letters()).toEqual([{ status: 'received' }]);
  expect(wakes(threadId)).toBe(1);
  const owner = await resumed.connect();
  await owner.call('delegation.configure', { threadId, config: { ...resumed.core.delegation.config(threadId), paused: false } });
  await waitFor(() => letters()[0]?.status === 'delivered');
  expect(wakes(threadId)).toBe(2);
  expect(letters()).toEqual([{ status: 'delivered' }]);
});

test('delegation.get and delegate list show the child on the other machine with that machine and its last result', async () => {
  answering();
  const { desk, pc, owner, threadId, pcId, pcName, cli, spawn } = await setup();
  const child = await spawn('Read the notes', '--project', 'notes', '--request-id', 'list-1');
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.result === 'Done in notes');
  const { agents } = await owner.call('delegation.get', { threadId });
  expect(agents).toHaveLength(1);
  expect(agents[0]).toMatchObject({ thread: { id: child.thread.id, parentThreadId: threadId, title: 'Read the notes' }, machine: { coreId: pcId, name: pcName }, result: 'Done in notes', task: 'Read the notes' });
  expect(agents[0]!.resultRef?.agentId).toBe(child.thread.id);
  const list = (await cli(['delegate', 'list'])).out;
  expect(list).toContain(`${child.thread.id} `);
  expect(list).toContain(` on ${pcName} "Read the notes"`);
  expect(list).toContain(`  result: boite delegate result ${child.thread.id} ${agents[0]!.resultRef!.turnId}`);
  expect((await cli(['delegate', 'list', '--details'])).out).toContain('  result: Done in notes');
  // Its full result is read from that machine.
  const page = await cli(['delegate', 'result', child.thread.id, agents[0]!.resultRef!.turnId]);
  expect(page.out).toContain('Done in notes');

  const params = { threadId, agentId: child.thread.id, turnId: agents[0]!.resultRef!.turnId };
  const reads: unknown[] = [];
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => {
    if (operation === 'delegation.read') reads.push(payload);
    return request(peer, operation, payload);
  }) as typeof desk.core.coordination.request;
  for (const bad of [{ turnId: null }, { offset: '1' }, { limit: 0 }]) {
    const { reason } = await rejection(owner.call('delegation.result', { ...params, ...bad } as RpcParams<'delegation.result'>));
    expect(reason).toMatchObject({ rpc: { code: RpcErrorCode.InvalidParams } });
  }
  expect(reads).toEqual([]);
  // A sealed request must reject malformed pages too, even when it bypasses the caller's validation.
  const peer = pc.core.group.peers().find(member => member.coreId === desk.core.coordination.card().coreId)!;
  expect(await thrown(pc.core.delegation.remote.peer(peer, 'delegation.read', { parentId: threadId, childId: child.thread.id, turnId: params.turnId, offset: '1' }))).toThrow('offset: expected a nonnegative integer');
});

test('a child with a parent on another machine cannot reopen local archives or be reopened by a local agent', async () => {
  const { held } = answering();
  const { pc, pcOwner, notes, spawn } = await setup();
  const child = (await spawn('Read the index HOLD-ON', '--project', 'notes')).thread.id;
  await waitFor(() => held.has(child));
  const local = await pcOwner.call('threads.create', { projectId: notes.id, providerId: 'echo', accountId: pc.core.threads.require(child).accountId });
  const check = async (threadId: string, target: string) => {
    await pcOwner.call('threads.archive', { threadId: target });
    expect(await pcOwner.call('collaboration.archived', { threadId })).not.toContainEqual(expect.objectContaining({ id: target }));
    const { reason } = await rejection(pcOwner.call('collaboration.unarchive', { threadId, target }));
    expect(reason).toMatchObject({ rpc: { code: RpcErrorCode.Refused } });
  };
  await check(child, local.id);
  await pcOwner.call('threads.archive', { threadId: local.id, archived: false });
  await check(local.id, child);
});

test('delegate send reaches the child there and starts a turn, delegate stop stops it, and archiving the parent archives it there', async () => {
  const { prompts, held } = answering();
  const { desk, pc, owner, threadId, cli, spawn } = await setup();
  const idle = await spawn('Read the notes', '--project', 'notes', '--request-id', 'steer-1');
  await waitFor(() => desk.core.delegation.remote.child(threadId, idle.thread.id)?.state?.result === 'Done in notes');

  const sent = await cli(['delegate', 'send', idle.thread.id, 'Now read the second page', '--request-id', 'steer-letter-1']);
  expect(sent.err).toBe('');
  await waitFor(() => (prompts.get(idle.thread.id) ?? []).some(prompt => prompt.includes('Boite delegation messages') && prompt.includes('Now read the second page')));
  expect(desk.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?').get(threadId, 'steer-letter-1')).toEqual({ status: 'delivered' });

  const busy = await spawn('Read every page HOLD-ON', '--project', 'notes', '--title', 'Read every page', '--request-id', 'steer-2');
  await waitFor(() => held.has(busy.thread.id));
  await waitFor(() => ['queued', 'running'].includes(desk.core.delegation.remote.child(threadId, busy.thread.id)?.state?.lastTurn?.status ?? ''));
  const stopped = await cli(['delegate', 'stop', busy.thread.id]);
  expect(stopped.out).toContain('stopped: 1');
  await waitFor(() => !held.has(busy.thread.id) && pc.core.threads.require(busy.thread.id).status !== 'running');
  await waitFor(() => desk.core.delegation.remote.child(threadId, busy.thread.id)?.state?.lastTurn?.status === 'stopped');

  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');
  await owner.call('threads.archive', { threadId });
  await waitFor(() => pc.core.threads.require(idle.thread.id).archived && pc.core.threads.require(busy.thread.id).archived);
});

test('the same request id answers the same child there, even when the first answer was lost; other content is refused', async () => {
  answering();
  const { desk, pc, owner, threadId, deskId, machine, cli, childrenOnPc } = await setup();
  const starts: unknown[] = [];
  let lose = true;
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.start') {
      starts.push(payload);
      if (lose) { lose = false; throw new Error('socket hang up'); }
    }
    return answer;
  }) as typeof desk.core.coordination.request;
  const brief = ['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--request-id', 'same-1'];
  const lost = await cli(brief);
  expect(lost.err).toContain('did not answer: socket hang up');
  expect(lost.err).toContain('the same --request-id answers it');
  expect(childrenOnPc()).toHaveLength(1);
  const [there] = childrenOnPc();

  const again = await cli([...brief, '--json']);
  expect(again.err).toBe('');
  expect((JSON.parse(again.out) as DelegatedAgent).thread.id).toBe(there!.id);
  const once = await cli([...brief, '--json']);
  expect((JSON.parse(once.out) as DelegatedAgent).thread.id).toBe(there!.id);
  expect(childrenOnPc()).toHaveLength(1);
  expect((await owner.call('delegation.get', { threadId })).agents.map(agent => agent.thread.id)).toEqual([there!.id]);

  expect((await cli(['delegate', 'spawn', 'Read other notes', '--machine', machine, '--project', 'notes', '--request-id', 'same-1'])).err).toContain('requestId already used for different content');
  // The member keeps the request too: the same start answers its child, another under that id is refused.
  const peer = desk.core.group.peers().find(member => member.coreId === pc.core.coordination.card().coreId)!;
  const start = starts[0] as Record<string, unknown>;
  expect(await request(peer, 'delegation.start', start)).toMatchObject({ childId: there!.id });
  expect(await thrown(request(peer, 'delegation.start', { ...start, task: 'Read other notes', fingerprint: 'another' }))).toThrow('delegation.start.requestId was already used for different content');
  expect(childrenOnPc()).toHaveLength(1);
  expect(pc.core.delegation.remote.parentOf(there!.id)).toMatchObject({ coreId: deskId, parentId: threadId, requestId: 'same-1' });
});

test('a failed first turn keeps the remote child tracked and the same start answers it once', async () => {
  const { prompts } = answering();
  const { desk, pc, owner, threadId, deskId, machine, childrenOnPc } = await setup();
  const startTurn = pc.core.threads.startTurn.bind(pc.core.threads);
  let starts = 0;
  pc.core.threads.startTurn = () => { starts++; throw new Error('first turn refused'); };
  const params = { threadId, machine, project: 'notes', task: 'Read the notes', requestId: 'failed-first' };
  const first = await owner.call('delegation.spawn', params).catch((error: unknown) => error);
  pc.core.threads.startTurn = (...args) => {
    starts++;
    return startTurn(...args);
  };
  expect(first).toMatchObject({ thread: { status: 'error' } });
  const child = first as DelegatedAgent;
  expect(childrenOnPc().map(thread => thread.id)).toEqual([child.thread.id]);
  expect(pc.core.delegation.remote.parentOf(child.thread.id)).toMatchObject({ coreId: deskId, parentId: threadId, requestId: params.requestId });
  expect(desk.core.delegation.remote.record(threadId, params.requestId)?.childId).toBe(child.thread.id);
  expect((await owner.call('delegation.spawn', params)).thread.id).toBe(child.thread.id);
  expect(starts).toBe(1);
  expect((await owner.call('delegation.get', { threadId })).agents).toMatchObject([{ thread: { id: child.thread.id, status: 'error' } }]);
  expect(await owner.call('delegation.wait', { threadId, agentId: child.thread.id, timeoutMs: 0 })).toMatchObject({ state: 'settled', timedOut: false });
  expect(await thrown(owner.call('delegation.spawn', { ...params, task: 'Different task' }))).toThrow('requestId already used for different content');
  await owner.call('delegation.send', { threadId, toThreadId: child.thread.id, text: 'Try again', requestId: 'after-failed-first' });
  await waitFor(() => prompts.has(child.thread.id));
  expect(starts).toBe(2);
  expect(childrenOnPc()).toHaveLength(1);
});

test('a rolled back remote start leaves no parent link and the request can start a new child', async () => {
  answering();
  const { desk, pc, threadId, machine, cli, spawn, childrenOnPc } = await setup();
  const putThread = pc.core.journal.putThread.bind(pc.core.journal);
  let failedId = '';
  pc.core.journal.putThread = thread => {
    if (pc.core.journal.getSetting(`remote-parent:${thread.id}`)) {
      failedId = thread.id;
      throw new Error('parent transaction refused');
    }
    return putThread(thread);
  };
  const attempt = await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--request-id', 'rollback-first']);
  pc.core.journal.putThread = putThread;
  expect(attempt.err).toContain('peer request failed');
  expect(failedId).not.toBe('');
  expect(pc.core.journal.getThread(failedId)).toBeNull();
  expect(pc.core.journal.getSetting(`remote-parent:${failedId}`)).toBeUndefined();
  expect(pc.core.delegation.remote.parentOf(failedId)).toBeUndefined();
  expect(desk.core.delegation.remote.holds(threadId, 'rollback-first')).toBe(true);
  const child = await spawn('Read the notes', '--project', 'notes', '--request-id', 'rollback-first');
  expect(child.thread.id).not.toBe(failedId);
  expect(childrenOnPc().map(thread => thread.id)).toEqual([child.thread.id]);
});

test('a subagent working for another machine cannot start subagents or threads', async () => {
  answering();
  const { desk, pc, cli, spawn } = await setup();
  await desk.core.settings.set({ groupThreads: true });
  const child = await spawn('Read the notes', '--project', 'notes', '--request-id', 'nested-1');
  const childId = child.thread.id;
  const before = pc.core.journal.listThreads().length;
  const deskBefore = desk.core.journal.listThreads().length;
  expect((await cli(['delegate', 'spawn', 'Read more', '--request-id', 'nested-2'], pc, childId)).err).toContain('delegation supports one level');
  expect((await cli(['delegate', 'spawn', 'Read more', '--machine', desk.core.coordination.card().coreId.slice(0, 8), '--request-id', 'nested-3'], pc, childId)).err).toContain('delegation supports one level');
  expect((await cli(['thread', 'new', 'notes', 'Read more', '--request-id', 'nested-4'], pc, childId)).err).toContain('a delegated agent or workflow step cannot start threads');
  expect((await cli(['thread', 'new', 'test', 'Read more', '--machine', desk.core.coordination.card().coreId.slice(0, 8), '--request-id', 'nested-5'], pc, childId)).err).toContain('a delegated agent or workflow step cannot start threads');
  expect(pc.core.journal.listThreads()).toHaveLength(before);
  expect(desk.core.journal.listThreads()).toHaveLength(deskBefore);
});

test('a member whose Boite does not know these operations is reported too old, and nothing starts', async () => {
  answering();
  const { desk, threadId, machine, cli, childrenOnPc, pc } = await setup();
  // As an older core answers an operation it does not know.
  pc.core.delegation.remote.peer = async () => { throw invalidParams('operation: expected directory, deliver, receipt, search, read, group.sync, group.push, relay.*, thread.start, setting.* or bot.*'); };
  const spawned = await cli(['delegate', 'spawn', 'Read the notes', '--machine', machine, '--project', 'notes', '--request-id', 'old-1']);
  expect(spawned.err).toContain('is too old to run subagents for another machine; the owner updates it in Settings, Machines and updates');
  expect(childrenOnPc()).toHaveLength(0);
  expect(desk.core.delegation.remote.holds(threadId, 'old-1')).toBe(false);
});

test('archiving a parent or removing its project retires an unnamed remote child once it reports', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, deskId, machine, cli, childrenOnPc } = await setup();
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.start') throw new Error('lost start reply');
    return answer;
  }) as typeof desk.core.coordination.request;
  let away = true;
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.report' && away
    ? Promise.reject(new Error('offline')) : report(peer, operation, payload))) as typeof pc.core.coordination.request;
  expect((await cli(['delegate', 'spawn', 'Read HOLD-ON', '--machine', machine, '--project', 'notes', '--request-id', 'archive-lost'])).err).toContain('lost start reply');
  const child = childrenOnPc()[0]!;
  await waitFor(() => held.has(child.id));
  await owner.call('threads.archive', { threadId });
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  await desk.core.delegation.remote.flush(pcId);
  // Before, the archive skipped the child it could not name yet, and it kept working there.
  expect(pc.core.threads.require(child.id).archived).toBe(true);
  expect(held.has(child.id)).toBe(false);

  // Removing the project hides the parent and keeps its delegation so a late report can still retire the child.
  mkdirSync(join(desk.dataDir, 'other'), { recursive: true });
  const project = await owner.call('projects.add', { path: join(desk.dataDir, 'other'), name: 'Other' });
  const parent = desk.core.threads.require(threadId);
  const other = await owner.call('threads.create', { projectId: project.id, providerId: parent.providerId, accountId: parent.accountId, title: 'Second helper' });
  away = true;
  expect((await cli(['delegate', 'spawn', 'Read HOLD-ON', '--machine', machine, '--project', 'notes', '--request-id', 'remove-lost'], desk, other.id)).err).toContain('lost start reply');
  const orphan = childrenOnPc().find(thread => thread.id !== child.id)!;
  await waitFor(() => held.has(orphan.id));
  await owner.call('projects.remove', { projectId: project.id });
  expect(desk.core.journal.getThread(other.id)).toBeNull();
  expect(desk.core.delegation.remote.has(other.id)).toBe(true);
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  await desk.core.delegation.remote.flush(pcId);
  expect(pc.core.threads.require(orphan.id).archived).toBe(true);
  expect(held.has(orphan.id)).toBe(false);

  expect(await owner.call('projects.add', { path: project.path })).toMatchObject({ id: project.id });
  expect(await owner.call('threads.get', { threadId: other.id })).toMatchObject({ id: other.id, archived: false });
});

test('a remote Stop is retried when its intent could not be stored', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const rootLink = pc.core.delegation.remote.parentOf(child.id)!;
  pc.core.journal.db.exec(`CREATE TEMP TRIGGER reject_stop BEFORE UPDATE OF stop_requested ON turns
    WHEN NEW.id = '${turn.id}' AND NEW.stop_requested = 1 BEGIN SELECT RAISE(ABORT, 'injected Stop write failure'); END`);
  try {
    await owner.call('delegation.stop', { threadId, agentId: child.id });
    await desk.core.delegation.remote.flush(pcId);
    expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
    expect(pc.core.delegation.remote.parentOf(child.id)).toEqual(rootLink);
    expect(pc.core.journal.getSetting(`remote-parent:${child.id}`)).toEqual(rootLink);
    expect(pc.core.journal.stopRequested(turn.id)).toBe(false);
    expect(held.has(child.id)).toBe(true);
  } finally { pc.core.journal.db.exec('DROP TRIGGER reject_stop'); }
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
  expect(pc.core.delegation.remote.parentOf(child.id)?.stop).toBeGreaterThan(0);
});

test('a remote Stop resumes applying its committed intent after cleanup fails', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const pause = pc.core.coordination.pause.bind(pc.core.coordination);
  pc.core.coordination.pause = id => { throw new Error(`injected coordination pause failure for ${id}`); };
  // An automatic send can win the race with flush, which returns immediately during a send.
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let answered = false;
  desk.core.coordination.request = (...args) => {
    if (args[1] !== 'delegation.stop') return request(...args);
    // A retry can already be in flight when we check the first failure.
    answered = false;
    return request(...args).finally(() => { answered = true; });
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => answered);
  expect(pc.core.journal.stopRequested(turn.id)).toBe(true);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect(held.has(child.id)).toBe(true);
  pc.core.coordination.pause = pause;
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => desk.core.delegation.remote.waiting(pcId).stops === 0);
  expect(held.has(child.id)).toBe(false);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
});

test('a retried remote Stop cancels old mail and leaves later questions open', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const pending = 101;
  for (let i = 0; i < pending; i++) {
    await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: `before-stop-${i}`, text: `Check page ${i}` });
  }
  const mail = (status: 'received' | 'rejected') => pc.core.journal.db.query('SELECT count(*) AS count FROM delegation_messages WHERE recipient_id = ? AND status = ?').get(child.id, status);
  expect(mail('received')).toEqual({ count: pending });
  const pause = pc.core.coordination.pause.bind(pc.core.coordination);
  pc.core.coordination.pause = () => {
    pc.core.coordination.pause = pause;
    throw new Error('injected coordination pause failure');
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);

  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (peer, operation, payload) => operation === 'delegation.stop'
    ? Promise.reject(new Error('Stop retry delayed')) : request(peer, operation, payload);
  held.get(child.id)!();
  await waitFor(() => !pc.core.threads.isBusy(child.id));
  expect(pc.core.journal.getTurn(turn.id)?.status).toBe('stopped');
  const later = await pcOwner.call('turns.start', { threadId: child.id, prompt: 'Read a new page HOLD-ON' });
  await waitFor(() => held.has(child.id));
  held.get(child.id)!();
  await waitFor(() => pc.core.scheduler.stopTarget(child.id) === undefined);
  expect(pc.core.journal.getTurn(later.id)?.status).toBe('done');
  const { questionId } = await pcOwner.call('questions.ask', { threadId: child.id, text: 'Which index?', options: [] });

  desk.core.coordination.request = request;
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
  expect(mail('rejected')).toEqual({ count: pending });
  expect(await pcOwner.call('questions.list', { threadId: child.id })).toEqual([expect.objectContaining({ id: questionId, turnId: later.id })]);
});

test.each([
  ['a completed turn', { outcome: 'done', legacy: false, status: 'delivered', error: null }],
  ['a saved marker for a completed turn', { outcome: 'done', legacy: true, status: 'delivered', error: null }],
  ['a saved marker for a failed turn', { outcome: 'error', legacy: true, status: 'uncertain', error: 'Provider turn did not complete; not retried automatically' }],
  ['a turn still in the queue', { outcome: 'queued', legacy: false, status: 'rejected', error: 'Agent stopped before provider delivery' }],
] as const)('Stop records delivery after %s behind old uncertain mail', async (_scenario, { outcome, legacy, status, error }) => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read the index', '--project', 'notes');
  await waitFor(() => pc.core.threads.require(child.id).status === 'idle');
  let hold = true;
  const updating = spyOn(pc.core.updates, 'holds').mockImplementation(() => hold);
  restores.push(() => updating.mockRestore());
  const letter = await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: 'current-instruction', text: 'Review HOLD-ON' });
  const current = () => pc.core.journal.lastTurn(child.id);
  await waitFor(() => current()?.status === 'queued');
  const turnId = current()!.id;
  const db = pc.core.journal.db;
  const stored = () => db.query("SELECT status, json_extract(data, '$.error') AS error FROM delegation_messages WHERE id = ?").get(letter.id);
  expect(stored()).toEqual({ status: 'uncertain', error: `Queued for provider turn ${turnId}` });

  // Earlier failed turns leave uncertain letters in history, ahead of this turn's letter.
  const seed = db.query(`INSERT INTO delegation_messages
    SELECT ?1, root_id, sender_id, recipient_id, ?1, fingerprint, status, created_at - 1,
      json_set(data, '$.id', ?1, '$.createdAt', created_at - 1, '$.error', 'Provider turn did not complete; not retried automatically')
    FROM delegation_messages WHERE id = ?2`);
  db.transaction(() => { for (let i = 0; i < 100; i++) seed.run(`failed-instruction-${i}`, letter.id); })();

  if (outcome !== 'queued') {
    hold = false;
    pc.core.scheduler.retry();
    await waitFor(() => held.has(child.id));
    held.get(child.id)!({ status: outcome, sessionId: null, usage: null });
    await waitFor(() => pc.core.journal.getTurn(turnId)?.status === outcome);
  }
  if (legacy) db.query("UPDATE delegation_messages SET status = 'uncertain', data = json_set(data, '$.status', 'uncertain', '$.error', ?) WHERE id = ?")
    .run(`Queued for provider turn ${turnId}`, letter.id);
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  // flush leaves a send already on its way, as when an answer from that machine
  // started one: the Stop is applied there once it leaves this outbox.
  await waitFor(() => desk.core.delegation.remote.waiting(pcId).stops === 0);
  expect(stored()).toEqual({ status, error });
});

test('an outbox retries pending mail after the acknowledgement write fails', async () => {
  const { pc, deskId } = await setup();
  const acknowledged = Promise.withResolvers<void>();
  const sent: string[][] = [];
  const outbox = new Outbox(pc.core, 'test-report:', (_peer, entries) => {
    sent.push(entries.map(entry => entry.key));
    return sent.length === 1 ? acknowledged.promise : Promise.resolve();
  });
  jest.useFakeTimers();
  try {
    outbox.push(deskId, { key: 'state:child' });
    const delivery = thrown(outbox.flush(deskId));
    outbox.push(deskId, { key: 'result:turn' });
    jest.advanceTimersByTime(1_000);
    expect(sent).toEqual([['state:child']]);

    pc.core.journal.db.exec(`CREATE TEMP TRIGGER reject_ack BEFORE INSERT ON settings
      WHEN NEW.key = 'test-report:${deskId}' BEGIN SELECT RAISE(ABORT, 'injected acknowledgement write failure'); END`);
    acknowledged.resolve();
    try { expect(await delivery).toThrow('injected acknowledgement write failure'); }
    finally { pc.core.journal.db.exec('DROP TRIGGER reject_ack'); }
    expect(outbox.entries(deskId).map(entry => entry.key)).toEqual(['state:child', 'result:turn']);

    jest.advanceTimersByTime(15_000);
    await Promise.resolve();
    expect(sent).toEqual([['state:child'], ['state:child', 'result:turn']]);
    expect(outbox.entries(deskId)).toEqual([]);
  } finally {
    outbox.close();
    jest.useRealTimers();
  }
});

test('retrying Stop cleanup keeps the result already owed to a paused parent', async () => {
  const { held, wakes } = answering();
  const { desk, pc, owner, pcOwner, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const turn = pc.core.journal.runningTurn(child.id)!;
  const saved = await pcOwner.call('composer.put', { section: 'inputs', id: child.id, expectedRevision: 0,
    value: { input: { text: '', attachments: [], paused: true, queued: [{ id: 'follow-up', text: 'Read the next page', attachments: [] }] } } });
  expect(saved.accepted).toBe(true);
  held.get(child.id)!({ status: 'stopped', sessionId: `session:${child.id}`, usage: null, queuedInputCancelled: true });
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.execution?.queuedInputSession !== undefined && !pc.core.threads.isBusy(child.id));
  // `flush` returns at once while the timer's own delivery is on its way: where the child stands must have left before reports are held back.
  await waitFor(() => pc.core.delegation.remote.waiting(deskId).reports === 0);
  expect(desk.core.delegation.remote.busy(threadId)).toBe(true);

  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report'
    ? Promise.reject(new Error('report delayed')) : report(peer, operation, payload);
  const state = pc.core.delegation.remote.state.bind(pc.core.delegation.remote);
  pc.core.delegation.remote.state = () => {
    pc.core.delegation.remote.state = state;
    throw new Error('injected final state write failure');
  };
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect(pc.core.delegation.remote.waiting(deskId).reports).toBe(1);

  await owner.call('delegation.stop', { threadId });
  expect(desk.core.delegation.config(threadId)).toMatchObject({ paused: true, pausedBy: 'stop' });
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
  pc.core.coordination.request = report;
  await pc.core.delegation.remote.flush(deskId);
  expect(desk.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turn.id}`)).toEqual({ status: 'received' });
  expect(wakes(threadId)).toBe(0);
});

test.each(['before delivery', 'after delivery', 'with a write retry', 'between two targeted Stops of a queued turn'] as const)('an owed remote result survives team Stop %s', async when => {
  const { held, wakes } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  const queued = when === 'between two targeted Stops of a queued turn';
  if (queued) {
    const updating = spyOn(pc.core.updates, 'holds').mockReturnValue(true);
    restores.push(() => updating.mockRestore());
  }
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  const current = () => pc.core.journal.listTurns(child.id).at(-1);
  await waitFor(() => queued ? current()?.status === 'queued' : held.has(child.id));
  const turn = current()!;
  const config = desk.core.delegation.config(threadId);
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  if (when === 'after delivery') await desk.core.delegation.remote.flush(pcId);
  await owner.call('delegation.stop', { threadId });
  expect(desk.core.delegation.config(threadId).paused).toBe(true);
  if (queued) await owner.call('delegation.stop', { threadId, agentId: child.id });
  if (when === 'with a write retry') {
    const record = pc.core.threads.handoff.recordUserStop.bind(pc.core.threads.handoff);
    pc.core.threads.handoff.recordUserStop = () => {
      pc.core.threads.handoff.recordUserStop = record;
      throw new Error('injected targeted Stop write failure');
    };
    await desk.core.delegation.remote.flush(pcId);
    expect(held.has(child.id)).toBe(true);
  }
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  await waitFor(() => pc.core.delegation.remote.waiting(deskId).reports > 0);
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  const letters = () => desk.core.journal.db.query('SELECT status FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .all(`${pcId}:${child.id}`, `result:${turn.id}`);
  expect(letters()).toEqual([{ status: 'received' }]);
  expect(wakes(threadId)).toBe(0);
  await owner.call('delegation.configure', { threadId, config });
  await waitFor(() => wakes(threadId) === 1);
  expect(letters()).toHaveLength(1);
});

test('a remote instruction applies pending Stops in order before opening its own turn', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const first = pc.core.journal.runningTurn(child.id)!;
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let away = true;
  desk.core.coordination.request = (peer, operation, payload) => operation === 'delegation.stop' && away
    ? Promise.reject(new Error('Stop batch delayed')) : request(peer, operation, payload);
  const config = desk.core.delegation.config(threadId);
  await owner.call('delegation.stop', { threadId, agentId: child.id });
  await owner.call('delegation.stop', { threadId });
  await owner.call('delegation.configure', { threadId, config });
  await owner.call('delegation.send', { threadId, toThreadId: child.id, requestId: 'new-page', text: 'Read another page HOLD-ON' });
  await waitFor(() => held.has(child.id) && pc.core.journal.runningTurn(child.id)?.id !== first.id);
  const second = pc.core.journal.runningTurn(child.id)!;
  await pc.core.delegation.remote.flush(deskId);
  const result = (turnId: string) => desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turnId}`);
  expect(result(first.id)).not.toBeNull();
  await owner.call('delegation.stop', { threadId });
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBeGreaterThan(0);
  away = false;
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => pc.core.journal.getTurn(second.id)?.status === 'stopped');
  await owner.call('delegation.configure', { threadId, config });
  await pc.core.delegation.remote.flush(deskId);
  expect(result(second.id)).toBeNull();
});

test('a team Stop waits for an unnamed remote child to report', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, pcId, deskId, machine, cli, childrenOnPc } = await setup();
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.start') throw new Error('lost start reply');
    return answer;
  };
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);
  expect((await cli(['delegate', 'spawn', 'Read HOLD-ON', '--machine', machine, '--project', 'notes', '--request-id', 'stop-lost'])).err).toContain('lost start reply');
  const child = childrenOnPc()[0]!;
  await waitFor(() => held.has(child.id));
  expect(desk.core.delegation.remote.record(threadId, 'stop-lost')?.childId).toBeNull();
  expect(await owner.call('delegation.stop', { threadId })).toEqual({ stopped: 1 });
  expect(desk.core.delegation.config(threadId).paused).toBe(true);
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  await desk.core.delegation.remote.flush(pcId);
  expect(held.has(child.id)).toBe(false);
});

test('a null remote letter does not block the report batch', async () => {
  const { held } = answering();
  const { desk, pc, threadId, deskId, pcId, spawn } = await setup();
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  await waitFor(() => held.has(child.id));
  const peer = pc.core.group.peers().find(member => member.coreId === deskId)!;
  const link = pc.core.delegation.remote.parentOf(child.id)!;
  const base = { parentId: threadId, childId: child.id, requestId: link.requestId, at: Date.now() };
  const result = await pc.core.coordination.request(peer, 'delegation.report', { reports: [
    { ...base, letter: null }, { ...base, letter: { origin: 'agent', requestId: 'valid-letter', text: 'A valid letter' } },
  ] });
  expect(result).toEqual({ ok: true });
  expect(desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, 'valid-letter')).not.toBeNull();
});

test.each(['running', 'queued'] as const)('a remote team Stop of a %s turn sends no result when the parent resumes before reports arrive', async status => {
  const { held } = answering();
  const { desk, pc, owner, threadId, deskId, pcId, spawn } = await setup();
  if (status === 'queued') {
    const updating = spyOn(pc.core.updates, 'holds').mockReturnValue(true);
    restores.push(() => updating.mockRestore());
  }
  const { thread: child } = await spawn('Read HOLD-ON', '--project', 'notes');
  const current = () => pc.core.journal.listTurns(child.id).at(-1);
  await waitFor(() => current()?.status === status && (status === 'queued' || held.has(child.id)));
  const turn = current()!;
  const config = desk.core.delegation.config(threadId);
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  let away = true;
  pc.core.coordination.request = (peer, operation, payload) => operation === 'delegation.report' && away
    ? Promise.reject(new Error('parent offline')) : report(peer, operation, payload);

  expect(await owner.call('delegation.stop', { threadId })).toEqual({ stopped: 1 });
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => pc.core.journal.getTurn(turn.id)?.status === 'stopped');
  await owner.call('delegation.configure', { threadId, config });
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.id)?.state?.lastTurn?.status === 'stopped');
  expect(desk.core.journal.db.query('SELECT 1 FROM delegation_messages WHERE sender_id = ? AND request_id = ?')
    .get(`${pcId}:${child.id}`, `result:${turn.id}`)).toBeNull();
});

test('a stop sent again because its answer was lost does not stop the instruction that follows it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'stop-child');
  await waitFor(() => held.has(child.thread.id));
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.report' ? Promise.reject(new Error('no reports')) : report(peer, operation, payload))) as typeof pc.core.coordination.request;
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let lost: unknown;
  let dropReply = true;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.stop' && dropReply) { lost ??= payload; throw new Error('lost stop reply'); }
    return answer;
  }) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  await waitFor(() => !held.has(child.thread.id) && pc.core.journal.listTurns(child.thread.id)[0]?.status === 'stopped');
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(1);
  expect((await cli(['delegate', 'send', child.thread.id, 'Read a new page HOLD-ON', '--request-id', 'later-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  expect(prompts.get(child.thread.id)).toHaveLength(2);
  // The same stop arrives again, from the outbox or the transport's own retry.
  dropReply = false;
  await request(desk.core.group.peers().find(peer => peer.coreId === pcId)!, 'delegation.stop', lost);
  await desk.core.delegation.remote.flush(pcId);
  // flush returns at once while the outbox's own send is on its way: on a slow runner the stop's first
  // timer fires inside this window and that send takes the stop again. Wait for it to land before checking.
  await waitFor(() => desk.core.delegation.remote.waiting(pcId).stops === 0);
  // Before, the same stop was applied again and cut the new instruction too.
  expect(held.has(child.thread.id)).toBe(true);
  expect(pc.core.journal.listTurns(child.thread.id)[1]?.status).toBe('running');

  // A stop that does not get through before the next instruction ends the turn it meant, never the one that instruction opens.
  let blocked = true;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.stop' && blocked) throw new Error('stop not delivered');
    return request(peer, operation, payload);
  }) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  expect(held.has(child.thread.id)).toBe(true);
  expect((await cli(['delegate', 'send', child.thread.id, 'Read the last page HOLD-ON', '--request-id', 'last-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id) && pc.core.journal.listTurns(child.thread.id)[2]?.status === 'running');
  expect(pc.core.journal.listTurns(child.thread.id)[1]?.status).toBe('stopped');
  blocked = false;
  await desk.core.delegation.remote.flush(pcId);
  expect(desk.core.delegation.remote.waiting(pcId).stops).toBe(0);
  expect(held.has(child.thread.id)).toBe(true);
  expect(pc.core.journal.listTurns(child.thread.id)[2]?.status).toBe('running');
});

test('a stop asked after an instruction cancels it, whether it lands while that instruction waits or before it arrives', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'overtaken-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  let stops = false, transit: Promise<void> | null = null;
  desk.core.coordination.request = (async (peer, operation, payload) => {
    if (operation === 'delegation.stop' && !stops) throw new Error('stop not delivered');
    if (operation === 'delegation.letter' && transit) await transit;
    return request(peer, operation, payload);
  }) as typeof desk.core.coordination.request;
  const send = (text: string, requestId: string) => thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId, text }, 'agent'));

  // The instruction carries the stop that did not get through and waits for the turn it ends; a later stop lands meanwhile.
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = send('Read the next page HOLD-ON', 'overtaken-waiting');
  await asked.promise;
  stops = true;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  slow.resolve();
  expect(await waiting).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(pc.core.journal.listTurns(child.thread.id).map(turn => turn.status)).toEqual(['stopped']);

  // A stop asked while the instruction is on its way, and taken first, cancels it too.
  expect((await cli(['delegate', 'send', child.thread.id, 'Read again HOLD-ON', '--request-id', 'overtaken-resume'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  const gate = Promise.withResolvers<void>();
  transit = gate.promise;
  const late = send('Read the last page HOLD-ON', 'overtaken-late');
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  gate.resolve();
  expect(await late).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(2);
});

test('an instruction waiting for a stopped turn starts nothing once the owner turns groupThreads off', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, threadId, pcId, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'revoked-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.stop' ? Promise.reject(new Error('stop not delivered')) : request(peer, operation, payload))) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId: 'revoked-letter', text: 'Read more HOLD-ON' }, 'agent'));
  await asked.promise;
  await pc.core.settings.set({ groupThreads: false });
  slow.resolve();
  expect(await waiting).toThrow('does not let the other machines of its group start threads there');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(1);
});

test('the child owner stopping it cancels an earlier waiting instruction, while a new explicit instruction can resume it', async () => {
  const slow = Promise.withResolvers<void>(), asked = Promise.withResolvers<void>();
  const { held, prompts } = answering(() => { asked.resolve(); return slow.promise; });
  const { desk, pc, pcOwner, threadId, pcId, cli, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'owner-stop-child');
  await waitFor(() => held.has(child.thread.id));
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.stop' ? Promise.reject(new Error('stop not delivered')) : request(peer, operation, payload))) as typeof desk.core.coordination.request;
  desk.core.delegation.remote.stop(threadId, child.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  const waiting = thrown(desk.core.delegation.remote.send({ threadId, toThreadId: child.thread.id, requestId: 'before-owner-stop', text: 'Earlier instruction HOLD-ON' }, 'agent'));
  await asked.promise;
  expect(await pcOwner.call('turns.stop', { threadId: child.thread.id })).toEqual({ stopped: true });
  slow.resolve();
  expect(await waiting).toThrow('a stop asked after this instruction');
  expect(held.has(child.thread.id)).toBe(false);
  expect(prompts.get(child.thread.id)).toHaveLength(1);
  expect(pc.core.journal.listTurns(child.thread.id).map(turn => turn.status)).toEqual(['stopped']);

  expect((await cli(['delegate', 'send', child.thread.id, 'Resume HOLD-ON', '--request-id', 'after-owner-stop'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  expect(prompts.get(child.thread.id)).toHaveLength(2);
});

test('a turn the parent there started with delegate send is cut by a restart handoff and continued after it', async () => {
  const { held, prompts } = answering();
  const { desk, pc, threadId, cli, spawn } = await setup();
  const child = await spawn('Read the first page', '--project', 'notes', '--request-id', 'restart-child');
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.result === 'Done in notes');
  expect((await cli(['delegate', 'send', child.thread.id, 'Read the next page HOLD-ON', '--request-id', 'restart-instruction'])).err).toBe('');
  await waitFor(() => held.has(child.thread.id));
  const cut = pc.core.journal.listTurns(child.thread.id)[1]!;
  expect(cut.execution?.operation).toBe('delegation');
  await pc.core.threads.handoff.begin(0);
  // Before, nothing kept it: the handoff skips sub-work, and delegation only kept local children.
  expect(pc.core.journal.getSetting('delegation-restart-cut')).toEqual([{ childId: child.thread.id, turnId: cut.id }]);
  await pc.core.delegation.remote.flush(desk.core.coordination.card().coreId);
  // flush is best effort while an earlier report is in flight, the new turn's on its timer on a slow
  // runner: wait for the report of the cut to arrive before checking the receiving machine.
  const state = () => desk.core.delegation.remote.child(threadId, child.thread.id)?.state;
  await waitFor(() => state()?.lastTurn?.id === cut.id && state()?.restarting === true);
  expect(state()).toMatchObject({ lastTurn: { id: cut.id, status: 'stopped' }, restarting: true });
  expect(pc.core.delegation.resumeAfterRestart()).toBe(1);
  await waitFor(() => pc.core.journal.listTurns(child.thread.id)[2]?.status === 'done');
  const resumed = pc.core.journal.listTurns(child.thread.id)[2]!;
  expect(resumed.execution?.operation).toBe('resume');
  expect(prompts.get(child.thread.id)!.at(-1)).toStartWith('Boite restarted');
  // Its parent hears of the turn that went on.
  await waitFor(() => desk.core.delegation.remote.child(threadId, child.thread.id)?.state?.lastTurn?.id === resumed.id);
});

test('a member that turns groupThreads off while a start is on its way creates no child', async () => {
  answering();
  const { desk, pc, threadId, deskId, childrenOnPc } = await setup();
  const parent = desk.core.threads.require(threadId);
  const caller = pc.core.group.peers().find(peer => peer.coreId === deskId)!;
  const starting = pc.core.delegation.remote.peer(caller, 'delegation.start', {
    parent: { threadId, title: parent.title, projectId: parent.projectId, project: 'test' }, requestId: 'revoke-1', fingerprint: 'revoke-1', task: 'Read the notes', title: 'Read the notes', worktree: false, project: 'notes',
    route: { providerId: parent.providerId, model: parent.model, effort: parent.effort, speed: null }, permissionMode: parent.permissionMode,
  });
  await pc.core.settings.set({ groupThreads: false });
  // Before, the setting was read once on arrival and a child started anyway.
  expect(await thrown(starting)).toThrow('groupThreads is off on this machine');
  expect(childrenOnPc()).toHaveLength(0);
});

test('a stop asked by request id before that machine named the child stops it once a report names it', async () => {
  const { held } = answering();
  const { desk, pc, threadId, pcId, deskId, machine, cli, childrenOnPc } = await setup();
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await request(peer, operation, payload);
    if (operation === 'delegation.start') throw new Error('lost start reply');
    return answer;
  }) as typeof desk.core.coordination.request;
  let away = true;
  const report = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => (operation === 'delegation.report' && away
    ? Promise.reject(new Error('offline')) : report(peer, operation, payload))) as typeof pc.core.coordination.request;
  expect((await cli(['delegate', 'spawn', 'Read HOLD-ON', '--machine', machine, '--project', 'notes', '--request-id', 'stop-unnamed'])).err).toContain('lost start reply');
  const child = childrenOnPc()[0]!;
  await waitFor(() => held.has(child.id));
  expect(desk.core.delegation.remote.stopRequest(threadId, 'stop-unnamed')).toBe(true);
  expect(desk.core.delegation.remote.stopRequest(threadId, 'never-asked')).toBe(false);
  away = false;
  await pc.core.delegation.remote.flush(deskId);
  await desk.core.delegation.remote.flush(pcId);
  expect(held.has(child.id)).toBe(false);
  expect(pc.core.threads.require(child.id).archived).toBe(false);
  expect(desk.core.delegation.remote.child(threadId, child.id)?.stopping).toBeUndefined();
});

test('a parent idle here whose child works on another machine is not put away by Mark done or a plugin', async () => {
  const { held } = answering();
  const { desk, pc, owner, threadId, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--title', 'Read', '--request-id', 'idle-parent');
  await waitFor(() => held.has(child.thread.id) && desk.core.delegation.remote.busy(threadId));
  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');
  const plugin = await connect(desk.url, desk.core.plugins.tokens.tokenFor('archiver', ['threads.write']), { client: { name: 'plugin', version: '0' } });
  // Before, the family check looked only at this machine's threads: the plugin archived the parent and, with it, the running child there.
  expect(await thrown(plugin.call('threads.archive', { threadId })))
    .toThrow('threadId: a subagent on another machine is still running; expected an idle conversation family');
  expect(await thrown(owner.call('threads.archive', { threadId, onlyIfIdle: true }))).toThrow('a subagent on another machine is still running');
  expect(desk.core.threads.require(threadId).archived).toBe(false);
  expect(pc.core.threads.require(child.thread.id).archived).toBe(false);
  held.get(child.thread.id)!();
  await waitFor(() => !desk.core.delegation.remote.busy(threadId) && desk.core.threads.require(threadId).status === 'idle');
  expect((await plugin.call('threads.archive', { threadId })).archiveReason).toMatchObject({ type: 'plugin', pluginId: 'archiver' });
  plugin.close();
});

test('a restart of the child\'s machine keeps the child at work for its parent until that stop is final', async () => {
  const { held } = answering();
  const { desk, pc, owner, pcOwner, threadId, pcId, deskId, spawn } = await setup();
  const child = await spawn('Read HOLD-ON', '--project', 'notes', '--request-id', 'restart-first');
  const other = await spawn('Read more HOLD-ON', '--project', 'notes', '--request-id', 'restart-second');
  await waitFor(() => held.has(child.thread.id) && held.has(other.thread.id));
  await pc.core.threads.handoff.begin(0);
  await pc.core.delegation.remote.flush(deskId);
  const seen = (id: string) => desk.core.delegation.remote.child(threadId, id)!;
  const agent = async (id: string) => (await owner.call('delegation.get', { threadId })).agents.find(entry => entry.thread.id === id)!;
  expect(seen(child.thread.id).state?.lastTurn?.status).toBe('stopped');
  // Before, the parent read that cut as the child's final stop, with a result to collect.
  expect(seen(child.thread.id).state?.restarting).toBe(true);
  expect(desk.core.delegation.remote.busy(threadId)).toBe(true);
  expect((await owner.call('delegation.get', { threadId })).settlement).toBe('waiting_for_children');
  expect((await agent(child.thread.id)).resultRef).toBeUndefined();
  expect(await owner.call('delegation.wait', { threadId, agentId: child.thread.id, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  expect(await owner.call('delegation.wait', { threadId, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  // That machine's owner stops one and the parent the other: no next core continues them, and the parent hears it at once.
  await pcOwner.call('turns.stop', { threadId: child.thread.id });
  await pc.core.delegation.remote.flush(deskId);
  await waitFor(() => seen(child.thread.id).state?.restarting === undefined);
  expect(await owner.call('delegation.wait', { threadId, agentId: child.thread.id, timeoutMs: 0 })).toMatchObject({ state: 'result_available', timedOut: false });
  expect(await owner.call('delegation.wait', { threadId, timeoutMs: 0 })).toMatchObject({ state: 'waiting_for_children', timedOut: true });
  desk.core.delegation.remote.stop(threadId, other.thread.id);
  await desk.core.delegation.remote.flush(pcId);
  await pc.core.delegation.remote.flush(deskId);
  // An automatic report may already be in flight; the newer stop state goes in the next batch.
  await waitFor(() => [child.thread.id, other.thread.id].every(id => seen(id).state?.restarting === undefined));
  for (const id of [child.thread.id, other.thread.id]) {
    const cut = seen(id).state!.lastTurn!.id;
    expect(pc.core.threads.handoff.carries(cut)).toBe(false);
    expect(seen(id).state?.restarting).toBeUndefined();
    expect((await agent(id)).resultRef?.turnId).toBe(cut);
  }
  expect(desk.core.delegation.remote.busy(threadId)).toBe(false);
  expect((await owner.call('delegation.get', { threadId })).settlement).toBe('settled');
});


// Before, a parent away left the planner's check standing on an unchanged selection: after the seat reconnected as the same login with no room, it asked again and resumed.
test.each(['planner', 'handoff'] as const)('a remote child\'s quota resume reads its room again after its parent was away, even on the same selection (%s)', async mode => {
  const { held, prompts } = answering();
  const s = await setup();
  const { desk, pc, spawn } = s;
  const { marginMs, maxStepMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  LIMIT_RESUME.maxStepMs = 500;
  const firstAsk = Promise.withResolvers<void>();
  const order: string[] = [];
  let questions = 0;
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const accountId = pc.core.threads.require(id).accountId;
    const identity = { ...pc.core.accounts.require(accountId), identity: 'same@example.test' };
    pc.core.journal.putAccount(identity);
    pc.core.bus.emit('accounts.updated', identity);
    const first = pc.core.journal.lastTurn(id)!;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    let next = pc;
    let source = first;
    if (mode === 'handoff') {
      await waitFor(() => prompts.get(id)?.length === 2 && held.has(id), 5_000);
      source = pc.core.journal.lastTurn(id)!;
      await pc.core.threads.handoff.begin(0);
    }
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => { order.push('read'); return null; });
    const requester = mode === 'planner' ? pc.core.coordination : desk.core.coordination;
    const request = requester.request.bind(requester);
    const ask = () => {
      order.push('ask');
      if (++questions === 1) { firstAsk.resolve(); throw new Error('injected offline parent'); }
    };
    if (mode === 'planner') {
      requester.request = (async (peer, operation, payload) => {
        if (operation === 'delegation.resume') ask();
        return request(peer, operation, payload);
      }) as typeof requester.request;
    } else {
      // Make the first call fail in the child transport, where the normal startup creates the cut's check.
      const askParent = desk.core.delegation.remote.peer.bind(desk.core.delegation.remote);
      spyOn(desk.core.delegation.remote, 'peer').mockImplementation(async (member, operation, payload) => {
        if (operation === 'delegation.resume') ask();
        return askParent(member, operation, payload);
      });
      next = await restartCore(pc);
    }
    await firstAsk.promise;
    await Bun.sleep(100);
    expect(questions).toBe(1);
    const selection = next.core.threads.require(id);
    const before = next.core.threads.limitResumes.snapshot(selection);
    const afterLogin = next.core.accounts.require(accountId);
    next.core.journal.putAccount(afterLogin);
    next.core.bus.emit('accounts.updated', afterLogin);
    expect(next.core.threads.limitResumes.snapshot(selection)).not.toBe(before);
    const requestId = `${mode === 'planner' ? 'limit-resume_' : 'restart_'}${source.id}`;
    const receipt = () => next.core.journal.turnRequest(id, requestId) !== null;
    await waitFor(() => receipt() || order.includes('read') || (mode === 'handoff' && !next.core.threads.handoff.inheritedTurns().has(source.id)), 4_000);
    const observed = { order, receipt: receipt() };
    expect(observed).toEqual({ order: ['ask', 'read'], receipt: false });
  } finally { reads?.mockRestore(); Object.assign(LIMIT_RESUME, { marginMs, maxStepMs }); }
});


// Before, an admitted quota resume held in the queue ran on its seat's new reading without a check: here a same-login reconnect with no room.
test('an admitted quota resume held in the queue is checked again before it runs when its seat reconnected meanwhile', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  const id = child.thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const release = holdAccountTurns(pc, account.id);
  let exhausted = false;
  const observations: string[] = [];
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => {
    observations.push(exhausted ? 'exhausted' : 'room');
    return exhausted ? null : {};
  });
  try {
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    const request = () => pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`);
    await waitFor(() => request() !== null);
    const admitted = request()!.turn_id;
    expect(pc.core.journal.getTurn(admitted)?.status).toBe('queued');
    exhausted = true;
    const afterLogin = pc.core.accounts.require(account.id);
    pc.core.journal.putAccount(afterLogin);
    pc.core.bus.emit('accounts.updated', afterLogin);
    release();
    await waitFor(() => pc.core.journal.getTurn(admitted)?.status !== 'queued');
    await Bun.sleep(125);
    const outcome = { observations, dispatched: prompts.get(id)!.length - 1, turn: pc.core.journal.getTurn(admitted)?.status };
    expect(outcome).toMatchObject({ observations: ['room', 'exhausted'], dispatched: 0 });
  } finally { release(); reads.mockRestore(); }
});

// Before, the next core read the quota and asked the parent for a cut child this machine no longer lets the group run.
test('a remote child\'s cut quota resume ends when this machine stopped letting its group start work', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { pc, spawnResumingChild } = s;
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  try {
    const { agentId: id, cut } = await spawnResumingChild(held, prompts);
    await pc.core.threads.handoff.begin(0);
    await s.pcOwner.call('settings.set', { groupThreads: false });
    const next = await restartCore(pc);
    expect(next.core.settings.get().groupThreads).toBe(false);
    await waitFor(() => !next.core.threads.handoff.inheritedTurns().has(cut.id) || next.core.journal.turnRequest(id, `restart_${cut.id}`) !== null, 4_000);
    await Bun.sleep(125);
    const outcome = { receipt: next.core.journal.turnRequest(id, `restart_${cut.id}`) !== null, dispatched: prompts.get(id)!.length - 2 };
    expect(outcome).toEqual({ receipt: false, dispatched: 0 });
  } finally { LIMIT_RESUME.marginMs = marginMs; }
});

// Before, a seat signed out while the parent confirmed moved the resume to another account nobody read.
test('a remote child\'s quota resume never falls back to another account when its own signs out during the parent\'s confirmation', async () => {
  const { held, prompts } = answering();
  const { pc, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const ask = Promise.withResolvers<void>(), reply = Promise.withResolvers<void>();
  const fallback = pc.core.accounts.add({ providerId: 'echo', label: 'Fallback' });
  const reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async () => ({}));
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const failed = pc.core.journal.lastTurn(id)!;
    const selected = pc.core.threads.require(id).accountId;
    expect(selected).not.toBe(fallback.id);
    const request = pc.core.coordination.request.bind(pc.core.coordination);
    pc.core.coordination.request = (async (peer, operation, payload) => {
      if (operation === 'delegation.resume') { ask.resolve(); await reply.promise; }
      return request(peer, operation, payload);
    }) as typeof pc.core.coordination.request;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + REMOTE_QUOTA_RESET_MS } });
    await ask.promise;
    const invalid = { ...pc.core.accounts.require(selected), status: 'unauthenticated' as const };
    pc.core.journal.putAccount(invalid);
    pc.core.bus.emit('accounts.updated', invalid);
    reply.resolve();
    await waitFor(() => !pc.core.threads.resumes.planned(id), 4_000);
    await Bun.sleep(100);
    const admitted = pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`);
    const outcome = { checkedOriginal: reads.mock.calls.some(([t]) => t.accountId === selected), checkedFallback: reads.mock.calls.some(([t]) => t.accountId === fallback.id), receipt: admitted !== null, ranOnFallback: admitted === null ? false : pc.core.journal.getTurn(admitted.turn_id)?.execution?.accountId === fallback.id, dispatched: prompts.get(id)!.length - 1 };
    expect(outcome).toMatchObject({ receipt: false, dispatched: 0 });
  } finally { reply.resolve(); reads.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});


// Before, the result of a refused quota resume was sent outside the commit that removed its plan: a failed send lost it for good.
test('the result of a refused remote quota resume survives a failed send and goes once after a restart', async () => {
  const { held } = answering();
  const { desk, pc, pcOwner, threadId, spawn } = await setup();
  const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
  const id = child.thread.id;
  await waitFor(() => held.has(id));
  const failed = pc.core.journal.lastTurn(id)!;
  held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: Date.now() + 3_600_000 } });
  await waitFor(() => pc.core.threads.resumes.planned(id));
  const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
  const quota = spyOn(LimitResumes.prototype, 'roomOn').mockResolvedValue(null);
  const remote = pc.core.delegation.remote;
  const orig = remote.letter.bind(remote);
  let missed = false;
  const letter = spyOn(remote, 'letter').mockImplementation((thread, mail) => {
    if (!missed && thread === id && mail.requestId === `result:${failed.id}`) { missed = true; throw new Error('injected result enqueue failure'); }
    return orig(thread, mail);
  });
  try {
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    await waitFor(() => missed);
    expect(pc.core.threads.resumes.planned(id)).toBe(false);
    const next = await restartCore(pc);
    const received = () => desk.core.delegation.get(threadId).messages.filter(mail => mail.from.threadId === id && mail.origin === 'result').length;
    await waitFor(() => received() > 0, 900).catch(() => undefined);
    const outcome = { failedOnce: missed, planned: next.core.threads.resumes.planned(id), owed: next.core.journal.getSetting(`delegation-composer-result:${failed.id}`) === true, received: received() };
    expect(outcome).toMatchObject({ failedOnce: true, planned: false, received: 1 });
  } finally { letter.mockRestore(); quota.mockRestore(); }
});

// Before, a refused cut whose commit failed once waited for the next core.
test('a refused cut whose commit failed once is decided again by the same core', async () => {
  const { held, prompts } = answering();
  const s = await setup();
  const { marginMs, maxStepMs } = LIMIT_RESUME;
  Object.assign(LIMIT_RESUME, { marginMs: 0, maxStepMs: 100 });
  const read = Promise.withResolvers<{ model?: string } | null>();
  let reads: ReturnType<typeof spyOn> | undefined;
  try {
    const { agentId, cut, received } = await cutOnSwitchedSeat(s, held, prompts);
    reads = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(() => read.promise);
    const next = await restartCore(s.pc);
    await waitFor(() => reads!.mock.calls.length > 0, 5_000);
    const journal = next.core.journal;
    const clear = journal.deleteSetting.bind(journal);
    let failed = false;
    journal.deleteSetting = ((key: string) => {
      if (key === 'restart-handoff' && !failed) { failed = true; throw new Error('injected one-shot handoff write failure'); }
      return clear(key);
    }) as typeof journal.deleteSetting;
    read.resolve(null);
    await waitFor(() => failed);
    await waitFor(() => received() > 0, 1_000).catch(() => undefined);
    const outcome = { failed, pending: next.core.threads.handoff.inheritedTurns().has(cut.id), received: received(), dispatched: prompts.get(agentId)!.length - 2 };
    expect(outcome).toEqual({ failed: true, pending: false, received: 1, dispatched: 0 });
  } finally { read.resolve(null); reads?.mockRestore(); Object.assign(LIMIT_RESUME, { marginMs, maxStepMs }); }
});

// Before, a switch while the child's reset was read was dropped as a changed selection: nothing checked the new seat.
test('a remote child switched while its reset is read checks the new seat once its failure settled', async () => {
  const { held, prompts } = answering();
  const { pc, pcOwner, spawn } = await setup();
  const { marginMs } = LIMIT_RESUME;
  LIMIT_RESUME.marginMs = 0;
  const pending = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const checked: string[] = [];
  let switchedAccount = '';
  pc.core.quotas.readAccount = (async accountId => {
    pending.resolve(); await release.promise;
    return { accountId, providerId: 'echo', providerName: 'Echo', label: 'Original', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
      windows: [{ id: 'primary', label: '5 hours', usedPercent: 100, resetsAt: Date.now() + 550 }] };
  }) as typeof pc.core.quotas.readAccount;
  const quota = spyOn(LimitResumes.prototype, 'roomOn').mockImplementation(async thread => { checked.push(thread.accountId); return {}; });
  try {
    const child = await spawn('Review the index HOLD-ON', '--project', 'notes');
    const id = child.thread.id;
    await waitFor(() => held.has(id));
    const failed = pc.core.journal.lastTurn(id)!;
    held.get(id)!({ status: 'error', sessionId: null, usage: null, error: 'usage limit', refusal: { kind: 'usage-limit', resetsAt: null } });
    await pending.promise;
    const account = pc.core.accounts.add({ providerId: 'echo', label: 'Switched' });
    switchedAccount = account.id;
    await pcOwner.call('threads.update', { threadId: id, accountId: account.id });
    release.resolve();
    await waitFor(() => pc.core.journal.getTurn(failed.id)?.status === 'error');
    await waitFor(() => !pc.core.threads.resumes.planned(id), 2_000);
    const outcome = { checkedSwitch: checked.includes(switchedAccount), receipt: pc.core.journal.turnRequest(id, `limit-resume_${failed.id}`) !== null, dispatched: prompts.get(id)!.length - 1, detail: pc.core.threads.resumes.entry(id)?.recovery?.detail };
    expect(outcome).toMatchObject({ checkedSwitch: true, receipt: true });
  } finally { release.resolve(); quota.mockRestore(); LIMIT_RESUME.marginMs = marginMs; }
});
