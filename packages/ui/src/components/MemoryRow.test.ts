import type { MemoryEvent } from '@boite/contracts';
import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';
import { setLocaleSetting } from '../lib/i18n.svelte';
import MemoryCorner from './MemoryCorner.svelte';
import MemoryRow from './MemoryRow.svelte';
import MessageList from './MessageList.svelte';

let mounted: ReturnType<typeof mount> | undefined;
/** Several stopped processes sit behind the row's "i". */
function tipText(row: Element): string {
  row.querySelector<HTMLButtonElement>('[data-testid=memory-row-info]')!.click();
  flushSync();
  return document.querySelector('[data-testid=memory-row-info-text]')?.textContent ?? '';
}

afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; await setLocaleSetting('en'); document.body.innerHTML = ''; localStorage.clear(); });

test.each([['en', 'thread-quota'], ['en', 'budget'], ['en', 'machine'], ['fr', 'thread-quota'], ['fr', 'budget'], ['fr', 'machine']] as const)('renders a %s %s kill with its process, size and crossed limit', async (locale, reason) => {
  await setLocaleSetting(locale);
  mounted = mount(MemoryRow, { target: document.body, props: { event: { threadId: 't', kind: 'killed', reason, limitBytes: 9728 * 1048576, state: 'critical', exe: 'C:\\bin\\cargo.exe', bytes: 2147483648, at: 1 } } });
  flushSync();
  const row = document.querySelector('[data-testid=memory-row]')!;
  // What happened in plain words first, then the process, its size and the limit it crossed, on the card itself.
  expect(row.querySelector('.title')?.textContent).toBe(strings.resources.killTitle);
  expect(row.querySelector('.detail')?.textContent).toBe(`${locale === 'fr' ? 'cargo.exe, 2,0 Go' : 'cargo.exe, 2.0 GB'}. ${strings.resources.killReason[reason](locale === 'fr' ? '9,5 Go' : '9.5 GB')}`);
  expect(row.textContent).not.toContain('C:\\bin');
  expect(row.querySelector('[data-testid=memory-row-info]')).toBeNull();
});

test('unknown process and size are omitted', () => {
  mounted = mount(MemoryRow, { target: document.body, props: { event: { threadId: 't', kind: 'thread-cap', state: 'ok', at: 1 } } });
  flushSync();
  const row = document.querySelector('[data-testid=memory-row]')!;
  expect(row.querySelector('.detail')?.textContent).toBe(strings.resources.threadCap);
  expect(row.querySelector('.title')).toBeNull();
  expect(row.querySelector('[data-testid=memory-row-info]')).toBeNull();
});

test.each(['en', 'fr'] as const)('renders a %s throttling notice with its limit and no stopped process', async (locale) => {
  await setLocaleSetting(locale);
  mounted = mount(MemoryRow, { target: document.body, props: { event: { threadId: 't', kind: 'throttled', limitBytes: 5120 * 1048576, bytes: 6144 * 1048576, state: 'ok', at: 1 } } });
  flushSync();
  const row = document.querySelector('[data-testid=memory-row]')!;
  expect(row.getAttribute('data-kind')).toBe('throttled');
  expect(row.querySelector('.detail')?.textContent).toBe(strings.resources.throttled(locale === 'fr' ? '5,0 Go' : '5.0 GB'));
  expect(row.querySelector('.title')).toBeNull();
  expect(row.querySelector('[data-testid=memory-row-info]')).toBeNull();
});

test('a stop inside a message leaves the conversation for the notification corner', async () => {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const thread = store.openThread!;
    thread.memoryEvents = [{ threadId: thread.id, kind: 'killed', reason: 'machine', limitBytes: 3072 * 1048576, state: 'critical', exe: 'cargo.exe', at: 20 }];
    thread.messages = [{ id: 'interrupted', threadId: thread.id, turnId: 'turn', role: 'assistant', state: 'complete', createdAt: 10, parts: [
      { type: 'text', text: 'Before the interruption' },
      { type: 'tool', toolId: 'build', name: 'Bash', input: { command: 'cargo build' }, output: 'Stopped', status: 'error', startedAt: 15, finishedAt: 21 },
      { type: 'text', text: 'After the interruption' },
      { type: 'tool', toolId: 'retry', name: 'Bash', input: { command: 'cargo build -j 2' }, output: 'Done', status: 'done', startedAt: 30, finishedAt: 40 },
    ] }];
    mounted = mount(MessageList, { target: document.body, props: { store, threadId: thread.id, messages: thread.messages } });
    flushSync();
    const text = document.querySelector('[data-testid=timeline]')!.textContent!;
    expect(text).toContain('After the interruption');
    expect(text).not.toContain(strings.resources.killTitle);
    const corner = mount(MemoryCorner, { target: document.body, props: { store } });
    try {
      flushSync();
      // A stop the thread already had is history: the corner only carries one that lands while it is open.
      expect(document.querySelector('[data-testid=memory-corner]')).toBeNull();
      client.emitMemory({ ...thread.memoryEvents[0]!, at: Date.now() });
      flushSync();
      expect(document.querySelector('[data-testid=memory-corner] [data-testid=memory-row] .title')?.textContent).toBe(strings.resources.killTitle);
    } finally { await unmount(corner); }
  } finally { store.detach(); client.close(); }
});

