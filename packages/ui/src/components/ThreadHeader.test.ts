import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { DEFAULT_DELEGATION_CONFIG, defaultCoordinationConfig, type AgentLetter } from '@boite/contracts';
import { coordinationRequest } from '../lib/coordination-request.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import ThreadCard from './ThreadCard.svelte';
import ThreadHeader from './ThreadHeader.svelte';
import { strings } from '../lib/strings';
import { panelSwitch } from '../lib/panel-switch.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import { PULL_REQUEST_POLL_MS } from '../lib/pull-request';
import { Files } from '@lucide/svelte';
import PanelSwitcher from './PanelSwitcher.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  store?.detach(); client?.close();
  window.dispatchEvent(new Event('pagehide'));
  vi.restoreAllMocks(); document.body.innerHTML = ''; localStorage.clear();
});

async function renameOpen(text: string): Promise<HTMLInputElement> {
  document.querySelector<HTMLButtonElement>('[data-testid=thread-title]')!.click();
  flushSync();
  const input = document.querySelector<HTMLInputElement>('[data-testid=thread-rename-input]')!;
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  return input;
}

async function start(): Promise<ReturnType<typeof vi.spyOn>> {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  await settle();
  return vi.spyOn(store, 'rename').mockResolvedValue();
}

test('the rename field takes the keyboard as it opens, so keys typed right after the click land in it', async () => {
  await start();
  const frame = vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 0);
  document.querySelector<HTMLButtonElement>('[data-testid=thread-title]')!.click();
  flushSync();
  const input = document.querySelector<HTMLInputElement>('[data-testid=thread-rename-input]')!;
  // No frame has run: a slow one must not leave the first keys to the page.
  expect(document.activeElement).toBe(input);
  expect([input.selectionStart, input.selectionEnd]).toEqual([0, input.value.length]);
  frame.mockRestore();
});

test('the open thread names the work it is waiting on and shows when the wait began', async () => {
  await start();
  const since = Date.now() - 60_000;
  store.openThread = { ...store.openThread!, status: 'idle', backgroundWait: { state: 'waiting', for: 'release build', since, until: null } };
  await settle();
  const wait = document.querySelector('[data-testid=thread-header] [data-testid=thread-wait]');
  expect(wait?.textContent).toContain('Waiting on release build');
  expect(wait?.querySelector('[data-testid=agent-elapsed]')?.textContent).toMatch(/^1m \d\ds$/);
  store.openThread = { ...store.openThread!, backgroundWait: null };
  await settle();
  expect(document.querySelector('[data-testid=thread-header] [data-testid=thread-wait]')).toBeNull();
});

test('an idle parent shows its active children until they finish, and a child question takes priority', async () => {
  await start();
  const parent = { ...store.openThread!, status: 'idle' as const, openQuestions: 0, backgroundWait: null, backgroundWork: null, pullRequestWatches: [] };
  store.openThread = parent;
  const before = store.threads;
  const children = ['one', 'two'].map(id => ({ ...parent, id, parentThreadId: parent.id, status: 'running' as const, runningSince: Date.now() - 60_000 }));
  const wait = () => document.querySelector('[data-testid=thread-header] [data-testid=thread-wait]');
  store.threads = [...before, ...children];
  await settle();
  expect(wait()?.textContent).toContain(strings.app.rail.subagentsMany.replace('{count}', '2'));
  expect(wait()?.querySelector('[data-testid=agent-elapsed]')?.textContent).toMatch(/^1m \d\ds$/);
  store.threads = [...before, children[0]!, { ...children[1]!, status: 'waiting' }];
  await settle();
  expect(wait()?.textContent?.trim()).toBe(strings.sidebar.state.waiting);
  store.threads = before;
  await settle();
  expect(wait()).toBeNull();
});

