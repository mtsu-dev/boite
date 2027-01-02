import { afterEach, expect, test } from 'vitest';
import { LIMIT_SWITCH_NO_QUOTA, RpcErrorCode, type RpcEventName } from '@boite/contracts';
import { FakeClient } from './fake-client';

/*
 * The core's rules the shared contract scenarios cannot reach from both
 * sides: a shell to close, a login to cancel, a second retitle racing the
 * first, a device that must not hear owner events. Each mirrors what the
 * core does, named beside the test.
 */

const clients: FakeClient[] = [];

afterEach(() => {
  for (const client of clients.splice(0)) client.close();
});

async function fake(options: ConstructorParameters<typeof FakeClient>[0] = {}): Promise<FakeClient> {
  const client = new FakeClient({ delayMs: 0, ...options });
  clients.push(client);
  await client.connect();
  return client;
}

function heard(client: FakeClient, names: RpcEventName[]): string[] {
  const lines: string[] = [];
  for (const name of names) client.on(name, (payload) => lines.push(`${name} ${JSON.stringify(payload)}`));
  return lines;
}

/** The quota check a switch starts runs after the update answers, as the core's planner fires after its commit. */
const checked = () => new Promise(resolve => setTimeout(resolve, 0));

test.each([false, true])('a later switch resumes only while automatic retry is not cancelled (%s)', async cancel => {
  const url = location.href;
  try {
    history.replaceState(null, '', '?retry=usage-limit');
    const client = await fake();
    const threadId = 't-trace';
    const original = await client.call('threads.get', { threadId });
    const accounts = await client.call('accounts.list', {});
    const unavailable = accounts.find(account => account.providerId === 'echo')!;
    // As `threads/limit-resume.ts`: the update answers the quota check, with the old reset forgotten.
    const changed = await client.call('threads.update', { threadId, accountId: unavailable.id });
    expect(changed.retry).toMatchObject({ kind: 'usage-limit', resetsAt: null });
    expect(changed.recovery).toEqual({ kind: 'usage-limit', turnId: original.recovery!.turnId, resetsAt: null });
    await checked();
    const refused = await client.call('threads.get', { threadId });
    expect(refused.retry).toBeNull();
    expect(refused.recovery).toMatchObject({ kind: 'usage-limit', resetsAt: null, detail: LIMIT_SWITCH_NO_QUOTA });
    if (cancel) expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    await client.call('threads.update', { threadId, accountId: original.accountId, model: original.model });
    await checked();
    await client.settled();
    const resumed = await client.call('threads.get', { threadId });
    expect(resumed.retry).toBeNull();
    expect(resumed.turns).toHaveLength(original.turns.length + (cancel ? 0 : 1));
    if (!cancel) expect(resumed.turns.at(-1)?.execution).toMatchObject({ operation: 'resume', accountId: original.accountId });
  } finally { history.replaceState(null, '', url); }
});

test.each(['resume', 'stop', 'off'] as const)('a limit with no reset time resumes on a switch with quota unless Stop or turning automatic resume off ends it (%s)', async ending => {
  const url = location.href;
  try {
    history.replaceState(null, '', '?retry=usage-unknown');
    const client = await fake();
    const threadId = 't-trace';
    const read = () => client.call('threads.get', { threadId });
    const original = await read();
    expect(original.retry).toBeNull();
    expect(original.recovery).toMatchObject({ kind: 'usage-limit', resetsAt: null });
    // As `LimitResumes`: turning the setting off cancels what a switch could still resume.
    if (ending === 'off') {
      await client.call('settings.set', { autoResumeLimitedThreads: false });
      expect((await read()).recovery?.detail).toBe('automatic resume was turned off');
      await client.call('settings.set', { autoResumeLimitedThreads: true });
    }
    const switched = await client.call('threads.update', { threadId, model: 'claude-opus-5-5' });
    if (ending === 'off') expect(switched.retry).toBeNull();
    else expect(switched.retry).toMatchObject({ kind: 'usage-limit', resetsAt: null });
    if (ending === 'stop') expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    await checked();
    await client.settled();
    const after = await read();
    expect(after.retry).toBeNull();
    expect(after.turns).toHaveLength(original.turns.length + (ending === 'resume' ? 1 : 0));
    if (ending === 'resume') expect(after.turns.at(-1)?.execution).toMatchObject({ operation: 'resume', model: 'claude-opus-5-5' });
    else expect(after.recovery?.detail).toBe(ending === 'stop' ? 'the user stopped the thread' : 'automatic resume was turned off');
  } finally { history.replaceState(null, '', url); }
});

