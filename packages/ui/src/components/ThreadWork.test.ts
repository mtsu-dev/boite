import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { setExperiment } from '../lib/experiments';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { strings } from '../lib/strings';
import ThreadHeader from './ThreadHeader.svelte';
import ThreadCard from './ThreadCard.svelte';
import MobileThreadRow from './MobileThreadRow.svelte';

const mounted: ReturnType<typeof mount>[] = [];
const clients: FakeClient[] = [];
const stores: Store[] = [];
const button = () => document.querySelector<HTMLButtonElement>('[data-testid=thread-work]')!;
const details = () => document.querySelector<HTMLElement>('[data-testid=work-details]')!;

async function start(enabled = true) {
  setExperiment('work-details', enabled);
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  clients.push(client);
  stores.push(store);
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const now = Date.now();
  const thread = store.openThread!;
  const turnId = thread.turns.at(-1)!.id;
  store.openThread = {
    ...thread, load: { processes: 2, memoryBytes: 4194304, cpuPercent: 17 }, status: 'running', runningSince: now - 65_000,
    progress: { turnId, at: now, since: now - 4000, phase: 'tool', detail: 'bun test <img src=x>' },
    activity: { goal: null, loop: null, tasks: [{ id: 'step', status: 'in_progress', text: 'Verify the report' }] },
    messages: [
      { id: 'old', threadId: thread.id, turnId: 'old', role: 'assistant', createdAt: now - 80_000, state: 'complete',
        parts: [{ type: 'file', name: 'old.txt', data: '', mimeType: 'text/plain' }] },
      { id: 'now', threadId: thread.id, turnId, role: 'assistant', createdAt: now, state: 'streaming', parts: [
        { type: 'tool', name: 'Bash', toolId: 'call', input: { command: 'bun test' }, output: '12 passed', status: 'done', startedAt: now - 4000, finishedAt: now },
        { type: 'file', name: 'report.txt', data: 'YQ==', mimeType: 'text/plain' }
      ] }
    ]
  };
  return store;
}

afterEach(async () => {
  for (const component of mounted.splice(0)) await unmount(component);
  for (const store of stores.splice(0)) store.detach();
  for (const client of clients.splice(0)) client.close();
  document.body.innerHTML = '';
  setExperiment('work-details', false);
  localStorage.clear();
  vi.restoreAllMocks();
});

test('the switch hides all three entry points and releases an open trace without a reload', async () => {
  const store = await start(false);
  const props = { thread: store.openThread!, project: undefined, machine: { id: 'local', label: 'Local', store }, now: Date.now() };
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  mounted.push(mount(ThreadCard, { target: document.body, props }));
  mounted.push(mount(MobileThreadRow, { target: document.body, props: { ...props, items: [], onopen() {}, onaction() {} } }));
  flushSync();
  expect(button()).toBeNull();
  expect(document.querySelector('.work-slot, .with-work')).toBeNull();
  setExperiment('work-details', true);
  await vi.waitFor(() => expect(document.querySelectorAll('[data-testid=thread-work]')).toHaveLength(3));
  button().click();
  // The panel is built the first time it opens, which a busy machine takes more than a second for.
  await vi.waitFor(() => expect(store.traceWatched).toBe(true), { timeout: 10_000 });
  setExperiment('work-details', false);
  flushSync();
  expect(button()).toBeNull();
  expect(document.querySelector('.work-slot, .with-work')).toBeNull();
  expect(details()).toBeNull();
  expect(store.traceWatched).toBe(false);
});

