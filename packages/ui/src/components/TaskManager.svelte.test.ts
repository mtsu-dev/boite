import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode, type AgentResourceSnapshot } from '@boite/contracts';
import { RpcFailure } from '../lib/client';
import { strings } from '../lib/strings';
import { bytes, percent } from '../lib/format';
import { test } from '../test/fake-client';
import { workspace } from '../lib/workspace.svelte';
import { lose } from '../test/lost';
import TaskManager from './TaskManager.svelte';
import MobileSettings from './MobileSettings.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  vi.restoreAllMocks();
  document.body.innerHTML = '';
});
const settle = async () => { for (let i = 0; i < 30; i++) { await Promise.resolve(); flushSync(); } };
const element = (selector: string) => {
  const found = document.querySelector<HTMLElement>(selector);
  expect(found, selector).not.toBeNull();
  return found!;
};
const rows = () => [...document.querySelectorAll<HTMLElement>('[data-testid="task-manager-agent"]')];
const click = async (element: HTMLElement) => { element.click(); await settle(); };
const visibility = () => vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
const setVisible = async (visible: ReturnType<typeof visibility>, state: 'visible' | 'hidden') => {
  visible.mockReturnValue(state);
  document.dispatchEvent(new Event('visibilitychange'));
  await settle();
};

test('available zero readings differ from missing measurements, with search and per-agent rates', async ({ store, client }) => {
  visibility();
  const snapshot = await client.call('resources.usage', {});
  expect(snapshot.agents.length).toBeGreaterThan(0);
  const initial = snapshot.agents[0]!;
  const known = { ...initial, title: 'Known agent', load: { processes: 1, cpuPercent: 0, memoryBytes: 8 * 1048576 }, loadAvailable: { cpu: true, memory: true }, network: { ...initial.network, coverage: 'partial' as const, source: 'linux-tcp-info' as const, readBytes: 8192, writeBytes: 16384, readBytesPerSecond: 4096, writeBytesPerSecond: 8192 } };
  const missing = { ...initial, threadId: 'unmeasured', title: 'Unmeasured agent', loadAvailable: { cpu: false, memory: false }, load: { processes: 1, cpuPercent: 0, memoryBytes: 0 } };
  const unflagged = { ...missing, threadId: 'unspecified', title: 'Flags missing', loadAvailable: undefined };
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.usage' ? Promise.resolve({ ...snapshot, agents: [missing, unflagged, known] }) as ReturnType<typeof client.call> : original(method, params as never));
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  expect(rows().map(row => row.dataset.threadId)).toEqual([known.threadId, unflagged.threadId, missing.threadId]);
  expect(rows()[0]!.querySelector('[data-testid="task-manager-cpu"]')!.textContent).toBe(percent(0));
  expect(rows()[0]!.querySelector('[data-testid="task-manager-memory"]')!.textContent).toBe(bytes(8 * 1048576));
  expect(rows()[1]!.querySelector('[data-testid="task-manager-cpu"]')!.textContent).toBe(strings.resources.unknown);
  expect(rows()[1]!.querySelector('[data-testid="task-manager-memory"]')!.textContent).toBe(strings.resources.unknown);
  expect(rows()[2]!.querySelector('[data-testid="task-manager-cpu"]')!.textContent).toBe(strings.resources.unknown);
  expect(rows()[0]!.querySelector('[data-testid="task-manager-network"]')!.textContent).toContain(bytes(4096));
  expect(rows()[0]!.querySelector('[data-testid="task-manager-disk"]')!.textContent).toContain(strings.resources.unknown);
  const search = element('[data-testid="task-manager-search"]') as HTMLInputElement;
  search.value = 'unmeasured'; search.dispatchEvent(new Event('input')); await settle();
  expect(rows().map(row => row.dataset.threadId)).toEqual([missing.threadId]);
  search.value = 'no such agent'; search.dispatchEvent(new Event('input')); await settle();
  expect(element('[data-testid="task-manager-empty"]').textContent).toBe(strings.taskManager.noMatches);
  // The field's own clear, not the engine's, empties it and leaves the caret there.
  const clear = element('[data-testid="task-manager-search-clear"]');
  expect(clear.getAttribute('aria-label')).toBe(strings.taskManager.clearSearch);
  await click(clear);
  expect(search.value).toBe('');
  expect(document.activeElement).toBe(search);
  expect(rows()).toHaveLength(3);
  expect(document.querySelector('[data-testid="task-manager-search-clear"]')).toBeNull();
});