test.each(['stop', 'cancel'] as const)('a limit no resume is planned for ends its eligibility, and only Cancel reports it (%s)', async ending => {
  const url = location.href;
  try {
    history.replaceState(null, '', '?retry=usage-unknown');
    const client = await fake();
    const threadId = 't-trace';
    const read = () => client.call('threads.get', { threadId });
    const original = await read();
    expect([original.retry, original.recovery?.kind]).toEqual([null, 'usage-limit']);
    // As `ThreadStore.stopThreadWork`: no turn ran and no resume was planned, so nothing stopped.
    if (ending === 'stop') expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: false });
    else expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    expect((await read()).recovery?.detail).toBe(ending === 'stop' ? 'the user stopped the thread' : 'the user cancelled automatic resume');
    const switched = await client.call('threads.update', { threadId, model: 'claude-opus-5-5' });
    expect(switched.retry).toBeNull();
    await client.settled();
    expect((await read()).turns).toHaveLength(original.turns.length);
  } finally { history.replaceState(null, '', url); }
});

async function code(call: Promise<unknown>): Promise<number | 'answered'> {
  try {
    await call;
    return 'answered';
  } catch (error) {
    return (error as { code: number }).code;
  }
}

test('a second retitle while the first is writing is refused, as threads/retitle.ts', async () => {
  const client = await fake();
  const [first, second] = await Promise.allSettled([
    client.call('threads.retitle', { threadId: 't-trace' }),
    client.call('threads.retitle', { threadId: 't-trace' }),
  ]);
  expect(first.status).toBe('fulfilled');
  expect(second.status === 'rejected' && (second.reason as { code: number }).code).toBe(RpcErrorCode.Refused);
  // Once it is written, the next ask goes through.
  expect(await code(client.call('threads.retitle', { threadId: 't-trace' }))).toBe('answered');
});

test('adding a task at the core limit refuses it without changing the list', async () => {
  const client = await fake();
  const threadId = 't-trace';
  const tasks = Array.from({ length: 200 }, (_, i) => ({ id: `t${i + 1}`, text: `Task ${i + 1}`, status: 'pending' as const }));
  await client.call('threads.tasks.set', { threadId, tasks });
  expect(await code(client.call('threads.tasks.change', { threadId, action: 'add', text: 'Too many tasks' }))).toBe(RpcErrorCode.Refused);
  expect(await client.call('threads.tasks.get', { threadId })).toEqual(tasks);
});

test('a task longer than the core takes is refused without changing the list', async () => {
  const client = await fake();
  const threadId = 't-trace';
  const before = await client.call('threads.tasks.get', { threadId });
  const text = 'é'.repeat(2001);
  expect(await code(client.call('threads.tasks.change', { threadId, action: 'add', text }))).toBe(RpcErrorCode.Refused);
  expect(await code(client.call('threads.tasks.set', { threadId, tasks: [{ id: 'a', text, status: 'pending' }] }))).toBe(RpcErrorCode.Refused);
  expect(await client.call('threads.tasks.get', { threadId })).toEqual(before);
  expect(await code(client.call('threads.tasks.change', { threadId, action: 'add', text: `${'é'.repeat(2000)}\n` }))).toBe('answered');
});

test('conversation search returns the best message and follows archive visibility like the core', async () => {
  const client = await fake();
  const query = '"TRACE tab"';
  const search = () => client.call('threads.search', { query, replacePending: true });
  expect(await search()).toEqual({ query, matches: [{
    threadId: 't-trace', messageId: 'm-1', role: 'user', score: 3,
    messageCreatedAt: expect.any(Number), snippet: 'What does the trace tab need from the core?',
  }] });
  await client.call('threads.archive', { threadId: 't-trace', archived: true });
  expect((await search()).matches).toHaveLength(1);
  expect((await client.call('threads.search', { query, includeArchived: false })).matches).toEqual([]);
  expect(await code(client.call('threads.search', { query, limit: 51 }))).toBe(RpcErrorCode.InvalidParams);
});

