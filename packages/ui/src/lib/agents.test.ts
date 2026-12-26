import { expect, vi } from 'vitest';
import { RpcErrorCode, type AgentsSnapshot } from '@boite/contracts';
import { RpcFailure } from './rpc-error';
import { test } from '../test/fake-client';
import { AgentsView, agentOfThread, agentRows, liveActivity, liveStep, openAgent, previewOf, avatarText } from './agents.svelte';
import { AgentDirectory, agentDirectory } from './agent-directory.svelte';
import { FakeAgents } from './fake-agents';
import { openQuestionPage } from './question-page';
import { rightPanel } from './right-panel.svelte';
import type { Store } from './store.svelte';
import { threadList } from '../test/thread-list';

test('an invalidation arriving as a snapshot completes still refreshes the view', async () => {
  const snapshot = new FakeAgents(() => {}).snapshot();
  let resolve!: (value: typeof snapshot) => void;
  const first = new Promise<typeof snapshot>(done => { resolve = done; });
  const call = vi.fn().mockReturnValueOnce(first).mockResolvedValue({ ...snapshot, revision: 2 });
  const store = { client: { call, on: () => () => {} } } as unknown as Store;
  const view = new AgentsView(store);
  try {
    const loading = view.refresh();
    resolve({ ...snapshot, revision: 1 });
    queueMicrotask(() => { void view.refresh(); });
    await loading;
    await expect.poll(() => view.snapshot?.revision).toBe(2);
  } finally { view.close(); }
});

test('background updates preserve a mutation error and a changed client gets a new subscription', async () => {
  const snapshot = new FakeAgents(() => {}).snapshot();
  const off = vi.fn();
  const first = { call: vi.fn().mockResolvedValue(snapshot), on: vi.fn(() => off) };
  const second = { call: vi.fn().mockResolvedValue({ ...snapshot, revision: 3 }), on: vi.fn(() => () => {}) };
  const source = { client: first as unknown as Store['client'] };
  const view = new AgentsView(source as unknown as Store);
  try {
    // On screen: the view follows `agents.changed`.
    view.start();
    await view.refresh();
    view.error = 'This change was refused';
    await view.refresh();
    expect(view.error).toBe('This change was refused');
    source.client = second as unknown as Store['client'];
    await view.refresh();
    expect(off).toHaveBeenCalledOnce();
    expect(second.on).toHaveBeenCalledWith('agents.changed', expect.any(Function));
    expect(view.snapshot?.revision).toBe(3);
  } finally { view.close(); }
});

test('the newest agent open wins over an older one answered last, and a navigation meanwhile drops it', async () => {
  const answers = new Map<string, (value: { threadId: string }) => void>();
  const call = vi.fn((_method: string, params: { agentId: string }) => new Promise(resolve => { answers.set(params.agentId, resolve); }));
  const open = vi.fn(async (_threadId: string) => {});
  const store = { client: { call, on: () => () => {} }, open, navigationGeneration: 0 } as unknown as Store & { navigationGeneration: number };
  const a = openAgent(store, 'a');
  const b = openAgent(store, 'b');
  answers.get('b')!({ threadId: 'thread-b' });
  await b;
  answers.get('a')!({ threadId: 'thread-a' });
  await a;
  expect(open.mock.calls.map(([threadId]) => threadId)).toEqual(['thread-b']);
  // Another thread or page opened while it waited: the agent's thread does not take the screen back.
  const c = openAgent(store, 'c');
  store.navigationGeneration++;
  answers.get('c')!({ threadId: 'thread-c' });
  await c;
  expect(open.mock.calls.map(([threadId]) => threadId)).toEqual(['thread-b']);
});

test('only an older core without agents.open falls back to the listed thread; another refusal is shown', async () => {
  const snapshot = { profiles: [], status: [], sessions: [{ agentId: 'a', threadId: 'thread-a' }] } as unknown as AgentsSnapshot;
  const refusal = { error: null as unknown };
  const call = vi.fn(async () => { throw refusal.error; });
  const open = vi.fn(async (_threadId: string) => {});
  const store = { client: { call, on: () => () => {} }, open, navigationGeneration: 0, error: '', previewAgentThread: vi.fn() } as unknown as Store;
  AgentsView.of(store).snapshot = snapshot;
  refusal.error = new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'agent a is archived' });
  expect(await openAgent(store, 'a')).toBeNull();
  expect(open).not.toHaveBeenCalled();
  expect(store.error).toContain('agent a is archived');
  refusal.error = new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method agents.open' });
  expect(await openAgent(store, 'a')).toBe('thread-a');
  expect(open.mock.calls.map(([threadId]) => threadId)).toEqual(['thread-a']);
});