test('a paused pull request watch shows its reason and next read instead of its last CI result', async () => {
  await start();
  const since = Date.now() - 600_000;
  const watch = {
    url: 'https://github.com/example/repo/pull/12', repository: 'example/repo', number: 12, since,
    seen: { checkedAt: since, head: 'abc', base: 'main', checks: { total: 2, running: 2, failed: 0 }, conflicting: false }, paused: null,
  };
  const thread = { ...store.openThread!, status: 'idle' as const, backgroundWait: null, backgroundWork: null };
  store.openThread = { ...thread, pullRequestWatches: [watch] };
  await settle();
  const wait = () => document.querySelector('[data-testid=thread-header] [data-testid=thread-wait]');
  expect(wait()?.textContent).toContain('CI running #12');
  expect(wait()?.getAttribute('title')).toContain('Last checked');
  expect(wait()?.getAttribute('title')).toContain('Next: check result');
  const paused = { ...watch, paused: { reason: 'rate-limit' as const, until: Date.now() + 60_000, message: 'rate limit' } };
  store.openThread = { ...thread, pullRequestWatches: [paused] };
  await settle();
  expect(wait()?.textContent).toMatch(/GitHub rate limit · retry .+/);
  expect(wait()?.querySelector('[data-testid=agent-elapsed]')).toBeNull();

  const active = { ...watch, url: 'https://github.com/example/repo/pull/34', number: 34, since: Date.now() - 120_000 };
  store.openThread = { ...thread, pullRequestWatches: [paused, active] };
  await settle();
  expect(wait()?.textContent).toContain('CI running #34');
  expect(wait()?.textContent).not.toContain('#12');
  expect(wait()?.querySelector('[data-testid=agent-elapsed]')?.textContent).toMatch(/^2m \d\ds$/);
});

test('a rename begun on one thread writes to that thread after another surface opens a different one', async () => {
  const rename = await start();
  const input = await renameOpen('Title for the trace thread');
  const other = store.threads.find(thread => thread.id !== 't-trace' && !thread.archived)!;
  await store.open(other.id);
  await settle();
  expect(store.openThread?.id).toBe(other.id);
  input.dispatchEvent(new FocusEvent('blur'));
  await settle();
  expect(rename.mock.calls).toEqual([['t-trace', 'Title for the trace thread']]);
  expect(document.querySelector('[data-testid=thread-rename-input]')).toBeNull();
});

test('Enter commits once and Escape commits nothing, whatever blur follows', async () => {
  const rename = await start();
  let input = await renameOpen('Kept');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  input.dispatchEvent(new FocusEvent('blur'));
  await settle();
  expect(rename.mock.calls).toEqual([['t-trace', 'Kept']]);

  input = await renameOpen('Dropped');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  input.dispatchEvent(new FocusEvent('blur'));
  await settle();
  expect(rename).toHaveBeenCalledTimes(1);
});

test('Escape in the rename hands the keyboard to the message box, so a Space typed next does not reopen the rename', async () => {
  const rename = await start();
  const box = Object.assign(document.createElement('textarea'), { value: '' });
  box.dataset.testid = 'composer-input';
  document.body.append(box);
  const input = await renameOpen('Dropped');
  input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  expect(document.activeElement).toBe(box);
  expect(document.querySelector('[data-testid=thread-rename-input]')).toBeNull();
  expect(rename).not.toHaveBeenCalled();
});

test('paused subagents put a Paused chip in the header that opens the Subagents tab', async () => {
  await start();
  await client.call('delegation.configure', { threadId: 't-trace', config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, paused: false } });
  await store.loadDelegation('t-trace');
  await settle();
  const chip = () => document.querySelector<HTMLButtonElement>('[data-testid=thread-header] [data-testid=thread-paused]');
  expect(chip()).toBeNull();
  await client.call('delegation.configure', { threadId: 't-trace', config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, paused: true } });
  await store.loadDelegation('t-trace');
  await settle();
  expect(chip()?.textContent?.trim()).toBe(strings.delegation.paused);
  expect(chip()?.getAttribute('aria-label')).toBe(strings.delegation.headerPaused);
  const showTeam = vi.spyOn(store, 'showTeam');
  chip()!.click();
  expect(showTeam).toHaveBeenCalledOnce();
});