test('a first-turn title reaches the client while the answer is still running', async () => {
  const client = await fake({ delayMs: 100, chunkSize: 16 });
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  const titled = new Promise<void>(resolve => client.on('thread.updated', summary => {
    if (summary.id === thread.id && summary.titleSource === 'agent') resolve();
  }));
  await client.call('turns.start', { threadId: thread.id, prompt: 'fix the scheduler in the core' });
  await titled;
  expect(await client.call('threads.get', { threadId: thread.id })).toMatchObject({
    title: 'Echo: fix the scheduler in the', status: 'running', titleState: { needsRefinement: false },
  });
  await client.call('turns.stop', { threadId: thread.id });
});

test('a same-text rename during regeneration is protected in the fake client too', async () => {
  const client = await fake();
  const before = await client.call('threads.get', { threadId: 't-trace' });
  const writing = client.call('threads.retitle', { threadId: before.id });
  await client.call('threads.update', { threadId: before.id, title: before.title });
  expect(await writing).toMatchObject({ title: before.title, titleSource: 'user', titleState: { needsRefinement: false } });
});

test('archiving a thread closes its shell, as threads.ts archive', async () => {
  const client = await fake();
  const shell = await client.call('terminals.open', { threadId: 't-trace', cols: 80, rows: 24 });
  const events = heard(client, ['terminal.exited']);
  await client.call('threads.archive', { threadId: 't-trace', archived: true });
  expect(events).toEqual([`terminal.exited ${JSON.stringify({ id: shell.id, exitCode: 0 })}`]);
  expect(await code(client.call('terminals.write', { id: shell.id, data: 'dir\r' }))).toBe(RpcErrorCode.NotFound);
});

test('removing a project closes the shells of its threads, as projects.ts remove', async () => {
  const client = await fake();
  const project = await client.call('projects.add', { path: 'C:\\Users\\you\\shells' });
  const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: 'a-echo' });
  const shell = await client.call('terminals.open', { threadId: thread.id, cols: 80, rows: 24 });
  const events = heard(client, ['terminal.exited']);
  await client.call('projects.remove', { projectId: project.id });
  expect(events).toEqual([`terminal.exited ${JSON.stringify({ id: shell.id, exitCode: 0 })}`]);
  expect(await code(client.call('terminals.write', { id: shell.id, data: 'dir\r' }))).toBe(RpcErrorCode.NotFound);
  const restored = await client.call('projects.add', { path: project.path });
  expect(restored.id).toBe(project.id);
  expect(restored).not.toHaveProperty('archived');
});

test('removing a project drains questions left on archived threads, as projects.ts remove', async () => {
  const { FakeContext } = await import('./fake-client/context');
  const { seed } = await import('./fake-client/seed');
  const { projectMethods } = await import('./fake-client/projects');
  const { requestMethods } = await import('./fake-client/requests');
  const { checkSurface } = await import('./fake-client/workdir');
  const ctx = new FakeContext({});
  seed(ctx);
  const thread = ctx.thread('t-trace');
  const requests = requestMethods(ctx, checkSurface);
  const result = await requests['questions.ask']({ threadId: thread.id, text: 'Keep working?', options: ['Yes', 'No'] });
  thread.archived = true;
  await projectMethods(ctx)['projects.remove']({ projectId: thread.projectId! });
  expect((await requests['questions.list']({})).map(question => question.id)).not.toContain(result.questionId);
});

test.each(['C:/Users/you/AppData/Local/boite2', 'C:/Users/you/AppData/Local/./boite2'])('a paired device cannot read credential paths or the data folder (%s), as workdir.ts', async dataPath => {
  const client = await fake();
  const project = await client.call('projects.add', { path: 'D:/workspace/safe' });
  const data = await client.call('projects.add', { path: dataPath });
  const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: 'a-echo' });
  const dataThread = await client.call('threads.create', { projectId: data.id, providerId: 'echo', accountId: 'a-echo' });
  await client.call('settings.set', { worktreeStorage: { mode: 'shared', directory: `${data.path}/worktrees` } });
  const worktree = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo', worktree: {} });
  await client.call('files.write', { threadId: thread.id, path: '.env', text: 'fixture' });
  await client.call('files.write', { threadId: thread.id, path: '.env.example', text: 'template' });
  await client.call('files.write', { threadId: dataThread.id, path: 'internal.txt', text: 'internal' });
  client.becomes('session');
  expect(await client.call('files.read', { threadId: thread.id, path: '.env.example' })).toMatchObject({ text: 'template' });
  expect(await client.call('files.list', { threadId: worktree.id })).toEqual(expect.any(Array));
  for (const path of ['.env', '.ssh/config']) {
    await expect(client.call('files.read', { threadId: thread.id, path })).rejects.toThrow('does not read credential files');
  }
  await expect(client.call('files.read', { threadId: dataThread.id, path: 'internal.txt' })).rejects.toThrow('does not read boite\'s data folder');
});