test('two users of one view keep it listening until the last one leaves', async () => {
  const off = vi.fn();
  const client = { call: vi.fn().mockResolvedValue(new FakeAgents(() => {}).snapshot()), on: vi.fn(() => off) };
  const view = new AgentsView({ client } as unknown as Store);
  view.start();
  view.start();
  await view.refresh();
  view.pause();
  expect(off).not.toHaveBeenCalled();
  view.pause();
  expect(off).toHaveBeenCalledOnce();
  view.close();
});

test('the list puts the agent that spoke last first, leaves archived agents out and reads the live step from the thread row', () => {
  const at = (n: number) => 1_700_000_000_000 + n;
  const profile = (id: string, created: number, status: 'active' | 'archived' = 'active') => ({ id, name: id, domain: '', instructions: '', avatar: '', status, revision: 1, createdAt: at(created), updatedAt: at(created),
    selection: { providerId: 'echo', accountId: 'echo', model: null, effort: null, permissionMode: 'default' as const } });
  const status = (agentId: string, last: number | null, activity: string | null = null) => ({ agentId, threadId: `t-${agentId}`, state: 'idle' as const, activity, problem: null, nextWake: null, unread: 0,
    last: last === null ? null : { text: 'hi', at: at(last) }, today: { turns: 0, wakes: 0, quiet: 0, costUsd: 0 } });
  const snapshot = { profiles: [profile('old', 1), profile('new', 5), profile('gone', 9, 'archived'), profile('quiet', 3)], sessions: [{ id: 's', agentId: 'old', threadId: 't-old', revision: 1, createdAt: 0, updatedAt: 0 }],
    status: [status('old', 10, 'Run the tests'), status('new', null), status('quiet', null)] } as unknown as AgentsSnapshot;
  expect(agentRows(snapshot).map(r => r.profile.id)).toEqual(['old', 'new', 'quiet']);
  expect(agentOfThread(snapshot, 't-old')?.id).toBe('old');
  expect(agentOfThread(snapshot, 't-new')?.id).toBe('new');
  const row = agentRows(snapshot)[0]!;
  expect(liveStep(row.status, null)).toBe('Run the tests');
  expect(liveStep(row.status, { status: 'running', progress: { turnId: 'x', phase: 'tool', detail: 'Read App.svelte', at: 0 } } as never)).toBe('Read App.svelte');
});

test('a working row says what the step does, not the bare name of the tool it runs', () => {
  const status = (activity: string | null) => ({ agentId: 'a', threadId: 't', state: 'working' as const, activity, problem: null, nextWake: null, unread: 0, last: null, today: { turns: 0, wakes: 0, quiet: 0, costUsd: 0 } });
  const running = (phase: string, detail: string | null) => ({ status: 'running', progress: { turnId: 'x', phase, detail, at: 0 } }) as never;
  // The driver reports "Bash"; the snapshot carries the call's title.
  expect(liveActivity(status('Run the UI tests'), running('tool', 'Bash'))).toEqual({ kind: 'command', text: 'Run the UI tests' });
  // A call with no title reads as what it is about, its tool as the glyph.
  expect(liveActivity(status('Bash: git status'), running('tool', 'Bash'))).toEqual({ kind: 'command', text: 'git status' });
  // Nothing more than the name yet: the family says it in words.
  expect(liveActivity(status(null), running('tool', 'Read'))).toEqual({ kind: 'read', text: 'Reading a file' });
  expect(liveActivity(status(null), running('tool', 'Sleep'))).toEqual({ kind: 'sleep', text: 'Waiting a moment' });
  // Between calls the turn's phase speaks.
  expect(liveActivity(status('Run the UI tests'), running('thinking', null))).toEqual({ kind: 'thinking', text: 'Thinking' });
  expect(liveActivity(status(null), null)).toBeNull();
});

test('previews drop markdown and avatars fall back to initials', () => {
  expect(previewOf('**Done**: see [the PR](https://x.test)\n\n```ts\ncode\n```')).toBe('Done: see the PR code');
  expect(avatarText('Mira Scout', '')).toBe('MS');
});

