import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';
import { bytes, count } from '../lib/format';
import ResourcesPage from './ResourcesPage.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  store?.detach(); client?.close();
  document.body.innerHTML = ''; localStorage.clear();
});

async function setup() {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client);
  await store.connect();
  await store.refreshResources();
  mounted = mount(ResourcesPage, { target: document.body, props: { store } });
  await settle();
}

test('shows resolved automatic limits, live totals and largest conversations first', async () => {
  await setup();
  expect(document.querySelector('[data-testid=memory-budget-resolved]')?.textContent).toBe(strings.resources.resolved(count(19660)));
  expect(document.querySelector('[data-testid=memory-cap-auto]')?.textContent).toBe(strings.resources.auto(count(9830)));
  expect(document.querySelector('[data-testid=memory-reserve-auto]')?.textContent).toBe(strings.resources.auto(count(3277)));
  const reading = document.querySelector('[data-testid=memory-status]')!.textContent;
  expect(reading).toContain(`${bytes(store.memory!.agentBytes)} / ${bytes(19660 * 1048576)}`);
  expect(reading).toContain(`${bytes(16384 * 1048576)} / ${bytes(3276.8 * 1048576)}`);
  expect(reading).toContain(strings.resources.states.ok);
  const rows = [...document.querySelectorAll<HTMLElement>('[data-testid=resource-row]')].map(row => row.dataset.threadId);
  expect(rows.length).toBeGreaterThan(0);
  expect(rows).toEqual([...store.resources].sort((a, b) => b.load.memoryBytes - a.load.memoryBytes).map(row => row.threadId));
  const entry = store.resources[0]!;
  store.resources = [
    { ...entry, threadId: 'small', load: { ...entry.load, memoryBytes: 100, cpuPercent: 90 } },
    { ...entry, threadId: 'large', load: { ...entry.load, memoryBytes: 900, cpuPercent: 10 } },
  ];
  flushSync();
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=resource-row]')].map(row => row.dataset.threadId)).toEqual(['large', 'small']);
});

test('the page takes the room of its figures before the machine has read them, and shows none it has not', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client);
  await store.connect();
  const call = client.call.bind(client);
  let answer = () => {};
  const read = new Promise<void>(resolve => { answer = resolve; });
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method.startsWith('resources.')) await read;
    return call(method as never, params as never);
  }) as typeof client.call);
  mounted = mount(ResourcesPage, { target: document.body, props: { store } });
  const refreshed = store.refreshResources();
  await settle();
  const limits = document.querySelector('#settings-limits')!, status = document.querySelector('[data-testid=memory-status]')!;
  // The lines and blocks that stand, by name: a row that came with the answer would push all that is under it.
  const standing = () => [...limits.querySelectorAll<HTMLElement>('[data-testid], .key, .gb')].map(node => node.dataset.testid ?? node.className).concat([...status.querySelectorAll('dt')].map(node => node.textContent!));
  const before = standing();
  expect(before).toEqual(expect.arrayContaining(['memory-bar', 'memory-budget-gb', 'memory-budget-resolved', 'memory-cap-auto', 'memory-reserve-auto']));
  expect(limits.classList.contains('unread')).toBe(true);
  expect(limits.querySelector('[data-testid=memory-budget-resolved]')!.textContent!.trim()).toBe('');
  expect([...status.querySelectorAll('dd')].map(node => node.textContent)).toEqual(Array(3).fill(strings.resources.unknown));
  answer();
  await refreshed; await settle();
  expect(standing()).toEqual(before);
  expect(limits.classList.contains('unread')).toBe(false);
  expect(status.textContent).toContain(strings.resources.states.ok);
});