test('a paired device knows no incognito conversation but its own, as incognito.rs', async () => {
  const client = await fake();
  const drafts = await client.call('projects.drafts', {});
  const start = { projectId: drafts.id, providerId: 'echo', accountId: 'a-echo', incognito: true };
  const hidden = (await client.call('threads.create', start)).id;
  const lines = heard(client, ['thread.created', 'thread.updated', 'thread.removed']);
  client.becomes('session');
  const own = (await client.call('threads.create', start)).id;
  const listed = (await client.call('threads.list', { includeArchived: true })).map(row => row.id);
  const changes = await client.call('threads.listChanges', {});
  expect([listed.includes(hidden), changes.threads.some(row => row.id === hidden)]).toEqual([false, false]);
  expect([listed.includes(own), changes.threads.some(row => row.id === own)]).toEqual([true, true]);
  for (const call of [
    () => client.call('threads.get', { threadId: hidden }),
    () => client.call('threads.update', { threadId: hidden, title: 'Mine' }),
    () => client.call('threads.archive', { threadId: hidden }),
  ]) expect(await code(call())).toBe(RpcErrorCode.NotFound);
  expect((await client.call('threads.get', { threadId: own })).incognito).toBe(true);
  await client.elsewhere('threads.update', { threadId: hidden, title: 'A surprise' });
  await client.elsewhere('threads.remove', { threadId: hidden });
  expect(lines.filter(line => line.includes(hidden))).toEqual([]);
  expect(lines.some(line => line.includes(own))).toBe(true);
  client.becomes('owner');
  expect((await client.call('threads.list', {})).map(row => row.id)).toContain(own);
});

test('the name of a project or a category takes no control characters, as projects.rs', async () => {
  const client = await fake();
  for (const name of ['Two\nlines', 'A\u0007bell', '\u001b[31mRed']) {
    for (const call of [
      () => client.call('projects.rename', { projectId: 'p-boite', name }),
      () => client.call('projects.add', { path: 'D:/workspace/named', name }),
      () => client.call('projects.addCategory', { name }),
    ]) await expect(call()).rejects.toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'name', expected: expect.stringContaining('without control characters') } });
  }
});

test('a refusal names the field it is about, as todos.rs, limits/mod.rs and telemetry/sent.rs', async () => {
  const client = await fake();
  await expect(client.call('todos.add', { threadId: 't-trace', text: ' ' })).rejects.toMatchObject({ data: { field: 'text' } });
  await expect(client.call('quotas.list', { requestId: '' })).rejects.toMatchObject({ data: { field: 'requestId' } });
  await expect(client.call('telemetry.export', {})).rejects.toMatchObject({ data: { field: 'mode' } });
});

test('a cancelled login fails, closes its terminal without signing in, and is read again, as accounts.ts loginCancel', async () => {
  const client = await fake();
  const account = await client.call('accounts.add', { providerId: 'opencode', label: 'Work', useDefaultLocation: false });
  // OpenCode runs its free models with no login, so an account with none reads unknown, not signed out.
  expect(account.status).toBe('unknown');
  const terminal = await client.call('accounts.loginTerminal', { accountId: account.id, cols: 80, rows: 24 });
  // The core refuses a second sign-in while the terminal one is open.
  expect(await code(client.call('accounts.login', { accountId: account.id }))).toBe(RpcErrorCode.Refused);
  const events = heard(client, ['terminal.exited', 'accounts.updated']);
  await client.call('accounts.loginCancel', { accountId: account.id });
  expect(events).toEqual([`terminal.exited ${JSON.stringify({ id: terminal.id, exitCode: 1 })}`]);
  expect((await client.call('accounts.list', {})).find((entry) => entry.id === account.id)?.status).toBe('unknown');

  // A login run by Boite ends as failed with its exit code, then the account is read again.
  const logins = heard(client, ['account.login']);
  await client.call('accounts.login', { accountId: account.id });
  await client.call('accounts.loginCancel', { accountId: account.id });
  const states = logins.map((line) => JSON.parse(line.slice('account.login '.length)) as { state: string; exitCode: number | null });
  expect(states.every((event, index) => (index === states.length - 1 ? event.state === 'failed' && event.exitCode === 1 : event.state === 'running'))).toBe(true);
  expect(events.at(-1)).toContain('"status":"unknown"');
  expect(await client.call('accounts.logins', {})).toEqual([]);
});