test('while an agent works, the Agents page reads one snapshot a change with the open agent\'s desk, and the directory shares it', async () => {
  vi.useFakeTimers();
  const snapshot = new FakeAgents(() => {}).snapshot();
  const changed: (() => void)[] = [];
  const calls: unknown[] = [];
  const client = { call: vi.fn(async (_method: string, params: unknown) => { calls.push(params); return { ...snapshot, revision: calls.length }; }), on: vi.fn((_event: string, run: () => void) => { changed.push(run); return () => { changed.splice(changed.indexOf(run), 1); }; }) };
  const store = { client, threads: [] } as unknown as Store;
  const view = new AgentsView(store);
  const directory = agentDirectory(store);
  try {
    view.start();
    view.showDesk('agt_open');
    const release = directory.watch();
    await vi.advanceTimersByTimeAsync(3000);
    calls.length = 0;
    // A working agent: one `agents.changed` a second, for 30 seconds.
    for (let second = 0; second < 30; second++) { for (const run of changed) run(); await vi.advanceTimersByTimeAsync(1000); }
    expect(calls).toHaveLength(30);
    expect(new Set(calls.map(params => JSON.stringify(params)))).toEqual(new Set([JSON.stringify({ desk: 'agt_open' })]));
    expect(directory.snapshot).toBe(view.snapshot);
    // Off the page the directory reads its own snapshot again, with no desk.
    view.pause();
    calls.length = 0;
    for (const run of changed) run();
    await vi.advanceTimersByTimeAsync(2000);
    expect(calls).toEqual([{ desk: null }]);
    // The sidebar's open Mochis category lists every mochi's desk: the directory reads them all at once and at each
    // change, the Agents page too, so the snapshot it hands the directory keeps them; once folded, none again.
    calls.length = 0;
    const stopReading = directory.readDesks();
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toEqual([{}]);
    for (const run of changed) run();
    await vi.advanceTimersByTimeAsync(2000);
    await view.refresh();
    expect(calls).toEqual([{}, {}, {}]);
    stopReading();
    stopReading();
    calls.length = 0;
    for (const run of changed) run();
    await vi.advanceTimersByTimeAsync(2000);
    expect(calls).toEqual([{ desk: null }]);
    release();
  } finally { view.close(); vi.useRealTimers(); }
});

test('the directory counts an agent at work from its own status when this client has its thread row', () => {
  const store = { ...threadList([{ id: 't-a', agentSessionId: 's-a', status: 'idle', archived: false, runningSince: null }]), client: null } as unknown as Store;
  const directory = new AgentDirectory(store);
  directory.snapshot = { profiles: [{ id: 'a', name: 'A', avatar: '' }], sessions: [{ id: 's-a', agentId: 'a', threadId: 't-a' }],
    status: [{ agentId: 'a', threadId: 't-a', state: 'waiting' }] } as unknown as AgentsSnapshot;
  expect(directory.atWork.map(w => [w.agent.id, w.waiting])).toEqual([['a', true]]);
});

test('an agent opens its own thread on the Agents page, and the thread list comes back to the thread it showed', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  await store.open('t-trace');
  expect(store.page).toBe('chat');
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
  store.showAgents();
  const threadId = (await openAgent(store, mira.id))!;
  expect(store.openThread?.id).toBe(threadId);
  expect(store.page).toBe('agents');
  // Its thread takes the user's messages like any thread: an ordinary turn, answered.
  const turn = await client.call('turns.start', { threadId, prompt: 'hello' });
  await vi.waitFor(() => expect(store.openThread?.turns.find(t => t.id === turn.id)?.status).toBe('done'));
  store.showChat();
  await vi.waitFor(() => expect(store.openThread?.id).toBe('t-trace'));
  expect(store.page).toBe('chat');
});

test('Open on an agent\'s login question shows the page beside its conversation, on the Agents page', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const iris = view.snapshot!.profiles.find(p => p.name === 'Iris')!;
  store.showAgents();
  const threadId = (await openAgent(store, iris.id))!;
  await vi.waitFor(() => expect(store.pendingQuestions.some(q => q.threadId === threadId && q.open)).toBe(true));
  const question = store.pendingQuestions.find(q => q.threadId === threadId && q.open)!;
  await openQuestionPage(store, threadId, question.id);
  expect(store.page).toBe('agents');
  expect(store.openThread?.id).toBe(threadId);
  const panel = rightPanel.for(store.threadKey(threadId));
  await vi.waitFor(() => expect(panel.active?.kind).toBe('agent-browser'));
  expect(panel.isOpen).toBe(true);
  expect((await client.call('browser.remoteStatus', { threadId })).tabs).toMatchObject([{ url: 'https://dashboard.example.com/login', active: true }]);
});

