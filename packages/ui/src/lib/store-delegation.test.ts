import { describe, expect, test, vi } from 'vitest';
import { DEFAULT_DELEGATION_CONFIG, defaultCoordinationConfig, type RpcEventName, type RpcEvents } from '@boite/contracts';
import { FakeClient } from './fake-client';
import { Store } from './store.svelte';

async function team() {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const handlers = new Map<string, (payload: unknown) => void>();
  const on = client.on.bind(client);
  vi.spyOn(client, 'on').mockImplementation(((event: RpcEventName, handler: (payload: unknown) => void) => {
    handlers.set(event, handler);
    return on(event, handler);
  }) as typeof client.on);
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-team-running');
  await store.loadDelegation();
  await store.loadCoordination(undefined, false);
  const emit = <E extends RpcEventName>(event: E, payload: RpcEvents[E]) => handlers.get(event)!(payload);
  return { store, client, emit, close() { store.detach(); client.close(); } };
}

function hold(client: FakeClient, method: 'delegation.get' | 'collaboration.get') {
  const real = client.call.bind(client);
  const releases: (() => Promise<void>)[] = [];
  const snapshots: Promise<unknown>[] = [];
  const spy = vi.spyOn(client, 'call').mockImplementation(((name: string, params: never) => {
    if (name !== method) return real(name as never, params);
    const snapshot = real(name as never, params);
    snapshots.push(snapshot);
    return new Promise(resolve => releases.push(async () => { resolve(await snapshot); }));
  }) as typeof client.call);
  const count = () => spy.mock.calls.filter(([name]) => name === method).length;
  return { releases, snapshots, spy, count };
}

describe.each(['delegation.get', 'collaboration.get'] as const)('%s refreshes', method => {
  test('an eight-agent event burst uses one active read and one trailing read', async () => {
    const fixture = await team();
    const { store, client, emit } = fixture;
    const gate = hold(client, method);
    const event = method === 'delegation.get' ? 'delegation.changed' : 'collaboration.changed';
    const refresh = () => method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
    try {
      emit(event, { threadId: 't-team-running' });
      for (let i = 0; i < 8; i++) {
        emit(event, { threadId: 't-team-running' });
        if (method === 'delegation.get') emit(event, { threadId: 't-trace' });
      }
      const completed = refresh();
      expect(gate.count()).toBe(1);
      await gate.releases.shift()!();
      await vi.waitFor(() => expect(gate.count()).toBe(2));
      await gate.releases.shift()!();
      await completed;
      expect(gate.count()).toBe(2);
    } finally { gate.spy.mockRestore(); fixture.close(); }
  });

  test('an explicit caller finishes its own read while newer events continue', async () => {
    const fixture = await team();
    const { store, client, emit } = fixture;
    const gate = hold(client, method);
    const event = method === 'delegation.get' ? 'delegation.changed' : 'collaboration.changed';
    const refresh = () => method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
    try {
      const first = refresh();
      emit(event, { threadId: 't-team-running' });
      const explicit = refresh();
      await gate.releases.shift()!();
      await first;
      await vi.waitFor(() => expect(gate.count()).toBe(2));
      emit(event, { threadId: 't-team-running' });
      await gate.releases.shift()!();
      await explicit;
      expect(gate.count()).toBe(3);
      await gate.releases.shift()!();
    } finally { gate.spy.mockRestore(); fixture.close(); }
  });

  test('an overtaken conversation read cannot replace the new view or its loading state', async () => {
    const fixture = await team();
    const { store, client } = fixture;
    const gate = hold(client, method);
    const refresh = () => method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
    try {
      const old = refresh();
      await store.open('t-trace');
      const fresh = refresh();
      expect(gate.count()).toBe(2);
      await gate.releases.shift()!();
      await old;
      expect(method === 'delegation.get' ? store.delegationLoading : store.coordinationLoading).toBe(true);
      await gate.releases.shift()!();
      await fresh;
      expect(method === 'delegation.get' ? store.delegation?.rootThreadId : store.coordination?.self.threadId).toBe('t-trace');
    } finally { gate.spy.mockRestore(); fixture.close(); }
  });

  test('an old client cannot replace a same-id view from the new client', async () => {
    const fixture = await team();
    const { store, client } = fixture;
    const gate = hold(client, method);
    const freshClient = new FakeClient({ delayMs: 0, delegationDemo: true });
    try {
      const old = method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
      store.attach(freshClient);
      await store.connect();
      await store.open('t-trace');
      if (method === 'delegation.get') await store.loadDelegation();
      else await store.loadCoordination(undefined, false);
      const view = method === 'delegation.get' ? store.delegation : store.coordination;
      await gate.releases.shift()!();
      await old;
      expect(method === 'delegation.get' ? store.delegation : store.coordination).toBe(view);
    } finally { gate.spy.mockRestore(); fixture.close(); freshClient.close(); }
  });

  test('returning to the same conversation starts a new read instead of joining its old visit', async () => {
    const fixture = await team();
    const { store, client } = fixture;
    const gate = hold(client, method);
    const refresh = () => method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
    try {
      const old = refresh();
      await store.open('t-trace');
      await store.open('t-team-running');
      const fresh = refresh();
      expect(gate.count()).toBe(2);
      await gate.releases.shift()!();
      await old;
      expect(method === 'delegation.get' ? store.delegationLoading : store.coordinationLoading).toBe(true);
      await gate.releases.shift()!();
      await fresh;
      expect(method === 'delegation.get' ? store.delegationLoading : store.coordinationLoading).toBe(false);
    } finally { gate.spy.mockRestore(); fixture.close(); }
  });

  // A reload in E2E (coordination-live-ui.test.ts): the row of the thread the page had just reopened was clicked
  // while its read was out, and the messages panel stayed on its loading state with no letter.
  test('the same conversation opened again during a read is read again, not left loading', async () => {
    const fixture = await team();
    const { store, client } = fixture;
    const gate = hold(client, method);
    const refresh = () => method === 'delegation.get' ? store.loadDelegation() : store.loadCoordination(undefined, false);
    const loading = () => method === 'delegation.get' ? store.delegationLoading : store.coordinationLoading;
    try {
      const old = refresh();
      await store.open('t-team-running');
      await gate.releases.shift()!();
      await old;
      await vi.waitFor(() => expect(gate.count()).toBe(2));
      expect(loading()).toBe(true);
      await gate.releases.shift()!();
      await vi.waitFor(() => expect(loading()).toBe(false));
      expect(method === 'delegation.get' ? store.delegation : store.coordination).toEqual(await gate.snapshots[1]);
      expect(gate.count()).toBe(2);
    } finally { gate.spy.mockRestore(); fixture.close(); }
  });
});