test('preview is local and escaped, details stay live and open the current log and results', async () => {
  const store = await start();
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  const read = vi.spyOn(store.client!, 'call');
  button().dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  flushSync();
  const preview = document.getElementById(button().getAttribute('aria-describedby')!)!;
  expect(preview.textContent).toContain('Turn total');
  expect(preview.textContent).toContain('This step');
  expect(preview.textContent).toContain('Last change');
  expect(preview.textContent).toContain('Next: tool result');
  expect(preview.textContent).toContain('bun test <img src=x>');
  expect(preview.querySelector('img')).toBeNull();
  expect(preview.textContent).toMatch(/1m 0[45]s/);
  expect(preview.querySelector('[data-testid=work-load]')?.textContent).toContain('17%');
  expect(read).not.toHaveBeenCalled();
  button().click();
  flushSync();
  button().dispatchEvent(new PointerEvent('pointerleave', { pointerType: 'mouse' }));
  await vi.waitFor(() => expect(details()?.textContent).toContain('report.txt'));
  expect(details().querySelector('[data-testid=work-load]')?.textContent).toMatch(/4(\.0)? M/);
  expect(details().textContent).not.toContain('old.txt');
  expect(details().querySelector('[data-testid=work-trace] .time')?.textContent).toBe('2 active');
  expect(details().textContent).toContain('Verify the report');
  expect(details().querySelector('[data-testid=tool-elapsed]')?.textContent).toBe('4s');
  details().querySelector<HTMLButtonElement>('[data-testid=tool-toggle]')!.click();
  flushSync();
  expect(details().textContent).toContain('12 passed');
  store.openThread!.progress = { ...store.openThread!.progress!, phase: 'waiting', detail: null };
  flushSync();
  expect(details().textContent).toContain('Waiting for the model');
  store.openThread!.progress!.detail = 'Model queue';
  flushSync();
  expect(details().textContent).toContain('Model queue');
  store.openThread!.status = 'idle';
  store.openThread!.progress = null;
  flushSync();
  expect(details().textContent).not.toContain('Waiting for the model');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  flushSync();
  await vi.waitFor(() => expect(details()).toBeNull());
  expect(button()).toBeNull();
});