test('openAgent preloads a known thread from the directory in parallel with agents.open and releases it on refusal', async () => {
  const events: string[] = [];
  let resolveOpen!: (value: { threadId: string }) => void;
  let rejectOpen!: (reason: Error) => void;
  const client = {
    call: vi.fn((method: string) => {
      events.push(`call:${method}`);
      return new Promise<{ threadId: string }>((resolve, reject) => { resolveOpen = resolve; rejectOpen = reject; });
    }),
    on: vi.fn(() => () => {}),
  };
  const store = {
    client,
    threads: [],
    previewAgentThread: vi.fn(),
    preload: vi.fn((id: string) => { events.push(`preload:${id}`); return () => { events.push(`release:${id}`); }; }),
    open: vi.fn(async (id: string) => { events.push(`open:${id}`); }),
  } as unknown as Store;
  const directory = agentDirectory(store);
  directory.snapshot = {
    profiles: [{ id: 'agt_1', name: 'Nova', avatar: '' }],
    sessions: [{ id: 'ses_1', agentId: 'agt_1', threadId: 'thr_1' }],
    status: [{ agentId: 'agt_1', threadId: 'thr_1', state: 'idle' }],
  } as unknown as AgentsSnapshot;

  const first = openAgent(store, 'agt_1');
  expect(events).toEqual(['preload:thr_1', 'call:agents.open']);
  resolveOpen({ threadId: 'thr_1' });
  expect(await first).toBe('thr_1');
  expect(events).toEqual(['preload:thr_1', 'call:agents.open', 'open:thr_1', 'release:thr_1']);

  events.length = 0;
  const second = openAgent(store, 'agt_1');
  expect(events).toEqual(['preload:thr_1', 'call:agents.open']);
  rejectOpen(new Error('refused'));
  expect(await second).toBeNull();
  expect(store.error).toBe('refused');
  expect(events).toEqual(['preload:thr_1', 'call:agents.open', 'release:thr_1']);
});

test('releasing a pointer preload while agents.open is still in flight keeps openAgent\'s shared preload alive', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
  const knownThreadId = view.snapshot!.sessions.find(s => s.agentId === mira.id)!.threadId;
  const rawCall = client.call.bind(client);
  let releaseOpen!: () => void;
  let gets = 0;
  let unsubs = 0;
  vi.spyOn(client, 'call').mockImplementation(async (method: string, params?: unknown) => {
    if (method === 'threads.get' && (params as { threadId?: string })?.threadId === knownThreadId) gets += 1;
    if (method === 'threads.unsubscribe' && (params as { threadId?: string })?.threadId === knownThreadId) unsubs += 1;
    if (method === 'agents.open') {
      await new Promise<void>(resolve => { releaseOpen = resolve; });
    }
    return rawCall(method as never, params as never);
  });

  // Pointerdown starts the preload; click invokes openAgent which shares it; pointerup grace expires before agents.open returns.
  const releasePress = store.preload(knownThreadId);
  const opening = openAgent(store, mira.id);
  releasePress();
  await Promise.resolve();
  releaseOpen();
  expect(await opening).toBe(knownThreadId);
  expect(store.openThread?.id).toBe(knownThreadId);
  expect(gets).toBe(1);
  expect(unsubs).toBe(0);
});