test('a sign-in Boite runs is listed under its provider, with nothing to open or stop', async ({ store, client }) => {
  visibility();
  const snapshot = await client.call('resources.usage', {});
  const agent = snapshot.agents[0]!;
  const provider = store.providers.find(row => row.id === agent.providerId)!;
  const signIn = { ...agent, threadId: `login:${provider.id}`, title: 'Sign-in', model: null, status: 'running' as const, projectId: null, parentThreadId: null };
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.usage' ? Promise.resolve({ ...snapshot, agents: [agent, signIn] }) as ReturnType<typeof client.call> : original(method, params as never));
  const select = vi.spyOn(workspace, 'select');
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  const row = element(`[data-thread-id="login:${provider.id}"]`);
  expect(row.querySelector('.title')!.textContent).toBe(`${strings.taskManager.signIn}${provider.name}`);
  expect(row.querySelector('.identity button')).toBeNull();
  expect(row.textContent).not.toContain(strings.taskManager.stop);
  (row.querySelector('.title') as HTMLElement).click(); await settle();
  expect(select).not.toHaveBeenCalled();
  expect(element(`[data-thread-id="${agent.threadId}"]`).textContent).toContain(strings.taskManager.stop);
});

test('watching follows visibility, stops on close and resumes immediately when visible', async ({ store, client }) => {
  vi.useFakeTimers();
  const visible = visibility();
  const call = vi.spyOn(client, 'call');
  const watches = () => call.mock.calls.filter(([method]) => method === 'resources.usage').map(([, params]) => (params as { watch: boolean }).watch);
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  expect(watches()).toEqual([true]);
  await vi.advanceTimersByTimeAsync(2000); await settle();
  expect(watches()).toEqual([true, true]);
  await setVisible(visible, 'hidden');
  await vi.advanceTimersByTimeAsync(10000); await settle();
  expect(watches()).toEqual([true, true, false]);
  await setVisible(visible, 'visible');
  expect(watches()).toEqual([true, true, false, true]);
  await unmount(mounted); mounted = undefined;
  await vi.advanceTimersByTimeAsync(10000);
  expect(watches()).toEqual([true, true, false, true, false]);
});

test('a paired phone sent to the task manager by a link has no process-stop control', async ({ ready }) => {
  visibility();
  const { store, client } = await ready({ delayMs: 0, principal: 'session' });
  expect(store.owner).toBe(false);
  const open = vi.spyOn(store, 'open');
  const beforeOpen = vi.fn(() => expect(open).not.toHaveBeenCalled());
  mounted = mount(MobileSettings, { target: document.body, props: { store, onopenthread: beforeOpen } });
  await settle();
  // A peer in the Advanced family of the phone's list, where a paired phone has no Diagnostics to hold it.
  expect(document.querySelector('[data-testid="settings-tab-diagnostics"]')).toBeNull();
  await click(element('[data-testid="settings-tab-task-manager"]'));
  await vi.waitFor(() => expect(document.querySelector('[data-testid="task-manager-agent"]')).not.toBeNull());
  expect(element('[data-testid="task-manager"]').textContent).not.toContain(strings.taskManager.stop);
  await expect(client.call('resources.killTree', { threadId: rows()[0]!.dataset.threadId! })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const threadId = rows()[0]!.dataset.threadId!;
  await click(element(`[data-thread-id="${threadId}"] .title`));
  expect(beforeOpen).toHaveBeenCalledOnce();
  expect(open).toHaveBeenCalledWith(threadId);
  expect(store.openThread?.id).toBe(threadId);
  expect(store.page).toBe('chat');
  store.showSettings('task-manager');
  // Back climbs to Home: a page of a family, not of an index.
  await click(element('[data-testid="mobile-settings-back"]'));
  expect(document.querySelector('[data-testid="mobile-settings-home"]')).not.toBeNull();
  expect(document.querySelector('[data-testid="task-manager"]')).toBeNull();
});

test('an older core explains the unavailable method without repeated automatic requests', async ({ store, client }) => {
  vi.useFakeTimers();
  const visible = visibility();
  const original = client.call.bind(client);
  let supported = false;
  const call = vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.usage' && !supported ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method resources.usage' })) : original(method, params));
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  expect(element('[data-testid="task-manager-error"]').textContent).toContain(strings.taskManager.unsupported);
  await vi.advanceTimersByTimeAsync(10000); await settle();
  await setVisible(visible, 'hidden'); await setVisible(visible, 'visible');
  expect(call.mock.calls.filter(([method, params]) => method === 'resources.usage' && (params as { watch: boolean }).watch)).toHaveLength(1);
  supported = true;
  await click(element('[data-testid="task-manager-error"] button'));
  expect(rows().length).toBeGreaterThan(0);
  expect(document.querySelector('[data-testid="task-manager-error"]')).toBeNull();
});