test('a paired device hears only the device events, as access.ts mayReceiveEvent', async () => {
  const owner = await fake();
  const phone = await fake({ principal: 'session' });
  const ownerLog = heard(owner, ['core.log']);
  const phoneLog = heard(phone, ['core.log', 'thread.load']);
  owner.emitCoreLog('error', 'scheduler failed');
  phone.emitCoreLog('error', 'scheduler failed');
  phone.sampleLoad('t-trace');
  expect(ownerLog).toHaveLength(1);
  expect(phoneLog.map((line) => line.split(' ')[0])).toEqual(['thread.load']);
});

test('an agent reaches only its own methods on its own thread and hears only its events, as access.ts assertAllowed', async () => {
  const client = await fake();
  const before = await client.call('settings.get', {});
  client.becomes('agent', 't-trace');
  const log = heard(client, ['thread.load']);
  // The owner's methods, which the fake once let an agent call.
  await expect(client.call('settings.set', { muteAgents: !before.muteAgents })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: "settings.set is not one of the agent's methods: it is for the owner only" });
  await expect(client.call('projects.list', {})).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  // An agent method on another thread, or with no thread at all.
  await expect(client.call('todos.list', { threadId: 't-other' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: 'todos.list is for thread t-trace, not thread t-other' });
  await expect(client.call('git.status', {} as never)).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await expect(client.call('todos.list', { threadId: 't-trace' })).resolves.toBeDefined();
  client.sampleLoad('t-trace');
  expect(log).toEqual([]);
  client.becomes('owner');
  expect((await client.call('settings.get', {})).muteAgents).toBe(before.muteAgents);
});

test('an agent hears its own thread and its project\'s todos only, as server.ts broadcast', async () => {
  const { FakeContext } = await import('./fake-client/context');
  const { seed } = await import('./fake-client/seed');
  const ctx = new FakeContext({ delayMs: 0, principal: 'agent', agentThreadId: 't-trace' });
  seed(ctx);
  ctx.bus.setState('ready');
  const own = ctx.thread('t-trace');
  const foreign = [...ctx.threads.values()].find(thread => thread.projectId !== own.projectId)!;
  const lines: string[] = [];
  ctx.bus.on('thread.activity', payload => lines.push(`activity ${payload.threadId}`));
  ctx.bus.on('todos.updated', payload => lines.push(`todos ${payload.projectId}`));
  for (const thread of [own, foreign]) {
    ctx.bus.deliver('thread.activity', { threadId: thread.id } as never);
    ctx.bus.deliver('todos.updated', { projectId: thread.projectId!, todos: [] });
  }
  expect(lines).toEqual([`activity ${own.id}`, `todos ${own.projectId}`]);
});