test('live stops share one corner card, open the memory settings and stay dismissed after reopening', async () => {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const thread = store.openThread!;
    thread.memoryEvents = [];
    mounted = mount(MemoryCorner, { target: document.body, props: { store } });
    flushSync();
    expect(document.querySelector('[data-testid=memory-corner]')).toBeNull();
    const at = Date.now();
    for (const [index, exe] of ['cargo.exe', 'rustc.exe', 'node.exe'].entries()) client.emitMemory({ threadId: thread.id, kind: 'killed', reason: 'machine', limitBytes: 3072 * 1048576, bytes: 100 * 1048576, exe, state: 'critical', at: at + index * 3000 });
    flushSync();
    const row = () => document.querySelector('[data-testid=memory-corner] [data-testid=memory-row]');
    expect(document.querySelectorAll('[data-testid=memory-corner] [data-testid=memory-row]')).toHaveLength(1);
    expect(row()!.textContent).toContain(strings.resources.killCount(3));
    expect(row()!.textContent).not.toContain('rustc.exe');
    expect(row()!.querySelector('.detail')?.textContent).toBe(strings.resources.killReason.machine('3.0 GB'));
    expect(tipText(row()!)).toContain('cargo.exe (100 MB), rustc.exe (100 MB), node.exe (100 MB)');
    row()!.querySelector<HTMLButtonElement>('.configure')!.click();
    flushSync();
    expect(store.settingsTab).toBe('resources');
    expect(store.settingsSection?.id).toBe('limits');
    // Opening the settings answered the card: it does not come back with the thread.
    expect(row()).toBeNull();
    await store.open('t-trace'); flushSync();
    expect(row()).toBeNull();
    client.emitMemory({ threadId: thread.id, kind: 'budget', state: 'critical', at: at + 60_000 });
    flushSync();
    expect(row()).not.toBeNull();
    row()!.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    expect(row()).toBeNull();
  } finally { store.detach(); client.close(); }
});

test('a stop in a thread off screen, or on another page, still reaches the corner once and is put away', async () => {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const other = store.threads.find(thread => thread.id !== 't-trace')!;
    mounted = mount(MemoryCorner, { target: document.body, props: { store, chat: false } });
    flushSync();
    expect(document.querySelector('[data-testid=memory-corner]')).toBeNull();
    client.emitMemory({ threadId: other.id, kind: 'killed', reason: 'thread-quota', limitBytes: 4096 * 1048576, bytes: 5000 * 1048576, exe: '/usr/bin/cargo', state: 'ok', at: Date.now() });
    await vi.waitFor(() => expect(document.querySelector('[data-testid=memory-corner] .title')?.textContent).toBe(strings.resources.killTitle));
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    expect(document.querySelector('[data-testid=memory-corner]')).toBeNull();
    expect(store.memoryStop).toBeNull();
  } finally { store.detach(); client.close(); }
});

test.each([true, false])('the same program stopped again soon after a card is put away does not bring it back (chat %s)', async chat => {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    const threadId = chat ? store.openThread!.id : store.threads.find(thread => thread.id !== 't-trace')!.id;
    store.openThread!.memoryEvents = [];
    mounted = mount(MemoryCorner, { target: document.body, props: { store, chat } });
    flushSync();
    const at = Date.now();
    const stop = (exe: string, after: number) => {
      client.emitMemory({ threadId, kind: 'killed', reason: 'thread-quota', limitBytes: 256 * 1048576, bytes: 70 * 1048576, exe, state: 'critical', at: at + after });
      flushSync();
    };
    const corner = () => document.querySelector('[data-testid=memory-corner]');
    stop('chromium', 0);
    await vi.waitFor(() => expect(corner()).not.toBeNull());
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    stop('chromium', 3000);
    stop('chromium', 6000);
    await new Promise(resolve => setTimeout(resolve, 20)); flushSync();
    expect(corner()).toBeNull();
    // Another program, or the same one a minute after its last stop, is news again.
    stop('chromium', 66_000);
    await vi.waitFor(() => expect(corner()).not.toBeNull());
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    stop('cargo', 67_000);
    await vi.waitFor(() => expect(corner()).not.toBeNull());
  } finally { store.detach(); client.close(); }
});

