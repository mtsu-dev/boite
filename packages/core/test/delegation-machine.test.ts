import { afterEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { mergeWorkingChildren, RpcErrorCode, threadState, workingChildren, type DelegatedAgent, type ModelInfo, type RpcParams, type ThreadSummary } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { invalidParams } from '../src/errors.ts';
import { delivered, startTestCore, waitFor, type TestCore } from './harness.ts';
import { scripted } from './agent-fixture.ts';
import { rejection, thrown } from './settle.ts';
import { answering, cores, restores, setup, stopMachines } from './delegation-machine-fixture.ts';

/* `boite delegate spawn --machine`: a parent here, its subagent on another machine of the group. */
// The Windows queue shard keeps the files that name Windows (scripts/ci/core-shards.ts), and this one stays in it.

afterEach(stopMachines);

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
  await delivered(pc.core, deskId);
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
  await delivered(pc.core, deskId);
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
  await delivered(pc.core, deskId);
  await delivered(desk.core, pcId);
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
  await delivered(pc.core, deskId);
  await delivered(desk.core, pcId);
  expect(pc.core.threads.require(orphan.id).archived).toBe(true);
  expect(held.has(orphan.id)).toBe(false);

  expect(await owner.call('projects.add', { path: project.path })).toMatchObject({ id: project.id });
  expect(await owner.call('threads.get', { threadId: other.id })).toMatchObject({ id: other.id, archived: false });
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
  await delivered(pc.core, deskId);
  await delivered(desk.core, pcId);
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