test('paused coordination puts a Paused chip in the header that opens Linked threads', async () => {
  Object.defineProperty(HTMLDialogElement.prototype, 'showModal', { configurable: true, value: function(this: HTMLDialogElement) { this.open = true; } });
  Object.defineProperty(HTMLDialogElement.prototype, 'close', { configurable: true, value: function(this: HTMLDialogElement) { this.open = false; } });
  await start();
  await store.configureCoordination({ ...defaultCoordinationConfig(), mode: 'brief' });
  await settle();
  const chip = () => document.querySelector<HTMLButtonElement>('[data-testid=thread-header] [data-testid=thread-coordination-paused]');
  expect(chip()).toBeNull();
  await store.configureCoordination({ ...defaultCoordinationConfig(), mode: 'brief', paused: true });
  await settle();
  expect(chip()?.textContent?.trim()).toBe(strings.delegation.paused);
  expect(chip()?.getAttribute('aria-label')).toBe(strings.coordination.headerPaused);
  chip()!.click();
  await settle();
  expect(coordinationRequest.threadId).toBe('t-trace');
  expect(document.querySelector('[data-testid=coordination-dialog]')).not.toBeNull();
  // A modal left under Settings would take every press of the page.
  store.showSettings();
  await settle();
  expect(coordinationRequest.threadId).toBeNull();
  expect(document.querySelector('[data-testid=coordination-dialog]')).toBeNull();
});

test('a pause Stop left shows no Paused chip until the thread has linked threads', async () => {
  await start();
  await store.configureCoordination({ ...defaultCoordinationConfig(), mode: 'brief' });
  await settle();
  const chip = () => document.querySelector('[data-testid=thread-header] [data-testid=thread-coordination-paused]');
  const view = store.coordination!;
  // What the core reports after Stop on a thread that never wrote to another one.
  store.coordination = { ...view, config: { ...view.config, paused: true }, autoPaused: true, messages: [] };
  await settle();
  expect(chip()).toBeNull();
  const letter = { id: 'l-1', from: { coreId: 'c', threadId: 't-other' }, to: view.self, text: 'Hello', status: 'delivered', createdAt: 1 } as unknown as AgentLetter;
  store.coordination = { ...view, config: { ...view.config, paused: true }, autoPaused: true, messages: [letter] };
  await settle();
  expect(chip()).not.toBeNull();
});

test('a header unmounted with its rename open, as a machine switch does, still writes the title typed so far', async () => {
  const rename = await start();
  await renameOpen('Typed before the switch');
  await unmount(mounted!);
  mounted = undefined;
  await settle();
  expect(rename.mock.calls).toEqual([['t-trace', 'Typed before the switch']]);
});

for (const phone of [true, false]) test(`the thread menu opens its pull request by keyboard or touch, ${phone ? 'on a phone, whose row draws no mark' : 'on a desktop, whose row mark is pointer-only'}`, async () => {
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: phone && media.includes('max-width'), onchange: null, addListener() {}, removeListener() {}
  }));
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  store.openThread!.worktreeStart = { commit: 'abc123456789', fallback: 'main', diverged: true };
  const pr = { number: 214, url: 'https://github.com/example/repo/pull/214', state: 'OPEN' as const };
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => method === 'threads.pullRequest' ? pr : original(method as never, params as never)) as typeof client.call);
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  // The folder group, beside the move.
  document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu] [data-value=more]')!.click(); await settle();
  // A desktop opens the group beside its row; a phone's sheet swaps it in place.
  const row = document.querySelector<HTMLElement>(`[data-testid=${phone ? 'thread-menu-trigger-menu' : 'menu-cascade'}] [data-value=thread-pr]`)!;
  const base = document.querySelector<HTMLElement>('[data-value=thread-base]')!;
  expect(base.textContent).toContain('main');
  expect(base.textContent).toContain('abc12345');
  expect(row.textContent).toContain('#214');
  row.click(); await settle();
  expect(opened).toHaveBeenCalledWith(pr.url, '_blank', 'noopener,noreferrer');
});