/** A stop that lands in the open thread, with the corner following the page as App passes it. */
async function openThreadStop(events: MemoryEvent[] | undefined) {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  await store.connect(); await store.open('t-trace');
  store.openThread!.memoryEvents = events;
  mounted = mount(MemoryCorner, { target: document.body, props: { store, get chat() { return store.page === 'chat'; } } });
  flushSync();
  const stop = { threadId: store.openThread!.id, kind: 'killed', reason: 'thread-quota', limitBytes: 4096 * 1048576, bytes: 5000 * 1048576, exe: 'cargo', state: 'ok', at: Date.now() } as const;
  return { client, store, stop };
}
const cornerTitle = () => document.querySelector('[data-testid=memory-corner] .title')?.textContent;

test('a stop in the open thread stays on another page until it is put away', async () => {
  const { client, store, stop } = await openThreadStop([]);
  try {
    client.emitMemory(stop);
    flushSync();
    expect(cornerTitle()).toBe(strings.resources.killTitle);
    // Settings opened another way than the card's own button: the stop was not answered.
    store.showSettings('home');
    flushSync();
    expect(cornerTitle()).toBe(strings.resources.killTitle);
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    expect(cornerTitle()).toBeUndefined();
    expect(store.memoryStop).toBeNull();
    store.showChat(); flushSync();
    expect(cornerTitle()).toBeUndefined();
  } finally { store.detach(); client.close(); }
});

test('the machine card put away on another page keeps the thread card of a run of the same stops away', async () => {
  const { client, store, stop } = await openThreadStop([]);
  try {
    store.showSettings('home');
    client.emitMemory(stop);
    client.emitMemory({ ...stop, at: stop.at + 3000 });
    flushSync();
    // The machine's card carries the latest stop of the run; the thread's card is named by its first.
    expect(cornerTitle()).toBe(strings.resources.killTitle);
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    store.showChat(); flushSync();
    expect(cornerTitle()).toBeUndefined();
  } finally { store.detach(); client.close(); }
});

test('a stop in the open thread before its history lands still reaches the corner', async () => {
  // Opened from the list: the thread's stops are not known yet, so its history cannot tell this one.
  const { client, store, stop } = await openThreadStop(undefined);
  try {
    client.emitMemory(stop);
    flushSync();
    expect(cornerTitle()).toBe(strings.resources.killTitle);
    document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!.click();
    flushSync();
    expect(cornerTitle()).toBeUndefined();
  } finally { store.detach(); client.close(); }
});

test('neither a stop the thread had nor a live one becomes a row of the timeline', async () => {
  const client = new FakeClient({ delayMs: 0 }); const store = new Store(); store.attach(client);
  try {
    await store.connect(); await store.open('t-trace');
    expect(store.openThread!.memoryEvents?.length).toBeGreaterThan(0);
    mounted = mount(MessageList, { target: document.body, props: { store, threadId: 't-trace', messages: store.openThread!.messages } });
    flushSync();
    const rows = () => document.querySelectorAll('[data-testid=timeline] [data-testid=memory-row]');
    expect(rows()).toHaveLength(0);
    client.emitMemory({ threadId: 't-trace', kind: 'budget', state: 'critical', at: Date.now() });
    client.emitMemory({ threadId: 't-trace', kind: 'killed', reason: 'machine', limitBytes: 3277 * 1048576, exe: 'link.exe', state: 'critical', at: Date.now() + 1 });
    flushSync();
    expect(rows()).toHaveLength(0);
    expect(document.querySelectorAll('[data-testid=timeline] [data-testid=message]').length).toBeGreaterThan(0);
  } finally { store.detach(); client.close(); }
});

test('a floating memory card goes on Escape from one of its buttons', () => {
  const ondismiss = vi.fn();
  mounted = mount(MemoryRow, { target: document.body, props: { event: { threadId: 't', kind: 'killed', reason: 'machine', limitBytes: 1048576, state: 'critical', at: 1 }, ondismiss, onconfigure: () => {} } });
  flushSync();
  const configure = document.querySelector<HTMLButtonElement>('[data-testid=memory-row] .configure')!;
  configure.focus();
  configure.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  expect(ondismiss).toHaveBeenCalledTimes(1);
});

test('the card\'s X is a close button in French too', async () => {
  await setLocaleSetting('fr');
  mounted = mount(MemoryRow, { target: document.body, props: { event: { threadId: 't', kind: 'killed', reason: 'machine', limitBytes: 1048576, state: 'critical', at: 1 }, ondismiss: () => {} } });
  flushSync();
  const close = document.querySelector<HTMLButtonElement>('[data-testid=memory-row-dismiss]')!;
  expect([close.title, close.getAttribute('aria-label')]).toEqual(['Fermer', 'Fermer']);
});