test('stopping processes cannot be undone by an older pending snapshot', async ({ store, client }) => {
  vi.useFakeTimers(); visibility();
  const original = client.call.bind(client);
  const snapshot = await original('resources.usage', {});
  let deliver!: (snapshot: AgentResourceSnapshot) => void;
  let reads = 0;
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.usage' && (params as { watch?: boolean }).watch && ++reads === 2 ? new Promise<AgentResourceSnapshot>(resolve => deliver = resolve) as ReturnType<typeof client.call> : original(method, params));
  mounted = mount(TaskManager, { target: document.body, props: { store } }); await settle();
  const threadId = snapshot.agents[0]!.threadId;
  await vi.advanceTimersByTimeAsync(2000); await settle();
  await click(element(`[data-thread-id="${threadId}"] .actions button`));
  await click(element(`[data-thread-id="${threadId}"] .actions button.danger`));
  expect(rows().map(row => row.dataset.threadId)).not.toContain(threadId);
  deliver(snapshot); await settle();
  expect(rows().map(row => row.dataset.threadId)).not.toContain(threadId);
  expect((await original('resources.list', {})).map(row => row.threadId)).not.toContain(threadId);
});

test('closing during a pending stop cannot renew the resource watch', async ({ store, client }) => {
  visibility();
  let finish!: () => void;
  const original = client.call.bind(client);
  const call = vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.killTree' ? new Promise<{ killed: number }>(resolve => finish = () => resolve({ killed: 1 })) as ReturnType<typeof client.call> : original(method, params));
  mounted = mount(TaskManager, { target: document.body, props: { store } }); await settle();
  const row = rows()[0]!;
  await click(row.querySelector<HTMLElement>('.actions button')!);
  await click(row.querySelector<HTMLElement>('.actions button.danger')!);
  expect(row.textContent).toContain(strings.taskManager.stopping);
  await unmount(mounted); mounted = undefined;
  const readsAtClose = call.mock.calls.filter(([method]) => method === 'resources.usage').length;
  finish(); await settle();
  expect(call.mock.calls.filter(([method]) => method === 'resources.usage')).toHaveLength(readsAtClose);
  expect(call.mock.calls.filter(([method]) => method === 'resources.usage').at(-1)).toEqual(['resources.usage', { watch: false }]);
});

test('a replacement machine rejects the previous machine snapshot even when IDs match', async ({ ready }) => {
  visibility();
  const a = await ready({ delayMs: 0, coreId: 'machine-a' });
  const b = await ready({ delayMs: 0, coreId: 'machine-b' });
  const older = await a.client.call('resources.usage', {});
  const newer = await b.client.call('resources.usage', {});
  expect(older.agents[0]!.threadId).toBe(newer.agents[0]!.threadId);
  vi.useFakeTimers();
  let deliver!: (snapshot: AgentResourceSnapshot) => void;
  let reads = 0;
  const original = a.client.call.bind(a.client);
  vi.spyOn(a.client, 'call').mockImplementation((method, params) => method === 'resources.usage' && (params as { watch: boolean }).watch && ++reads === 2 ? new Promise<AgentResourceSnapshot>(resolve => deliver = resolve) as ReturnType<typeof a.client.call> : original(method, params));
  const props = $state({ store: a.store });
  mounted = mount(TaskManager, { target: document.body, props }); await settle();
  await click(rows()[0]!.querySelector<HTMLElement>('.actions button')!);
  expect(element('.actions button.danger').textContent).toBe(strings.taskManager.stop);
  await vi.advanceTimersByTimeAsync(2000); await settle();
  props.store = b.store; flushSync(); await settle();
  expect(rows().length).toBe(newer.agents.length);
  expect(document.querySelector('.actions button.danger')).toBeNull();
  deliver({ ...older, agents: older.agents.map(row => ({ ...row, title: 'Stale machine A' })) }); await settle();
  expect(document.body.textContent).not.toContain('Stale machine A');
  expect(element('[data-testid="task-manager"]').textContent).toContain(newer.agents[0]!.title);
});