test.each(['desktop', 'phone'])('%s list resolves the owning machine even with matching thread ids', async (surface) => {
  const other = await start();
  const store = await start();
  other.openThread!.progress!.detail = 'unrelated work';
  const thread = store.openThread!;
  const select = vi.spyOn(workspace, 'select').mockResolvedValue(undefined);
  const props = { thread, project: undefined, machine: { id: 'second', label: 'Second', store }, now: Date.now() };
  mounted.push(surface === 'desktop' ? mount(ThreadCard, { target: document.body, props }) :
    mount(MobileThreadRow, { target: document.body, props: { ...props, items: [], onopen: () => workspace.select(store, thread.id), onaction() {} } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().focus();
  flushSync();
  const preview = document.getElementById(button().getAttribute('aria-describedby')!)!;
  expect(preview.textContent).toContain('Turn total');
  expect(preview.textContent).toContain('This step');
  expect(preview.textContent).toContain('Last change');
  expect(preview.textContent).toContain('Next: tool result');
  expect(preview.textContent).toContain('bun test');
  expect(preview.textContent).not.toContain('unrelated work');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  flushSync();
  expect(button().hasAttribute('aria-describedby')).toBe(false);

  mounted.push(mount(ThreadHeader, { target: document.body, props: { store: other } }));
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().click();
  await vi.waitFor(() => expect(details()?.textContent).toContain('bun test'));
  expect(select.mock.calls[0]?.[0]).toBe(store);
  expect(select.mock.calls[0]?.[1]).toBe(thread.id);
  expect(document.querySelectorAll('[data-testid=work-details]')).toHaveLength(1);
  expect(other.traceWatched).toBe(false);
});

test('only an open owner view follows process starts and exits, alongside the Trace panel', async () => {
  const store = await start();
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  expect(store.traceWatched).toBe(false);
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().click();
  await vi.waitFor(() => expect(details()?.querySelector('[data-testid=work-trace]')).toBeTruthy());
  const record = {
    pid: 702, parentPid: null, threadId: 't-trace', exe: '/bin/check-layout', commandLine: null,
    startedAt: Date.now() - 2300, exitedAt: null, exitCode: null, cpuMs: null, peakMemoryBytes: null, ioBytes: null
  };
  clients[0]!.traceProcess(record);
  flushSync();
  expect(details().textContent).toContain('check-layout');
  clients[0]!.traceProcess({ ...record, exitedAt: Date.now(), exitCode: 0 });
  flushSync();
  expect(details().textContent).not.toContain('check-layout');
  const trace = await import('./TraceSurface.svelte');
  mounted.push(mount(trace.default, { target: document.body, props: { store } }));
  flushSync();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  await vi.waitFor(() => expect(details()).toBeNull());
  expect(store.traceWatched).toBe(true);
  await unmount(mounted.pop()!);
  expect(store.traceWatched).toBe(false);
});

test('a paired reader still gets the log without requesting a process trace', async () => {
  const store = await start();
  vi.spyOn(store, 'owner', 'get').mockReturnValue(false);
  const call = vi.spyOn(store.client!, 'call');
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().click();
  await vi.waitFor(() => expect(details()?.textContent).toContain('report.txt'));
  expect(details().querySelector('[data-testid=work-trace]')).toBeNull();
  expect(call.mock.calls.some(([method]) => method === 'trace.get')).toBe(false);
  expect(store.traceWatched).toBe(false);
});

test('waiting on subagents adds up their time, here and on another machine, not the oldest clock', async () => {
  const store = await start();
  const now = Date.now();
  const parent = { ...store.openThread!, status: 'idle' as const, progress: null, runningSince: null, openQuestions: 0, backgroundWait: null, backgroundWork: null, pullRequestWatches: [],
    remoteSubagents: { count: 1, since: now - 120_000, asking: 0, blocked: 0, timed: 1, startSum: now - 120_000 } };
  store.openThread = parent;
  store.threads = [...store.threads.filter(row => row.id !== parent.id), parent,
    ...[60_000, 180_000].map((ago, i) => ({ ...parent, id: `child-${i}`, parentThreadId: parent.id, remoteSubagents: null, status: 'running' as const, runningSince: now - ago }))];
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  flushSync();
  const tip = document.querySelector('[role=tooltip]')!;
  expect(tip.textContent).toContain(strings.app.rail.subagentsMany.replace('{count}', '3'));
  // 1 + 3 + 2 minutes, where the oldest alone said 3.
  expect(tip.querySelector('.time')?.textContent).toMatch(/^6m 0\ds in total$/);
  // An older remote core sends no sum: the oldest clock again rather than a total without it.
  store.threads = store.threads.map(row => row.id === parent.id ? { ...row, remoteSubagents: { count: 1, since: now - 240_000, asking: 0 } } : row);
  flushSync();
  await vi.waitFor(() => expect(tip.querySelector('.time')?.textContent).toMatch(/^4m 0\ds$/));
});

test('a later turn needs its own hover or focus', async () => {
  const store = await start();
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  flushSync();
  expect(button().hasAttribute('aria-describedby')).toBe(true);
  store.openThread!.status = 'idle';
  store.openThread!.progress = null;
  flushSync();
  expect(button()).toBeNull();
  store.openThread!.status = 'running';
  flushSync();
  expect(button().hasAttribute('aria-describedby')).toBe(false);
});

test.each([5, 6])('incoming calls keep the open log and its keyboard focus with %i calls', async initial => {
  const store = await start();
  const msg = store.openThread!.messages.at(-1)!;
  const call = msg.parts[0]!;
  if (call.type !== 'tool') throw new Error('expected a tool');
  const append = (i: number) => msg.parts.push({ ...call, toolId: 'call' + i, output: 'result ' + i });
  for (let i = 1; i < initial; i++) append(i);
  mounted.push(mount(ThreadHeader, { target: document.body, props: { store } }));
  flushSync();
  await vi.waitFor(() => expect(button()).toBeTruthy());
  button().click();
  await vi.waitFor(() => expect(details()?.querySelectorAll('[data-testid=tool-toggle]')).toHaveLength(initial));
  const oldest = details().querySelectorAll<HTMLButtonElement>('[data-testid=tool-toggle]')[initial - 1]!;
  oldest.focus();
  oldest.click();
  flushSync();
  expect(details().textContent).toContain('12 passed');
  for (let i = initial; i < 7; i++) append(i);
  flushSync();
  expect(details().textContent).toContain('12 passed');
  expect(document.activeElement).toBe(oldest);
});