test('a directory request joining an event read waits for the directory too', async () => {
  const fixture = await team();
  const { store, client } = fixture;
  const gate = hold(client, 'collaboration.get');
  try {
    const event = store.loadCoordination(undefined, false);
    const directory = store.loadCoordination(undefined, true);
    await gate.releases.shift()!();
    await event;
    await vi.waitFor(() => expect(gate.count()).toBe(2));
    expect(store.coordinationDirectory).toBeNull();
    await gate.releases.shift()!();
    await directory;
    expect(store.coordinationDirectory).not.toBeNull();
    expect(gate.spy.mock.calls.filter(([method]) => method === 'collaboration.directory')).toHaveLength(1);
  } finally { gate.spy.mockRestore(); fixture.close(); }
});

test('a saved coordination is shown before its refresh, and rejects the refresh of the save before', async () => {
  const fixture = await team();
  const { store, client } = fixture;
  const gate = hold(client, 'collaboration.get');
  try {
    await store.configureCoordination({ ...store.coordination!.config, mode: 'brief', resources: 'First assignment' });
    expect(store.coordination!.config.resources).toBe('First assignment');
    await store.configureCoordination({ ...store.coordination!.config, resources: 'Second assignment' });
    expect(store.coordination!.config.resources).toBe('Second assignment');
    await gate.releases.shift()!();
    expect(store.coordination!.config.resources).toBe('Second assignment');
    gate.spy.mockRestore();
    for (const release of gate.releases.splice(0)) await release();
    await vi.waitFor(() => expect(store.coordinationLoading).toBe(false));
    expect(store.coordination!.config.resources).toBe('Second assignment');
  } finally { gate.spy.mockRestore(); fixture.close(); }
});