test('an old machine stop cannot clear a newer machine pending stop', async ({ ready }) => {
  visibility();
  const a = await ready({ delayMs: 0, coreId: 'machine-a' });
  const b = await ready({ delayMs: 0, coreId: 'machine-b' });
  const finishes: (() => void)[] = [];
  for (const { client } of [a, b]) {
    const original = client.call.bind(client);
    vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.killTree' ? new Promise<{ killed: number }>(resolve => finishes.push(() => resolve({ killed: 1 }))) as ReturnType<typeof client.call> : original(method, params));
  }
  const props = $state({ store: a.store });
  mounted = mount(TaskManager, { target: document.body, props }); await settle();
  const stopFirst = async () => {
    await click(rows()[0]!.querySelector<HTMLElement>('.actions button')!);
    await click(element('.actions button.danger'));
  };
  await stopFirst();
  expect(element('.actions button').textContent).toBe(strings.taskManager.stopping);
  props.store = b.store; flushSync(); await settle();
  expect(element('.actions button').hasAttribute('disabled')).toBe(false);
  await stopFirst();
  finishes[0]!(); await settle();
  expect(element('.actions button').textContent).toBe(strings.taskManager.stopping);
  expect(element('.actions button').hasAttribute('disabled')).toBe(true);
  finishes[1]!(); await settle();
  expect(element('.actions button').hasAttribute('disabled')).toBe(false);
});