test.each([
  { scenario: 'a later manual refresh', delay: 1, remount: false },
  { scenario: 'a manual refresh in the same millisecond', delay: 0, remount: false },
  { scenario: 'a manual refresh and header remount', delay: 1, remount: true }
])('an automatic lookup finishing after $scenario keeps the newer PR in the header and on disk', async ({ delay, remount }) => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threads.find(thread => thread.branch && thread.branch !== 'HEAD' && thread.status === 'idle')!;
  const project = store.projects.find(project => project.id === thread.projectId)!;
  await store.open(thread.id);
  const stale = { number: 214, url: 'https://github.com/example/repo/pull/214', state: 'OPEN' as const };
  const fresh = { number: 215, url: 'https://github.com/example/repo/pull/215', state: 'OPEN' as const };
  let finishAuto!: (pr: typeof stale) => void;
  const auto = new Promise<typeof stale>(resolve => { finishAuto = resolve; });
  let finishManual!: (pr: typeof fresh) => void;
  const manual = new Promise<typeof fresh>(resolve => { finishManual = resolve; });
  const lookup = vi.fn().mockResolvedValueOnce(stale).mockReturnValueOnce(auto).mockReturnValueOnce(manual);
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) =>
    method === 'threads.pullRequest' ? lookup(params) : original(method, params));
  const now = Date.now();
  const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
  const card = mount(ThreadCard, { target: document.body, props: { machine: { id: 'local', label: 'Local', store }, project, thread, now } });
  try {
    await settle();
    clock.mockReturnValue(now + PULL_REQUEST_POLL_MS); // Expire the cached result before the sidebar's next timer runs.
    mounted = mount(ThreadHeader, { target: document.body, props: { store } });
    await settle();
    expect(lookup).toHaveBeenCalledTimes(2);

    clock.mockReturnValue(now + PULL_REQUEST_POLL_MS + delay);
    document.querySelector('[data-testid=thread-row]')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
    contextMenu.current!.onpick('more');
    contextMenu.current!.onpick('pr');
    contextMenu.close();
    await settle();
    expect(lookup).toHaveBeenLastCalledWith({ threadId: thread.id, refresh: true });
    if (remount) {
      await unmount(mounted);
      clock.mockReturnValue(now + PULL_REQUEST_POLL_MS + delay + 1);
      mounted = mount(ThreadHeader, { target: document.body, props: { store } });
      await settle();
      expect(lookup).toHaveBeenCalledTimes(3);
    }
    finishManual(fresh);
    await settle();
    expect(document.querySelector('[data-testid=thread-pr]')?.textContent).toContain('#215');

    finishAuto(stale);
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger-menu] [data-value=more]')!.click(); await settle();
    expect.soft(document.querySelector('[data-testid=menu-cascade] [data-value=thread-pr]')?.textContent).toContain('#215');

    window.dispatchEvent(new Event('pagehide'));
    const key = Object.keys(localStorage).find(key => key.startsWith('boite.pull-requests.v1:'))!;
    expect(JSON.parse(localStorage.getItem(key)!)).toMatchObject({ pullRequest: fresh });
  } finally {
    finishAuto(stale);
    finishManual(fresh);
    contextMenu.close();
    await unmount(card);
  }
});

test('removing a linked PR lets both views discover its replacement in the same millisecond', async () => {
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threads.find(thread => thread.branch && thread.branch !== 'HEAD' && thread.status === 'idle')!;
  const project = store.projects.find(project => project.id === thread.projectId)!;
  await store.open(thread.id);
  const url = 'https://github.com/example/repo/pull/410';
  const [linked] = await client.call('threads.linkPullRequest', { threadId: thread.id, url });
  const replacement = { number: 411, url: 'https://github.com/example/repo/pull/411', state: 'OPEN' as const };
  const lookup = vi.fn().mockResolvedValueOnce(linked).mockResolvedValueOnce(replacement);
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) =>
    method === 'threads.pullRequest' ? lookup(params) : original(method, params));
  const now = Date.now();
  vi.spyOn(Date, 'now').mockReturnValue(now);
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  const card = mount(ThreadCard, { target: document.body, props: { machine: { id: 'local', label: 'Local', store }, project, thread, now } });
  try {
    await settle();
    expect(document.querySelector('[data-testid=thread-pr]')?.textContent).toContain('#410');
    await client.call('threads.unlinkPullRequest', { threadId: thread.id, url });
    await settle();
    expect(lookup).toHaveBeenCalledTimes(2);
    expect.soft(document.querySelector('[data-testid=thread-pr]')?.textContent ?? '').toContain('#411');

    document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger-menu] [data-value=more]')!.click(); await settle();
    expect.soft(document.querySelector('[data-testid=menu-cascade] [data-value=thread-pr]')?.textContent ?? '').toContain('#411');

    window.dispatchEvent(new Event('pagehide'));
    const key = Object.keys(localStorage).find(key => key.startsWith('boite.pull-requests.v1:'))!;
    expect(JSON.parse(localStorage.getItem(key)!)).toMatchObject({ pullRequest: replacement });
  } finally {
    await unmount(card);
  }
});