test('saves a percentage by itself and can return the quota and reserve to auto', async () => {
  await setup();
  const field = document.querySelector<HTMLInputElement>('[data-testid=memory-budget]')!;
  expect([field.min, field.max, field.step, field.value]).toEqual(['10', '90', '1', '60']);
  const save = vi.spyOn(store, 'saveSettings');
  function input(name: string, value: number) {
    const field = document.querySelector<HTMLInputElement>(`[data-testid=memory-${name}]`)!;
    field.value = String(value); field.dispatchEvent(new Event('input', { bubbles: true }));
  }
  input('budget', 25); input('cap', 4096); input('reserve', 3072);
  // Leaving the last field saves the card: there is no Save button.
  document.querySelector('[data-testid=memory-reserve]')!.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(save).toHaveBeenLastCalledWith({ agentCpuCapPercent: 75, agentMemoryBudgetPercent: 25, threadMemoryCapMb: 4096, memoryReserveMb: 3072 });
  expect(await client.call('settings.get', {})).toMatchObject({ agentMemoryBudgetPercent: 25, threadMemoryCapMb: 4096, memoryReserveMb: 3072 });
  expect(document.querySelector('[data-testid=memory-budget-resolved]')?.textContent).toBe(strings.resources.resolved(count(8192)));
  input('budget', 60); input('cap', 0); input('reserve', 0);
  // Leaving the last field saves the card: there is no Save button.
  document.querySelector('[data-testid=memory-reserve]')!.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(store.memory!.limits).toEqual({ budgetMb: 19660, threadMemoryCapMb: 9830, memoryReserveMb: 3276.8 });
  expect(document.querySelector('[data-testid=memory-cap-auto]')?.textContent).toBe(strings.resources.auto(count(9830)));
});