test('team and subagent changes reach a socket only while it is subscribed to their thread, as server.ts broadcast', async () => {
  const { FakeContext } = await import('./fake-client/context');
  const { seed } = await import('./fake-client/seed');
  const ctx = new FakeContext({ delayMs: 0, principal: 'agent', agentThreadId: 't-trace' });
  seed(ctx);
  ctx.bus.setState('ready');
  const lines: string[] = [];
  for (const name of ['collaboration.changed', 'delegation.changed', 'workflows.changed', 'thread.activity'] as const) ctx.bus.on(name, () => lines.push(name));
  // Core-side listeners, such as `delegation.wait`, still hear every change.
  let observed = 0;
  ctx.bus.observe('delegation.changed', () => { observed += 1; });
  const round = () => {
    ctx.bus.deliver('collaboration.changed', { threadId: 't-trace' } as never);
    ctx.bus.deliver('delegation.changed', { threadId: 't-trace' });
    ctx.bus.deliver('workflows.changed', { threadId: 't-trace', runId: 'run' } as never);
    ctx.bus.deliver('thread.activity', { threadId: 't-trace' } as never);
    return lines.splice(0);
  };
  // An agent socket still gets its own thread's activity without a subscription.
  expect(round()).toEqual(['thread.activity']);
  ctx.bus.subscribed.add('t-trace');
  // Workflow changes are the owner's alone.
  expect(round()).toEqual(['collaboration.changed', 'delegation.changed', 'thread.activity']);
  ctx.bus.subscribed.delete('t-trace');
  expect(round()).toEqual(['thread.activity']);
  expect(observed).toBe(3);
});

test('settings.set refuses what is not a setting before applying any of it, as router.ts checkRpcParams', async () => {
  const client = await fake();
  const before = await client.call('settings.get', {});
  for (const [params, field] of [[null, 'params'], [{ unknownTypo: true, muteAgents: !before.muteAgents }, 'unknownTypo']] as const) {
    await expect(client.call('settings.set', params as never)).rejects.toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field } });
  }
  expect((await client.call('settings.get', {})).muteAgents).toBe(before.muteAgents);
});


test('a mochi on another provider account refuses a turn before journalling it, as threads.ts', async () => {
  const { FakeContext } = await import('./fake-client/context');
  const { seed } = await import('./fake-client/seed');
  const { threadMethods } = await import('./fake-client/threads');
  const ctx = new FakeContext({ delayMs: 0 });
  seed(ctx);
  const thread = ctx.thread('t-trace');
  const foreign = ctx.accounts.find(a => a.providerId !== thread.providerId && a.status === 'ok')!;
  Object.assign(thread, { accountId: foreign.id, agentSessionId: 'agt_session_foreign', status: 'idle' });
  const before = thread.turns.length;
  const methods = threadMethods(ctx);
  try {
    const refusal = await methods['turns.start']({ threadId: thread.id, prompt: 'Do not use another provider account' }).catch(error => error);
    expect(refusal).toMatchObject({ code: RpcErrorCode.Refused,
      message: `accountId: account ${foreign.id} belongs to provider ${foreign.providerId}; expected provider ${thread.providerId}`,
      data: { field: 'accountId', accountId: foreign.id, providerId: foreign.providerId, expected: thread.providerId } });
    expect(thread.turns).toHaveLength(before);
  } finally { await methods['turns.stop']({ threadId: thread.id }); }
});

test('a provider turned off refuses a turn and reports provider-disabled, as drivers/index.ts and threads/capabilities.ts', async () => {
  const client = await fake();
  const thread = await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  const events = heard(client, ['providers.updated']);
  const { loaded } = await client.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  expect(loaded.find(provider => provider.id === 'echo')?.enabled).toBe(false);
  expect(loaded.every(provider => typeof provider.enabled === 'boolean')).toBe(true);
  expect(events).toHaveLength(1);
  // Asking for what already stands tells nobody.
  await client.call('providers.setEnabled', { providerId: 'echo', enabled: false });
  expect(events).toHaveLength(1);

  const refusal = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' }).catch(error => error as { code: number; message: string; data: unknown });
  expect(refusal).toMatchObject({
    code: RpcErrorCode.Unavailable,
    message: 'Echo is turned off on this machine. Turn it on in Settings > Providers to use it',
    data: { providerId: 'echo', disabled: true },
  });
  expect(await code(client.call('providers.probe', { providerId: 'echo', accountId: 'a-echo' }))).toBe(RpcErrorCode.Unavailable);
  expect((await client.call('threads.capabilities', { threadId: thread.id })).compaction.reason).toBe('provider-disabled');

  await client.call('providers.setEnabled', { providerId: 'echo', enabled: true });
  expect(events).toHaveLength(2);
  expect(await code(client.call('turns.start', { threadId: thread.id, prompt: 'hello' }))).toBe('answered');
  await client.call('turns.stop', { threadId: thread.id });
});