test("a subagent's header on a phone names its parent under its title, as the desktop's parent / child does", async () => {
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: true, onchange: null, addListener() {}, removeListener() {}
  }));
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store(); store.attach(client); await store.connect();
  const child = store.threads.find(row => row.id === 't-team-running')!;
  const parent = store.threads.find(row => row.id === child.parentThreadId)!;
  await store.open(child.id);
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  await settle();
  expect(document.querySelector('[data-testid=thread-place-parent]')?.textContent).toBe(parent.title);
});

test("a phone's header is back, the title, one menu of the thread's actions and the panel button; no panel in the menu, no contact requests", async () => {
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: true, onchange: null, addListener() {}, removeListener() {}
  }));
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  await store.open('t-trace');
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  await settle();
  expect(document.querySelector('[data-testid=thread-place]')?.closest('[data-testid=thread-menu-trigger]')).toBeNull();
  expect(document.querySelector('[data-testid=phone-browser-toggle]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  const menu = document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu]')!;
  const values = (root: HTMLElement) => [...root.querySelectorAll<HTMLElement>('[data-value]')].map(node => node.dataset['value']);
  const rows = values(menu);
  // Find and the palette first (a phone has no Ctrl+F or Ctrl+K), the thread actions, the named group, then Delete.
  expect(menu.querySelectorAll('.section')).toHaveLength(0);
  expect(rows.slice(0, 3)).toEqual(['find', 'palette', 'export-thread']);
  // The made-again title beside Rename: both name the thread.
  expect(rows.indexOf('retitle')).toBe(rows.indexOf('rename') + 1);
  expect(rows.length).toBeLessThanOrEqual(12);
  expect(rows.at(-1)).toBe('delete');
  // The phone offers the ID up front and leaves Copy path to the desktop.
  expect(rows).toContain('more');
  expect(rows).toContain('copy-thread-id');
  expect(rows).not.toContain('copy');
  menu.querySelector<HTMLElement>('[data-value=more]')!.click(); await settle();
  expect(values(menu)).toEqual(expect.arrayContaining(['thread-pr', 'thread-branch', 'move']));
  expect(values(menu)).not.toContain('copy');
  for (const tool of ['phone-browser-toggle', 'changes', 'panel']) expect(rows).not.toContain(tool);
  for (const panel of ['changes', 'phone-browser-toggle', 'agents', 'panel', 'coordination']) expect(rows).not.toContain(panel);
  const list = menu;
  expect(list.textContent).not.toMatch(/contact/i);
  menu.querySelector<HTMLElement>('[data-value=back]')!.click(); await settle();
  menu.querySelector<HTMLElement>('[data-value=palette]')!.click(); await settle();
  expect(store.paletteOpen).toBe(true);
  store.paletteOpen = false;
  // The phone's way to the panels is the header's panel button, as on a desktop.
  const was = store.panelOpen;
  document.querySelector<HTMLButtonElement>('[data-testid=panel-toggle]')!.click(); await settle();
  expect(store.panelOpen).toBe(!was);
});

