import type { PresenceStatus } from '@boite/contracts';
import { flushSync } from 'svelte';
import { expect, test, vi } from 'vitest';
import type { Store } from '../store.svelte';
import { dayEdges } from '../usage';
import { FakeClient } from '../fake-client';
import { Store as LiveStore } from '../store.svelte';
import { subagentsAtWork, subagentsWorkingIn, threadsAtWork } from '../work-counts';
import { agentDirectory } from '../agent-directory.svelte';
import { workspace } from '../workspace.svelte';
import { presence, storeWork, tokensAcross, tokensToday } from './publisher.svelte';

const usage = (input: number, output: number, cacheRead: number, cacheWrite: number) => ({ inputTokens: input, outputTokens: output, cacheReadTokens: cacheRead, cacheWriteTokens: cacheWrite, costUsdEquivalent: null });

test('the tokens of the day are every token since local midnight, cache included, private conversations left out, and nothing from a machine that cannot say', async () => {
  const now = new Date(2026, 10, 29, 15, 30).getTime();
  const asked: [string, unknown][] = [];
  const store = (answer: () => Promise<unknown>, connection = 'ready') => ({ connection, threads: [], client: { call: async (method: string, params: unknown) => { asked.push([method, params]); return answer(); } } }) as unknown as Store;
  const rows = [{ usage: usage(1_000, 200, 3_000_000, 50_000) }, { usage: usage(10, 5, 0, 0) }];
  const none = usage(0, 0, 0, 0);
  expect(await tokensToday(store(async () => ({ rows, incognito: none })), now)).toBe(3_051_215);
  expect(asked).toEqual([['usage.history', { edges: dayEdges(1, now) }]]);
  expect(dayEdges(1, now)).toEqual([new Date(2026, 10, 29).getTime(), new Date(2026, 10, 30).getTime()]);
  // The private turns the core still counts, archived subagents included, are taken back out.
  expect(await tokensToday(store(async () => ({ rows, incognito: usage(1_000, 200, 0, 0) })), now)).toBe(3_051_215 - 1_200);
  // An older core does not say what is private: its machine says nothing rather than its raw total.
  expect(await tokensToday(store(async () => ({ rows })), now)).toBeNull();
  expect(await tokensToday(store(async () => { throw new Error('offline'); }), now)).toBeNull();
  expect(await tokensToday(store(async () => ({ rows, incognito: none }), 'connecting'), now)).toBeNull();
});

test('the presence counts what the Threads button counts, less private work and rows no core vouched for', async () => {
  const client = new FakeClient({ delayMs: 0, working: 3, delegationDemo: true });
  const store = new LiveStore();
  try {
    store.attach(client);
    await store.connect();
    await store.reload();
    const said = (): [number, number] => { const work = storeWork(store); return [work.filter(each => !each.child).length, work.filter(each => each.child).length]; };
    const [agents, subagents] = said();
    expect(agents).toBeGreaterThan(0);
    expect(subagents).toBeGreaterThan(0);
    expect([agents, subagents]).toEqual([threadsAtWork([store]), subagentsAtWork([store])]);
    // A subagent of a private conversation on another machine: the rail of this machine counts it, the presence does not.
    const child = subagentsWorkingIn(store)[0]!;
    store.threads = store.threads.map(thread => thread === child ? { ...thread, incognitoParent: true } : thread);
    expect(said()).toEqual([agents, subagents - 1]);
    // Rows an older core sent, still held after an upgrade until the new list arrives.
    store.threads = store.threads.map(({ incognitoParent: _unsaid, ...thread }) => thread);
    expect(storeWork(store)).toEqual([]);
  } finally {
    client.close();
    store.detach();
  }
});