test('reopening a mochi after Back cancels a claimed open reuses the new preload and keeps the core subscribed', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(p => p.name === 'Mira')!;
  const threadId = view.snapshot!.sessions.find(s => s.agentId === mira.id)!.threadId;
  const rawCall = client.call.bind(client);
  const getResolvers: (() => void)[] = [];
  let releaseSecondOpen!: () => void;
  let openCalls = 0;
  let getCalls = 0;
  let unsubs = 0;
  vi.spyOn(client, 'call').mockImplementation(async (method: string, params?: unknown) => {
    if (method === 'threads.get' && (params as { threadId?: string })?.threadId === threadId) {
      getCalls += 1;
      await new Promise<void>(resolve => { getResolvers.push(resolve); });
    }
    if (method === 'threads.unsubscribe' && (params as { threadId?: string })?.threadId === threadId) {
      unsubs += 1;
    }
    if (method === 'agents.open') {
      openCalls += 1;
      if (openCalls === 2) await new Promise<void>(resolve => { releaseSecondOpen = resolve; });
    }
    return rawCall(method as never, params as never);
  });

  // First open claims preload #1 and paints the unloaded bare row while threads.get #1 is still in flight.
  store.showAgents();
  const first = openAgent(store, mira.id);
  await vi.waitFor(() => expect(getResolvers).toHaveLength(1));
  await vi.waitFor(() => expect(store.openThread?.id).toBe(threadId));

  // Back invalidates open #1, then the user immediately re-opens Mira (preload #2 starts while agents.open #2 waits).
  store.showAgents();
  const second = openAgent(store, mira.id);
  await vi.waitFor(() => expect(getResolvers).toHaveLength(2));

  // Resolving threads.get #1 retires open #1 while preload #2 is waiting: it must not unsubscribe Mira on the core.
  getResolvers.shift()!();
  await first;

  // Resolving agents.open #2 and threads.get #2 must claim preload #2 (no 3rd fetch) and stay subscribed on the core.
  releaseSecondOpen();
  getResolvers.shift()!();
  expect(await second).toBe(threadId);
  expect(store.openThread?.id).toBe(threadId);
  expect(store.subscribedThreadId).toBe(threadId);
  expect(getCalls).toBe(2);
  expect(unsubs).toBe(0);
  expect(client.coreSubscribers).toContain(threadId);
});

test('a held Mochi opens before validation and a refusal returns to the previous conversation', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(profile => profile.name === 'Mira')!;
  const threadId = view.snapshot!.sessions.find(session => session.agentId === mira.id)!.threadId;
  await store.open(threadId);
  const messages = store.openThread!.messages.map(message => message.id);
  await store.open('t-trace');
  const real = client.call.bind(client);
  let refuse!: (reason: Error) => void;
  const gate = new Promise<never>((_resolve, reject) => { refuse = reject; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => method === 'agents.open' ? gate : real(method, params));
  const opening = openAgent(store, mira.id);
  expect(store.openThread?.id).toBe(threadId);
  expect(store.openThread?.messages.map(message => message.id)).toEqual(messages);
  expect(store.loadingThreadId).toBeNull();
  refuse(new Error('Mochi access changed'));
  expect(await opening).toBeNull();
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.error).toBe('Mochi access changed');
});

test('a refused second press on a held Mochi restores the last confirmed conversation', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(profile => profile.name === 'Mira')!;
  const threadId = view.snapshot!.sessions.find(session => session.agentId === mira.id)!.threadId;
  await store.open(threadId);
  await store.open('t-trace');
  const real = client.call.bind(client);
  const refusals: ((reason: Error) => void)[] = [];
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => method === 'agents.open'
    ? new Promise<never>((_resolve, reject) => { refusals.push(reject); }) : real(method, params));

  const first = openAgent(store, mira.id);
  const second = openAgent(store, mira.id);
  expect(store.openThread?.id).toBe(threadId);
  refusals[1]!(new Error('Mochi access changed'));
  expect(await second).toBeNull();
  refusals[0]!(new Error('Older refusal'));
  expect(await first).toBeNull();
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.error).toBe('Mochi access changed');
});

test('a threads.get refusal after previewing a held Mochi restores the last confirmed conversation and page', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = AgentsView.of(store);
  await view.refresh();
  const mira = view.snapshot!.profiles.find(profile => profile.name === 'Mira')!;
  const threadId = view.snapshot!.sessions.find(session => session.agentId === mira.id)!.threadId;
  await store.open(threadId);
  await store.open('t-trace');
  expect(store.page).toBe('chat');

  const real = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(async (method, params) => {
    if (method === 'threads.get' && (params as { threadId?: string })?.threadId === threadId) {
      throw new RpcFailure({ code: RpcErrorCode.NotFound, message: 'Thread removed' });
    }
    return real(method, params);
  });

  await openAgent(store, mira.id);
  expect(store.openThread?.id).toBe('t-trace');
  expect(store.page).toBe('chat');
  expect(store.error).toBe('Thread removed');
});