test("a desktop header's menu starts with find and export, has eleven rows at most and names its group for what it holds, with no panel", async () => {
  await start();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  const menu = document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu]')!;
  expect(menu.querySelector('[data-value="kind:changes"]')).toBeNull();
  // Every row in view on a 900 px window: the default 360 px cap scrolled Delete out of sight.
  expect(parseFloat(menu.style.maxHeight)).toBeGreaterThan(360);
  // Find first, the thread actions, the named group, then Delete.
  const actions = [...menu.querySelectorAll<HTMLElement>('[data-value]')].map(node => node.dataset['value']);
  expect(actions.slice(0, 2)).toEqual(['find', 'export-thread']);
  expect(actions.length).toBeLessThanOrEqual(11);
  for (const id of ['rename', 'retitle', 'pin', 'copy-thread-id', 'snooze', 'done', 'archive']) expect(menu.querySelector(`[data-value="${id}"]`)).not.toBeNull();
  expect(actions.indexOf('retitle')).toBe(actions.indexOf('rename') + 1);
  const group = menu.querySelector<HTMLButtonElement>('[data-value="more"]');
  // Named for what it holds: no bot here, so the branch first, then the move.
  // Named after the move alone, nobody opened it to find the branch.
  expect(group?.textContent?.trim()).toBe(strings.thread.manageBranchNoBot);
  group!.click(); await settle();
  // On a desktop the group opens beside its row, as a native menu's submenu: the folder's rows, no way back.
  const list = document.querySelector<HTMLElement>('[data-testid=menu-cascade]')!;
  expect(list.querySelector('[data-value="back"]')).toBeNull();
  expect(group!.getAttribute('aria-expanded')).toBe('true');
  for (const id of ['thread-branch', 'move', 'copy']) expect(list.querySelector(`[data-value="${id}"]`)).not.toBeNull();
  for (const id of ['rename', 'retitle']) expect(list.querySelector(`[data-value="${id}"]`)).toBeNull();
  for (const id of ['kind:changes', 'agents', 'terminal-toggle', 'coordination']) expect(list.querySelector(`[data-value="${id}"]`)).toBeNull();
});

test("a desktop header's panel button is a glyph that opens the panel and closes it on the next click", async () => {
  await start();
  if (store.panelOpen) { store.togglePanel(); await settle(); }
  const door = () => document.querySelector<HTMLButtonElement>('[data-testid=panel-toggle]');
  // The glyph alone, its name in the tooltip: no word, no count, no chevron.
  expect(door()!.textContent?.trim()).toBe('');
  expect(door()!.querySelectorAll('svg')).toHaveLength(1);
  expect(door()!.title).toContain(strings.thread.panelHint);
  expect(door()!.getAttribute('aria-pressed')).toBe('false');
  door()!.click(); await settle();
  expect(store.panelOpen).toBe(true);
  // With the panel there and its switcher handed over, the header keeps the same toggle: no launcher opens from it.
  panelSwitch.name = 'Files'; panelSwitch.title = 'Files'; panelSwitch.glyph = Files;
  panelSwitch.items = () => [{ id: 'files', label: 'Files', active: true }];
  panelSwitch.pick = vi.fn();
  panelSwitch.door = PanelSwitcher;
  panelSwitch.store = store; await settle();
  expect(door()!.getAttribute('aria-pressed')).toBe('true');
  door()!.click(); await settle();
  expect(document.querySelector('[data-testid=panel-add-menu]')).toBeNull();
  expect(store.panelOpen).toBe(false);
  expect(door()!.getAttribute('aria-pressed')).toBe('false');
  panelSwitch.store = null; panelSwitch.door = null;
  expect(document.querySelector('[data-testid=terminal-toggle]')).toBeNull();
});