test('a field left out of its range says so under itself, goes back to the saved value, and the others keep saving', async () => {
  await setup();
  const save = vi.spyOn(store, 'saveSettings');
  const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-testid=${name}]`)!;
  function input(name: string, value: string) {
    field(name).value = value; field(name).dispatchEvent(new Event('input', { bubbles: true }));
  }
  input('memory-reserve', '20');
  await settle();
  expect(document.querySelector('[data-testid=limit-error-reserve]')?.textContent).toBe(strings.settings.reserveRange.replace('{min}', '256').replace('{max}', '1048576'));
  field('memory-reserve').dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field('memory-reserve').value).toBe('0');
  expect(document.querySelector('[data-testid=limit-error-reserve]')?.textContent).toContain('20 was refused: the field is back on 0.');
  // No raw core refusal: what reached the core was the saved reserve.
  expect(save).not.toHaveBeenCalledWith(expect.objectContaining({ memoryReserveMb: 20 }));
  input('memory-budget', '101');
  field('memory-budget').dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(field('memory-budget').value).toBe('60');
  expect(document.querySelector('[data-testid=limit-error-budget]')?.textContent).toContain('101 was refused');
  input('memory-cap', '4096');
  field('memory-cap').dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(save).toHaveBeenLastCalledWith({ agentCpuCapPercent: 75, agentMemoryBudgetPercent: 60, threadMemoryCapMb: 4096, memoryReserveMb: 0 });
  input('memory-cap', '999999999999');
  await settle();
  expect(document.querySelector('[data-testid=limit-error-cap]')?.textContent).toBe('A whole number from 0 to 1048576.');
});

test('each memory field reads in gigabytes as it is typed, and one bar shows the agents\' ceiling apart from the reserve kept free', async () => {
  await setup();
  const text = (id: string) => document.querySelector(`[data-testid=${id}]`)?.textContent?.trim();
  const width = (id: string) => document.querySelector<HTMLElement>(`[data-testid=${id}]`)!.style;
  // A 32 GB machine at 60 %: the auto values the core resolves to the megabyte, in gigabytes beside their fields.
  expect([text('memory-budget-gb'), text('memory-cap-gb'), text('memory-reserve-gb')]).toEqual(['19.2 GB', '9.6 GB', '3.2 GB']);
  expect(document.querySelector('[data-testid=memory-budget-gb]')!.parentElement!.contains(document.querySelector('[data-testid=memory-budget]'))).toBe(true);
  // The ceiling grows from the bar's start, the reserve from its end, the conversation's limit a mark inside the ceiling.
  expect(width('memory-bar-budget').width).toBe('60%');
  expect(width('memory-bar-reserve').width).toBe('10%');
  expect(width('memory-bar-cap').left).toBe('30%');
  const legend = document.querySelector('[data-testid=memory-bar]')!.textContent!.replace(/\s+/g, ' ');
  expect(legend).toContain('Agent ceiling 19.2 GB');
  expect(legend).toContain('Kept free 3.2 GB');
  expect(legend).toContain('Memory of this machine: 32.0 GB');

  // Typing moves the figures at once; the limits stay what they were until the field's own save.
  const save = vi.spyOn(store, 'saveSettings');
  const field = document.querySelector<HTMLInputElement>('[data-testid=memory-cap]')!;
  field.value = '4096';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(text('memory-cap-gb')).toBe('4.0 GB');
  expect(width('memory-bar-cap').left).toBe('12.5%');
  const reserve = document.querySelector<HTMLInputElement>('[data-testid=memory-reserve]')!;
  reserve.value = '512';
  reserve.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(text('memory-reserve-gb')).toBe('0.5 GB');
  const bar = document.querySelector('[data-testid=memory-bar]')!;
  expect(bar.textContent).toContain('Kept free 0.5 GB');
  expect(bar.querySelector('[role=img]')!.getAttribute('aria-label')).toContain('Kept free 0.5 GB');
  reserve.value = '1';
  reserve.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(text('memory-reserve-gb')).toBe('<0.1 GB');
  expect(save).not.toHaveBeenCalled();
  expect(store.memory!.limits.threadMemoryCapMb).toBe(9830);

  // Protection off: no figure claims a limit that is not there.
  document.querySelector<HTMLInputElement>('[data-testid=setting-memory-protection]')!.click();
  await settle();
  expect(document.querySelector('[data-testid=memory-bar]')).toBeNull();
  expect(document.querySelector('[data-testid=memory-budget-gb]')).toBeNull();
});

test('memory protection toggles immediately, keeps configured values and explains auto sizing', async () => {
  await setup();
  const toggle = document.querySelector<HTMLInputElement>('[data-testid=setting-memory-protection]')!;
  expect(toggle.checked).toBe(true);
  // The explanation sits behind the switch's "i", and a field left at 0 shows what it resolved to.
  expect(toggle.closest('label')!.querySelector('[data-testid=info-tip]')!.getAttribute('aria-label')).toContain(strings.settings.memoryProtection);
  expect(document.querySelector('[data-testid=memory-cap-auto]')?.textContent).toBe(strings.resources.auto(count(9830)));
  await store.saveSettings({ threadMemoryCapMb: 4096, memoryReserveMb: 512 });
  const budget = document.querySelector<HTMLInputElement>('[data-testid=memory-budget]')!;
  budget.value = '5'; budget.dispatchEvent(new Event('input', { bubbles: true }));
  toggle.click(); await settle();
  const cpu = document.querySelector<HTMLInputElement>('input[type=number]')!;
  cpu.value = '50'; cpu.dispatchEvent(new Event('input', { bubbles: true }));
  const save = vi.spyOn(store, 'saveSettings');
  document.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await settle();
  expect(save).toHaveBeenLastCalledWith({ agentCpuCapPercent: 50 });
  expect(await client.call('settings.get', {})).toMatchObject({ memoryProtection: false, agentCpuCapPercent: 50, agentMemoryBudgetPercent: 60, threadMemoryCapMb: 4096, memoryReserveMb: 512 });
  expect(store.memory!.limits).toEqual({ budgetMb: 0, threadMemoryCapMb: 0, memoryReserveMb: 0 });
  expect(document.querySelector<HTMLInputElement>('[data-testid=memory-cap]')!.disabled).toBe(true);
  expect(document.querySelector('[data-testid=memory-status]')!.textContent).toContain(strings.resources.protectionOff);
  toggle.click(); await settle();
  expect(await client.call('settings.get', {})).toMatchObject({ memoryProtection: true, threadMemoryCapMb: 4096, memoryReserveMb: 512 });
  expect(store.memory!.limits.threadMemoryCapMb).toBe(4096);
  expect(document.querySelector<HTMLInputElement>('[data-testid=memory-cap]')!.disabled).toBe(false);
});

test('a refused memory-protection save restores the switch in either direction', async () => {
  await setup();
  const toggle = document.querySelector<HTMLInputElement>('[data-testid=setting-memory-protection]')!;
  const save = vi.spyOn(store, 'saveSettings');
  save.mockResolvedValueOnce(false);
  toggle.click(); await settle();
  expect(store.settings!.memoryProtection).toBe(true);
  expect(toggle.checked).toBe(true);
  toggle.click(); await settle();
  expect(toggle.checked).toBe(false);
  save.mockResolvedValueOnce(false);
  toggle.click(); await settle();
  expect(store.settings!.memoryProtection).toBe(false);
  expect(toggle.checked).toBe(false);
});

test('the per-conversation cap shows the automatic value inside the field, says when the budget caps it, and names the last stop it caused', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client);
  await store.connect(); await store.open('t-trace');
  store.openThread!.memoryEvents = [{ threadId: store.openThread!.id, kind: 'killed', reason: 'thread-quota', limitBytes: 256 * 1048576, exe: '/opt/chromium/chromium', bytes: 43 * 1048576, state: 'ok', at: 1 }];
  await store.refreshResources();
  mounted = mount(ResourcesPage, { target: document.body, props: { store } });
  await settle();
  const cap = document.querySelector<HTMLInputElement>('[data-testid=memory-cap]')!;
  // 0 means automatic: the field shows what that is, not a 0 that reads as no limit.
  expect(cap.value).toBe('');
  expect(cap.placeholder).toBe(strings.resources.auto(count(9830)));
  expect(document.querySelector('[data-testid=memory-last-stop]')?.textContent)
    .toBe(strings.resources.lastStop(`chromium, ${bytes(43 * 1048576)}`, strings.resources.killReason['thread-quota'](bytes(256 * 1048576))));
  cap.value = '30000'; cap.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  expect(document.querySelector('[data-testid=memory-cap-capped]')?.textContent).toBe(strings.resources.capped(count(19660)));
  cap.value = ''; cap.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  expect(document.querySelector('[data-testid=memory-cap-capped]')).toBeNull();
  expect(document.querySelector('[data-testid=memory-cap-auto]')?.textContent).toBe(strings.resources.auto(count(9830)));
});

test('MB lines follow the saved value, a reserve above the free memory is flagged, and labels drop what no longer applies', async () => {
  await setup();
  const field = (name: string) => document.querySelector<HTMLInputElement>(`[data-testid=${name}]`)!;
  const line = (name: string) => document.querySelector(`[data-testid=${name}]`)?.textContent ?? null;
  // Grouped digits, the way the language writes them.
  expect(line('memory-budget-resolved')).toBe(`${count(19660)} MB`);
  // While the field holds an unsaved value, no line speaks for the old one.
  field('memory-budget').value = '80'; field('memory-budget').dispatchEvent(new Event('input', { bubbles: true }));
  field('memory-reserve').value = '100000'; field('memory-reserve').dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  expect(line('memory-budget-resolved')).toBeNull();
  expect(line('memory-cap-auto')).toBeNull();
  expect(line('memory-reserve-auto')).toBeNull();
  expect(line('memory-reserve-above')).toBe(strings.resources.reserveAbove(bytes(store.memory!.availableBytes!)));
  field('memory-reserve').dispatchEvent(new Event('change', { bubbles: true }));
  await settle(); await store.refreshMemory(); await settle();
  expect(line('memory-budget-resolved')).toBe(strings.resources.resolved(count(26214)));
  expect(document.querySelector('[data-testid=memory-status]')!.textContent).toContain(strings.resources.states.critical);
  document.querySelector<HTMLInputElement>('[data-testid=setting-memory-protection]')!.click(); await settle();
  const status = document.querySelector('[data-testid=memory-status]')!.textContent!;
  expect(status).toContain(strings.resources.agentsOnly);
  expect(status).not.toContain(strings.resources.agents);
  expect(status).not.toContain(strings.resources.available);
  // The live dot says what it is.
  const dot = document.querySelector('.live-dot')!;
  expect(dot.getAttribute('aria-label')).toBe(strings.taskManager.live);
  expect(dot.getAttribute('title')).toBe(strings.taskManager.live);
});

test('a typed limit is sent when the window hides, before the typing pause ends', async () => {
  await setup();
  const save = vi.spyOn(store, 'saveSettings');
  const field = document.querySelector<HTMLInputElement>('[data-testid=memory-budget]')!;
  field.value = '70'; field.dispatchEvent(new Event('input', { bubbles: true }));
  window.dispatchEvent(new Event('pagehide'));
  await settle();
  expect(save).toHaveBeenLastCalledWith(expect.objectContaining({ agentMemoryBudgetPercent: 70 }));
});

test('letters typed in the conversation cap save nothing during the pause, never Auto', async () => {
  await setup();
  const field = document.querySelector<HTMLInputElement>('[data-testid=memory-cap]')!;
  field.value = '4096';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
  expect(store!.settings?.threadMemoryCapMb).toBe(4096);
  const save = vi.spyOn(store!, 'saveSettings');
  // A number field holding `12e` reads empty, with the browser's flag for input it cannot read.
  Object.defineProperty(field, 'validity', { value: { badInput: true }, configurable: true });
  field.value = '';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  await new Promise(resolve => setTimeout(resolve, 1000));
  await settle();
  expect(save.mock.calls.some(([patch]) => 'threadMemoryCapMb' in patch)).toBe(false);
  expect(store!.settings?.threadMemoryCapMb).toBe(4096);
});