test('a mochi at work counts as an agent, once, and not while it waits on the user', async () => {
  const store = new LiveStore();
  const client = new FakeClient({ delayMs: 0 });
  try {
    store.attach(client);
    await store.connect();
    const rest = { status: 'idle' as const, openQuestions: 0, backgroundWork: null, backgroundWait: null, unread: false, incognitoParent: false };
    const rows = (patch: Record<string, object>) => store.threads.map(thread => ({ ...thread, ...rest, ...patch[thread.id] }));
    agentDirectory(store).snapshot = { profiles: [{ id: 'agent-1', name: 'Mira', status: 'active' }], sessions: [{ id: 'session-1', agentId: 'agent-1' }],
      work: [], runs: [], entrusted: [{ threadId: 't-descriptors', agentId: 'agent-1', at: 0 }] } as never;
    const agents = () => storeWork(store).filter(each => !each.child).length;
    // The mochi's own conversation mid-turn: off the Threads button, on the presence.
    store.threads = rows({ 't-trace': { agentSessionId: 'session-1', status: 'running', runningSince: 1 } });
    expect(threadsAtWork([store])).toBe(0);
    expect(agents()).toBe(1);
    // A thread entrusted to it, mid-turn, is one conversation at work: counted once.
    store.threads = rows({ 't-trace': { agentSessionId: 'session-1', status: 'running', runningSince: 1 }, 't-descriptors': { status: 'running', runningSince: 2 } });
    expect(agents()).toBe(2);
    // Waiting on the user, it is not at work, as a conversation asking is not.
    store.threads = rows({ 't-trace': { agentSessionId: 'session-1', status: 'waiting' } });
    expect(agents()).toBe(0);
  } finally {
    client.close();
    store.detach();
  }
});

test('the machines are read for the same day, even when midnight passes between two of them', async () => {
  const asked: unknown[] = [];
  const store = (tokens: number) => ({ connection: 'ready', client: { call: async (_method: string, params: unknown) => { asked.push(params); return { rows: [{ usage: usage(tokens, 0, 0, 0) }], incognito: usage(0, 0, 0, 0) }; } } }) as unknown as Store;
  const before = new Date(2026, 10, 29, 23, 59, 59, 999).getTime();
  const clock = vi.spyOn(Date, 'now').mockReturnValueOnce(before).mockReturnValue(before + 1);
  try {
    expect(await tokensAcross([store(10), store(5), store(0)])).toBe(15);
  } finally {
    clock.mockRestore();
  }
  expect(asked).toEqual([0, 1, 2].map(() => ({ edges: dayEdges(1, before) })));
  expect(await tokensAcross([])).toBeNull();
});

test('what the core says of the chat apps while it is asked wins over its answer, and the next answer counts again', async () => {
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  const client = new FakeClient({ delayMs: 0 });
  const store = new LiveStore();
  const answers: ((status: PresenceStatus) => void)[] = [], says: ((status: PresenceStatus) => void)[] = [];
  const call = client.call.bind(client), on = client.on.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) => method === 'presence.set'
    ? new Promise(resolve => { answers.push(resolve as never); }) : call(method as never, params)) as typeof client.call);
  vi.spyOn(client, 'on').mockImplementation(((event: string, hear: never) => { if (event === 'presence.status') says.push(hear); return on(event as never, hear); }) as typeof client.on);
  const none: PresenceStatus = { active: true, targets: [] }, found: PresenceStatus = { active: true, targets: [{ socket: 'discord-ipc-0', user: 'Ada' }] };
  const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
  try {
    store.attach(client);
    await store.connect();
    store.localCore = true;
    await store.saveSettings({ discordPresence: true });
    workspace.machines = [{ id: 'local', label: 'Local', store }];
    presence.start();
    await vi.waitFor(async () => { await settle(); expect([answers.length, says.length]).toEqual([1, 1]); });
    says[0]!(found);
    answers[0]!(none);
    await settle();
    expect(presence.status).toEqual(found);
    // Told something else, its answer is the newest word again.
    presence.setShowWhips(true);
    await vi.waitFor(async () => { await settle(); expect(answers.length).toBeGreaterThan(1); answers.at(-1)!(none); await settle(); expect(presence.status).toEqual(none); });
  } finally {
    presence.setShowWhips(false);
    workspace.machines = [];
    await settle();
    client.close();
    store.detach();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  }
});