test('every machine has its card, and the one picked lists its agents', async ({ ready }) => {
  visibility();
  const a = await ready({ delayMs: 0, coreId: 'machine-a' });
  const b = await ready({ delayMs: 0, coreId: 'machine-b' });
  const original = b.client.call.bind(b.client);
  // The laptop runs an older core: its card says so, and its agents have no GPU column.
  const call = vi.spyOn(b.client, 'call').mockImplementation((method, params) => method === 'resources.machine' ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method resources.machine' })) : original(method, params));
  // The Mac reads only its total memory: the overview leaves it out rather than count it idle.
  const c = await ready({ delayMs: 0, coreId: 'machine-c' });
  const macCall = c.client.call.bind(c.client);
  vi.spyOn(c.client, 'call').mockImplementation(async (method, params) => {
    const answer = await macCall(method, params);
    return method === 'resources.machine' ? { ...answer, memory: { ...(answer as { memory: object }).memory, totalBytes: 64 * 2 ** 30, availableBytes: null } } : answer;
  });
  const listed = workspace.machines;
  workspace.machines = [{ id: 'https://laptop.test', label: 'Laptop', store: b.store }, { id: 'desk', label: 'Desk', store: a.store }, { id: 'mac', label: 'Mac', store: c.store }];
  try {
    const props = $state({ store: a.store });
    mounted = mount(TaskManager, { target: document.body, props }); await settle();
    const cards = () => [...document.querySelectorAll<HTMLElement>('[data-testid="task-manager-machine"]')];
    const card = (id: string) => cards().find(row => row.dataset.machineId === id)!;
    expect(cards().map(row => row.dataset.machineId).sort()).toEqual(['desk', 'https://laptop.test', 'mac']);
    const memoryInUse = [...document.querySelectorAll('.overview > div')].find(row => row.textContent?.includes(strings.taskManager.memoryInUse))!.querySelector('strong')!.textContent;
    expect(memoryInUse).toBe(card('desk').querySelector('[data-testid="task-manager-machine-memory"] b')!.textContent);
    expect(card('desk').getAttribute('aria-pressed')).toBe('true');
    expect(card('desk').querySelector('[data-testid="task-manager-machine-cpu"]')!.textContent).toMatch(/\d+%/);
    expect(card('desk').querySelector('[data-testid="task-manager-machine-storage"]')!.textContent).toContain('C:');
    expect(card('desk').textContent).toContain('AMD Radeon RX 6750 XT');
    // The line under the name wraps on a narrow card; hovering it reads it whole too.
    const details = card('desk').querySelector<HTMLElement>('.name small')!;
    expect(details.title).toBe(details.textContent);
    expect(card('https://laptop.test').textContent).toContain(strings.taskManager.machine.unsupported);
    expect(element('.heading h2').textContent).toBe(strings.taskManager.agentsOn('Desk'));
    expect(rows()[0]!.querySelector('[data-testid="task-manager-gpu"]')!.textContent).toBe(percent(0));
    await click(card('https://laptop.test'));
    expect(card('https://laptop.test').getAttribute('aria-pressed')).toBe('true');
    expect(element('.heading h2').textContent).toBe(strings.taskManager.agentsOn('Laptop'));
    expect(call.mock.calls.some(([method]) => method === 'resources.usage')).toBe(true);
    expect(rows().length).toBeGreaterThan(0);
    expect(rows()[0]!.querySelector('[data-testid="task-manager-gpu"]')).toBeNull();
    // A page opened for another machine starts from that machine again.
    props.store = b.store; flushSync(); await settle();
    props.store = a.store; flushSync(); await settle();
    expect(element('.heading h2').textContent).toBe(strings.taskManager.agentsOn('Desk'));
  } finally {
    workspace.machines = listed;
  }
});

test('the subtitle sits under the title in one block, like the other settings pages', async ({ store }) => {
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  // The page header spreads its children apart: a title and a subtitle side by side end up on opposite edges.
  const header = element('[data-testid="task-manager"] > header');
  expect(header.children).toHaveLength(1);
  expect([...header.firstElementChild!.children].map((child) => child.tagName)).toEqual(['H1', 'P']);
});

test('one machine is plain content, its storage reads free of total, and a reconnect keeps what was read', async ({ store, client }) => {
  visibility();
  const original = client.call.bind(client);
  const machineRead = vi.fn((method: string, params: unknown) => original(method as never, params as never));
  vi.spyOn(client, 'call').mockImplementation((method, params) => machineRead(method, params) as never);
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  const card = element('[data-testid="task-manager-machine"]');
  // Alone, the card picks nothing: no button, no pressed state.
  expect(card.tagName).toBe('DIV');
  expect(card.hasAttribute('aria-pressed')).toBe(false);
  const machine = await original('resources.machine', {});
  const volume = machine.volumes[0]!;
  expect(card.querySelector('[data-testid="task-manager-machine-storage"]')!.textContent).toContain(strings.taskManager.machine.free(bytes(volume.freeBytes), bytes(volume.totalBytes)));
  expect(card.querySelector('[data-testid="task-manager-machine-memory"]')!.textContent).toContain(strings.taskManager.machine.agents(bytes(machine.memory.agentBytes)));
  expect(rows().length).toBeGreaterThan(0);
  // The same machine's link drops and comes back: its card and list keep their last reading meanwhile.
  lose(store); await settle();
  expect(card.querySelector('[data-testid="task-manager-machine-cpu"]')).not.toBeNull();
  expect(card.textContent).toContain(strings.taskManager.machine.connecting);
  expect(rows().length).toBeGreaterThan(0);
  store.connection = 'ready'; await settle();
  expect(card.querySelector('[data-testid="task-manager-machine-cpu"]')).not.toBeNull();
  expect(card.textContent).not.toContain(strings.taskManager.machine.reading);
  expect(rows().length).toBeGreaterThan(0);
});

test('a machine\'s rows are there before it answers, and its last reading as the page comes back', async ({ store, client }) => {
  visibility();
  const original = client.call.bind(client);
  let answer!: () => void;
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.machine' ? new Promise(resolve => { answer = () => resolve(original(method, params as never)); }) as ReturnType<typeof client.call> : original(method, params as never));
  const lines = () => [...element('[data-testid="task-manager-machine"]').querySelectorAll('.metric > .line')].length;
  mounted = mount(TaskManager, { target: document.body, props: { store } }); await settle();
  expect(lines()).toBe(4);
  expect(element('[data-testid="task-manager-machine"]').textContent).toContain(strings.taskManager.machine.reading);
  answer(); await settle();
  expect(lines()).toBe(4);
  expect(element('[data-testid="task-manager-machine"]').textContent).toContain('C:');
  await unmount(mounted);
  mounted = mount(TaskManager, { target: document.body, props: { store } }); await settle();
  expect(element('[data-testid="task-manager-machine"]').textContent).toContain('C:');
  expect(document.querySelector('.overview')!.textContent).not.toContain(strings.resources.unknown);
});

test('a search with nothing running keeps saying nothing runs, and the chosen order stays for the session', async ({ store, client }) => {
  visibility();
  const snapshot = await client.call('resources.usage', {});
  const original = client.call.bind(client);
  let agents = snapshot.agents;
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'resources.usage' ? Promise.resolve({ ...snapshot, agents }) as ReturnType<typeof client.call> : original(method, params as never));
  agents = [];
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  const search = element('[data-testid="task-manager-search"]') as HTMLInputElement;
  search.value = 'alice'; search.dispatchEvent(new Event('input')); await settle();
  expect(element('[data-testid="task-manager-empty"]').textContent).toBe(strings.resources.empty);
  await click(element('[data-testid="task-manager-sort"]'));
  await click([...document.querySelectorAll<HTMLElement>('[role="menuitem"], [role="menuitemradio"]')].find(item => item.textContent?.includes(strings.taskManager.sort.cpu))!);
  expect(element('[data-testid="task-manager-sort"]').textContent).toContain(strings.taskManager.sort.cpu);
  await unmount(mounted);
  mounted = mount(TaskManager, { target: document.body, props: { store } });
  await settle();
  expect(element('[data-testid="task-manager-sort"]').textContent).toContain(strings.taskManager.sort.cpu);
  expect((element('[data-testid="task-manager-search"]') as HTMLInputElement).value).toBe('');
});