// On a slow link the save of the second conversation starts once the third is open, after the answer of the first.
test.each(['delegation', 'collaboration'] as const)('a %s setting changed on a slow link builds on what its own conversation holds, never on the defaults', async kind => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const [first, second, third] = store.threads.filter(row => !row.parentThreadId && !row.archived).map(row => row.id);
  const closed = kind === 'delegation' ? { ...DEFAULT_DELEGATION_CONFIG, enabled: false, paused: true, profiles: [{ id: 'echo', name: 'Echo', providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null }] }
    : { ...defaultCoordinationConfig(), mode: 'off' as const, paused: true, remote: false };
  await client.call(`${kind}.configure`, { threadId: second!, config: closed } as never);
  const held = async () => (await client.call(`${kind}.get`, { threadId: second! })).config;
  const before = await held();
  const load = () => kind === 'delegation' ? store.loadDelegation() : store.loadCoordination(undefined, false);
  const change = () => kind === 'delegation' ? store.configureDelegation(() => ({ anyModel: false })) : store.configureCoordination({ resources: 'The second one' });
  const real = client.call.bind(client);
  let answer!: () => void;
  const link = new Promise<void>(resolve => { answer = resolve; });
  const spy = vi.spyOn(client, 'call').mockImplementation((async (name: string, params: never) => {
    if (name === `${kind}.configure`) await link;
    return real(name as never, params);
  }) as typeof client.call);
  try {
    await store.open(first!);
    await load();
    const saves = [change()];
    await store.open(second!);
    await load();
    saves.push(change());
    await store.open(third!);
    await load();
    answer();
    await Promise.all(saves);
    expect(await held()).toEqual({ ...before, ...(kind === 'delegation' ? { anyModel: false } : { resources: 'The second one' }) });
  } finally { spy.mockRestore(); store.detach(); client.close(); }
});

test('a save still waiting for a conversation left meanwhile leaves the read of the one on screen alone', async () => {
  const fixture = await team();
  const { store, client } = fixture;
  const real = client.call.bind(client);
  const release = { 'collaboration.configure': () => {}, 'collaboration.get': () => {} };
  const held = Object.fromEntries(Object.keys(release).map(name => [name, new Promise<void>(resolve => { release[name as keyof typeof release] = resolve; })]));
  const spy = vi.spyOn(client, 'call').mockImplementation((async (name: string, params: never) => {
    await held[name];
    return real(name as never, params);
  }) as typeof client.call);
  try {
    const saves = [store.configureCoordination({ resources: 'First' }), store.configureCoordination({ paused: true })];
    await store.open('t-trace');
    const reading = store.loadCoordination(undefined, false);
    // The second save starts here, with the read of the conversation on screen under way.
    release['collaboration.configure']();
    await saves[0];
    await new Promise(resolve => setTimeout(resolve, 5));
    release['collaboration.get']();
    await Promise.all([...saves, reading]);
    expect(store.coordination?.self.threadId).toBe('t-trace');
    expect(store.coordinationLoading).toBe(false);
  } finally { spy.mockRestore(); fixture.close(); }
});

test('a child load updates the current team without a get and survives an in-flight get', async () => {
  const fixture = await team();
  const { store, client } = fixture;
  const gate = hold(client, 'delegation.get');
  try {
    const agent = store.delegation!.agents.find(agent => agent.thread.id === 't-team-running')!;
    client.sampleLoad(agent.thread.id, 3);
    expect(agent.thread.load?.processes).toBe(3);
    expect(gate.count()).toBe(0);
    const loading = store.loadDelegation();
    // Capture the first response before delivering a newer pushed summary.
    await gate.snapshots[0];
    client.sampleLoad(agent.thread.id, 7);
    await gate.releases.shift()!();
    await loading;
    expect(store.delegation!.agents.find(agent => agent.thread.id === 't-team-running')!.thread.load?.processes).toBe(7);
  } finally { gate.spy.mockRestore(); fixture.close(); }
});

test('progress for a new child turn reaches the team row when its read completes', async () => {
  const fixture = await team();
  const { store, client, emit } = fixture;
  const threadId = 't-team-running';
  const progress = { turnId: 'new-turn', phase: 'thinking', detail: null, at: 2 } as const;
  const view = await client.call('delegation.get', { threadId });
  const incoming = view.agents.find(agent => agent.thread.id === threadId)!;
  incoming.thread.progress = null;
  const held = store.delegation!.agents.find(agent => agent.thread.id === threadId)!;
  held.thread.progress = { ...progress, turnId: 'previous-turn', at: 1 };
  const call = client.call.bind(client);
  let resolve!: (value: typeof view) => void;
  const response = new Promise<typeof view>(done => { resolve = done; });
  const spy = vi.spyOn(client, 'call').mockImplementation(((name: string, params: never) =>
    name === 'delegation.get' ? response : call(name as never, params)) as typeof client.call);
  try {
    const loading = store.loadDelegation();
    emit('thread.progress', { threadId, progress });
    expect(held.thread.progress?.turnId).toBe('previous-turn');
    resolve(view);
    await loading;
    expect(store.delegation!.agents.find(agent => agent.thread.id === threadId)!.thread.progress).toEqual(progress);
  } finally { spy.mockRestore(); fixture.close(); }
});

test('the delegation view has no global model override', async () => {
  const fixture = await team();
  try {
    expect(fixture.store.delegation).not.toHaveProperty('defaultRoute');
  } finally { fixture.close(); }
});