test("a desktop header names its place, project then title, and the project brings the thread list back", async () => {
  await start();
  const crumb = document.querySelector<HTMLButtonElement>('[data-testid=thread-project-crumb]')!;
  expect(crumb.textContent?.trim()).toBeTruthy();
  expect(crumb.compareDocumentPosition(document.querySelector('[data-testid=thread-title]')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  store.sidebarCollapsed = true;
  // The other machine has a thread of the same id, higher in the list.
  const rows = ['other', workspace.machinesOr(store)[0]!.id].map(machine => {
    const row = document.body.appendChild(document.createElement('button'));
    Object.assign(row.dataset, { testid: 'thread-row', machineId: machine, threadId: 't-trace' });
    return Object.assign(row, { scrollIntoView: () => {} });
  });
  crumb.click(); await settle();
  expect(store.sidebarCollapsed).toBe(false);
  expect(document.activeElement).toBe(rows[1]);
});

test('the title menu opens the Subagents tab of a thread that handed work out, and only of one', async () => {
  client = new FakeClient({ delayMs: 0, delegationDemo: true });
  store = new Store(); store.attach(client); await store.connect();
  const plain = store.threads.find(row => !row.parentThreadId && row.id !== 't-trace' && !store.threads.some(child => child.parentThreadId === row.id))!;
  await store.open(plain.id);
  mounted = mount(ThreadHeader, { target: document.body, props: { store } });
  await settle();
  const item = () => document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu] [data-value=subagents]');
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  expect(item()).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();

  await store.open('t-trace');
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  expect(item()?.textContent).toContain(strings.delegation.showTeam);
  item()!.click(); await settle();
  expect(store.panel.active?.kind).toBe('agents');
});

test('the Incognito switch on a draft reads on at a glance, in a fill unlike the hover of a ghost button', async () => {
  const { readFileSync } = await import('node:fs');
  const css = readFileSync(`${import.meta.dirname}/ThreadHeader.svelte`, 'utf8').match(/<style>([\s\S]*)<\/style>/)![1]!
    .replaceAll('var(--color-foreground)', 'rgb(1, 2, 3)').replaceAll('var(--color-on-foreground)', 'rgb(4, 5, 6)');
  const ghost = readFileSync(`${import.meta.dirname}/../styles/controls.css`, 'utf8').match(/button\.ghost:hover:not\(:disabled\) \{[^}]*\}/)![0]
    .replace('var(--color-active)', 'rgb(7, 8, 9)');
  const style = document.createElement('style');
  // The pointer stands in as a class; the component's rules come last, as its scoped class outranks the ghost's.
  style.textContent = `${ghost.replace(':hover', '.hovered')}\n${css.replaceAll(':hover', '.hovered')}`;
  document.head.append(style);
  try {
    const at = (classes: string) => {
      const button = document.createElement('button');
      button.className = classes;
      document.body.append(button);
      return getComputedStyle(button);
    };
    // Hovered while off, it takes the ghost's fill; on, the chip is filled in the text colour, under the pointer too.
    expect(at('ghost trace worded hovered').backgroundColor).toBe('rgb(7, 8, 9)');
    for (const on of [at('ghost trace worded on'), at('ghost trace worded on hovered')]) {
      expect(on.backgroundColor).toBe('rgb(1, 2, 3)');
      expect(on.color).toBe('rgb(4, 5, 6)');
    }
  } finally {
    style.remove();
  }
});

test("the header's Mark done, Archive and Delete say where the thread goes before the click; Delete still asks, Done still restores", async () => {
  await start();
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  const menu = document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu]')!;
  const hint = (id: string) => menu.querySelector(`[data-value="${id}"] .hint`)?.textContent?.trim();
  expect(hint('done')).toContain('Deleted after 30 days');
  expect(hint('archive')).toBe(strings.sidebar.goesTo.archive);
  expect(hint('delete')).toContain('Purged after 30 days');
  // Three different places, and Delete alone in red, after its own rule.
  expect(new Set([hint('done'), hint('archive'), hint('delete')]).size).toBe(3);
  expect(menu.querySelector('[data-value="delete"]')!.previousElementSibling?.getAttribute('role')).toBe('separator');

  // Delete keeps its dialog: nothing leaves before the answer.
  const { confirm } = await import('../lib/confirm.svelte');
  const asked = vi.spyOn(confirm, 'choose').mockResolvedValue('cancel');
  const removed = vi.spyOn(store, 'removeThread');
  menu.querySelector<HTMLElement>('[data-value="delete"]')!.click(); await settle();
  await vi.waitFor(() => expect(asked).toHaveBeenCalledOnce());
  expect(removed).not.toHaveBeenCalled();

  // The right-click menu on the title carries the same words.
  document.querySelector<HTMLButtonElement>('[data-testid=thread-title]')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 10, clientY: 10 }));
  await settle();
  const items = contextMenu.current?.items ?? [];
  expect(items.find(item => item.id === 'archive')?.hint).toBe(strings.sidebar.goesTo.archive);
  expect(items.find(item => item.id === 'done')?.hint).toContain('Deleted after 30 days');
  contextMenu.close();
});

test('a done thread opened from its list can still be reopened: Mark done lands in Done, and restoring brings it back', async () => {
  await start();
  const id = store.openThread!.id;
  document.querySelector<HTMLButtonElement>('[data-testid=thread-menu-trigger]')!.click(); await settle();
  document.querySelector<HTMLElement>('[data-testid=thread-menu-trigger-menu] [data-value="done"]')!.click();
  await vi.waitFor(() => expect(store.threads.find(thread => thread.id === id)?.archived).toBe(true));
  const { restoreThread } = await import('../lib/archive');
  await restoreThread(store, id);
  await vi.waitFor(() => expect(store.threads.find(thread => thread.id === id)?.archived).toBeFalsy());
});