test('revalidating a warm catalog answers before the new list is published', async () => {
  const client = await fake();
  const account = { providerId: 'codex', accountId: 'a-codex' };
  const saved = await client.call('providers.probe', account);
  // Advance the fake clock without changing this catalog.
  await client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
  let published = 0;
  client.on('providers.probed', event => { if (event.accountId === account.accountId) published++; });
  const look = () => client.call('providers.probe', { ...account, revalidate: true });
  const [first, second] = await Promise.all([look(), look()]);
  expect(first).toEqual(saved);
  expect(second).toEqual(saved);
  expect(published).toBe(0);
  await client.call('providers.probe', { ...account, refresh: true });
  expect(published).toBe(1);
});

test('a read under way when its provider is switched off and on again is neither published nor kept, as the core refuses it', async () => {
  const client = await fake();
  const published: string[] = [];
  client.on('providers.probed', (event) => { if (event.accountId === 'a-codex') published.push(event.accountId); });
  const read = client.call('providers.probe', { providerId: 'codex', accountId: 'a-codex' }).then(() => 'answered', (error: Error) => error.message);
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: false });
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: true });
  expect(await read).toMatch(/changed during discovery/);
  expect(published).toEqual([]);
});

test('a list read before its provider is switched off and on again is read again before a model it named is checked', async () => {
  const client = await fake();
  await client.call('providers.probe', { providerId: 'codex', accountId: 'a-codex' });
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: false });
  await client.call('providers.setEnabled', { providerId: 'codex', enabled: true });
  let reads = 0;
  client.on('providers.probed', (event) => { if (event.accountId === 'a-codex') reads++; });
  await client.call('threads.create', { projectId: 'p-boite', providerId: 'codex', accountId: 'a-codex', model: 'codex-demo', speed: 'fast' });
  expect(reads).toBe(1);
});

test('both OpenCode versions are on by default and only the owner can turn them off', async () => {
  const client = await fake();
  const listed = (await client.call('providers.list', {})).loaded;
  expect(listed.find(provider => provider.id === 'opencode-v2')).toMatchObject({ name: 'OpenCode 2', protocol: 'acp', enabled: true, available: true });
  expect(listed.find(provider => provider.id === 'opencode')).toMatchObject({ enabled: true, deprecated: { replacedBy: 'opencode-v2' } });
  expect(await code(client.call('providers.setEnabled', { providerId: 'nope', enabled: true }))).toBe(RpcErrorCode.NotFound);
  expect(await code(client.call('providers.setEnabled', { providerId: 'opencode-v2', enabled: 'yes' as unknown as boolean }))).toBe(RpcErrorCode.InvalidParams);
  const phone = await fake({ principal: 'session' });
  expect(await code(phone.call('providers.setEnabled', { providerId: 'opencode-v2', enabled: false }))).toBe(RpcErrorCode.Refused);
  const { loaded } = await client.call('providers.setEnabled', { providerId: 'opencode-v2', enabled: false });
  expect(loaded.find(provider => provider.id === 'opencode-v2')?.enabled).toBe(false);
});

test('an archived thread with no project reports archived before agent-session, as threads/capabilities.ts', async () => {
  const { FakeContext } = await import('./fake-client/context');
  const { seed } = await import('./fake-client/seed');
  const { capabilityMethods } = await import('./fake-client/capabilities');
  const ctx = new FakeContext({});
  seed(ctx);
  const thread = [...ctx.threads.values()][0]!;
  Object.assign(thread, { projectId: null, agentSessionId: undefined, archived: true });
  const capabilities = await capabilityMethods(ctx)['threads.capabilities']({ threadId: thread.id });
  expect(capabilities.steering.reason).toBe('archived');
});

test('a plugin turned off refuses login changes in its pools, as plugins/accounts.ts goes through #usable', async () => {
  const client = await fake();
  const params = { id: 'seat-pool', provider: 'opencode', action: 'switch', email: 'side@example.com' } as const;
  await client.call('plugins.setEnabled', { id: 'seat-pool', enabled: false });
  expect(await code(client.call('plugins.accountAction', params))).toBe(RpcErrorCode.Refused);
  await client.call('plugins.setEnabled', { id: 'seat-pool', enabled: true });
  const pools = await client.call('plugins.accountAction', params);
  expect(pools[0]!.accounts.find((account) => account.active)?.email).toBe('side@example.com');
});
