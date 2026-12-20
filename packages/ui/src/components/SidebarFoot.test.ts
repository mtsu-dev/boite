import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store, store as primary } from '../lib/store.svelte';
import { strings } from '../lib/strings';
import { inbox } from '../lib/inbox.svelte';
import { workspace } from '../lib/workspace.svelte';
import { announcements } from '../lib/announcements.svelte';
import { agentDirectory } from '../lib/agent-directory.svelte';
import SidebarFoot from './SidebarFoot.svelte';

let mounted: ReturnType<typeof mount> | undefined;
let stores: Store[] = [];
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  vi.restoreAllMocks();
  for (const store of stores) { store.client?.close(); store.detach(); }
  stores = [];
  workspace.machines = [];
  workspace.active = primary;
  inbox.open = false;
  announcements.follow(null, false);
  history.replaceState(null, '', '/');
  document.body.innerHTML = '';
});

/** A machine over the fake core, its seed's two idle threads a failure and a thread its agent put toward Done, neither read yet. */
async function machine(id: string): Promise<Store> {
  const store = new Store();
  store.machineId = id;
  store.attach(new FakeClient({ delayMs: 0 }));
  await store.connect();
  store.threads = store.threads.map(thread =>
    thread.id === 't-trace' ? { ...thread, status: 'error', unread: true }
      : thread.id === 't-descriptors' ? { ...thread, status: 'idle', unread: true, agentDoneAt: 1, backgroundWork: null, backgroundWait: null }
        : thread);
  stores.push(store);
  return store;
}

const marked = (call: { mock: { calls: unknown[][] } }) => call.mock.calls
  .filter(([method]) => method === 'threads.markRead')
  .map(([, params]) => (params as { threadId: string }).threadId);

test("a middle click on the list foot's Activity clears the finished rows and the failures on every machine and leaves the rest", async () => {
  const [local, remote] = [await machine('local'), await machine('home')];
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  const calls = stores.map(store => vi.spyOn(store.client!, 'call'));
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  const button = document.querySelector<HTMLButtonElement>('[data-testid=nav-activity]')!;
  const badge = () => document.querySelector('[data-testid=rail-activity-waiting]')?.textContent ?? null;
  const asks = { questions: local.pendingQuestions.length, permissions: local.pendingPermissions.length };
  const before = badge();
  expect(before).not.toBeNull();
  // Its name card says the gesture.
  expect(button.parentElement!.querySelector('.rail-name')!.textContent).toContain(strings.app.rail.middleClickFinished);

  const press = new MouseEvent('mousedown', { button: 1, bubbles: true, cancelable: true });
  button.dispatchEvent(press);
  await settle();
  // The press alone stops the browser's scrolling and clears nothing: the release on the button does.
  expect(press.defaultPrevented).toBe(true);
  for (const call of calls) expect(marked(call)).toEqual([]);
  button.dispatchEvent(new MouseEvent('auxclick', { button: 1, bubbles: true, cancelable: true }));
  await settle();
  // Activity does not open.
  expect(inbox.open).toBe(false);
  // Each machine's own core is told about its finish and its failure alone, the same ids on both since ids collide between machines.
  for (const call of calls) expect(marked(call).sort()).toEqual(['t-descriptors', 't-trace']);
  for (const store of stores) {
    const unread = (id: string) => store.threads.find(thread => thread.id === id)!.unread;
    expect([unread('t-descriptors'), unread('t-trace')]).toEqual([false, false]);
  }
  // The questions and the permissions stay; the badge no longer counts the two failures.
  expect({ questions: local.pendingQuestions.length, permissions: local.pendingPermissions.length }).toEqual(asks);
  expect(Number(badge())).toBe(Number(before) - 2);
});

test("the list foot's Activity still opens on a left click and clears nothing", async () => {
  const local = await machine('local');
  workspace.machines = [{ id: 'local', label: 'Local', store: local }];
  workspace.active = local;
  const call = vi.spyOn(local.client!, 'call');
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  const button = document.querySelector<HTMLButtonElement>('[data-testid=nav-activity]')!;
  button.dispatchEvent(new MouseEvent('mousedown', { button: 0, bubbles: true, cancelable: true }));
  button.click();
  await settle();
  expect(inbox.open).toBe(true);
  expect(marked(call)).toEqual([]);
  expect(local.threads.find(thread => thread.id === 't-descriptors')!.unread).toBe(true);
});

test("unread news puts a dot on the list foot's Activity, never a number, and only while nothing waits", async () => {
  history.replaceState(null, '', '/?announcements=seed');
  const local = await machine('local');
  workspace.machines = [{ id: 'local', label: 'Local', store: local }];
  workspace.active = local;
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await vi.waitFor(async () => { await settle(); expect(announcements.unread).toBe(2); });
  const button = document.querySelector<HTMLButtonElement>('[data-testid=nav-activity]')!;
  const count = () => document.querySelector('[data-testid=rail-activity-waiting]')?.textContent ?? null;
  const dot = () => document.querySelector('[data-testid=nav-activity] [data-testid=activity-news-dot]');
  // No megaphone of its own any more: the news lives in Activity.
  expect(document.querySelector('[data-testid=nav-announcements]')).toBeNull();
  // The seed's two threads wait: the count shows them, the news adds nothing to it and keeps its dot back.
  const waiting = count();
  expect(waiting).not.toBeNull();
  expect(dot()).toBeNull();
  expect(button.getAttribute('aria-label')).toContain(waiting!);

  local.threads = [];
  await settle();
  expect(count()).toBeNull();
  expect(dot()).not.toBeNull();
  expect(button.getAttribute('aria-label')).toBe(strings.mobile.activity);
  // A screen reader hears the news through the words the button is described by.
  expect(document.getElementById(button.getAttribute('aria-describedby')!)!.textContent).toBe('News from Boite, 2 unread');

  await announcements.markRead(announcements.items.filter(item => !item.read));
  await vi.waitFor(async () => { await settle(); expect(dot()).toBeNull(); });
  expect(document.getElementById('nav-activity-news')).toBeNull();
});

test("the list foot counts the conversations and mochis at work on every machine, then their subagents, and hides at rest", async () => {
  const [local, remote] = [await machine('local'), await machine('home')];
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  const rest = (store: Store) => store.threads.map(thread => ({ ...thread, status: 'idle' as const, openQuestions: 0, backgroundWork: null, backgroundWait: null, unread: false }));
  for (const store of stores) store.threads = rest(store);
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  const chip = () => document.querySelector<HTMLElement>('[data-testid=foot-work]');
  expect(chip()).toBeNull();

  // One conversation at work on each machine, and a subagent under the local one.
  for (const store of stores) store.threads = rest(store).map(thread => thread.id === 't-trace' ? { ...thread, status: 'running' as const } : thread);
  const parent = local.threads.find(thread => thread.id === 't-trace')!;
  local.threads = [...local.threads, { ...parent, id: 't-helper', title: 'Helper', parentThreadId: parent.id }];
  await settle();
  expect(chip()?.querySelector('[data-testid=foot-work-threads]')?.textContent).toBe('2');
  expect(chip()?.querySelector('[data-testid=foot-work-subagents]')?.textContent).toBe('1');
  expect(chip()!.getAttribute('aria-label')).toBe('2 conversations and mochis at work, 1 subagent');

  // A mochi mid-turn in its own conversation joins them; waiting on the user, it is not at work.
  agentDirectory(local).snapshot = { profiles: [{ id: 'agent-1', name: 'Mira', status: 'active' }], sessions: [{ id: 'session-1', agentId: 'agent-1' }],
    work: [], runs: [], entrusted: [] } as never;
  const mochi = (status: 'running' | 'waiting') => local.threads.map(thread => thread.id === 't-descriptors' ? { ...thread, agentSessionId: 'session-1', status } : thread);
  local.threads = mochi('running');
  await settle();
  expect(chip()?.querySelector('[data-testid=foot-work-threads]')?.textContent).toBe('3');
  expect(chip()!.getAttribute('aria-label')).toBe('3 conversations and mochis at work, 1 subagent');
  local.threads = mochi('waiting');
  await settle();
  expect(chip()?.querySelector('[data-testid=foot-work-threads]')?.textContent).toBe('2');

  // The subagent done: no empty subagent number beside the conversations still at work.
  local.threads = local.threads.map(thread => thread.id === 't-helper' ? { ...thread, status: 'idle' as const } : thread);
  await settle();
  expect(chip()?.querySelector('[data-testid=foot-work-subagents]')).toBeNull();
  expect(chip()!.getAttribute('aria-label')).toBe('2 conversations and mochis at work');

  for (const store of stores) store.threads = rest(store);
  await settle();
  expect(chip()).toBeNull();
});

test("the list foot's work count reads a subagent another machine runs, and its click shows the day's tokens, not a list", async () => {
  const [local, remote] = [await machine('local'), await machine('home')];
  const rest = { status: 'idle' as const, openQuestions: 0, backgroundWork: null, backgroundWait: null, unread: false };
  local.threads = local.threads.map(thread => ({ ...thread, ...rest }));
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  // Nothing at work, nothing drawn.
  remote.threads = remote.threads.map(thread => ({ ...thread, ...rest }));
  await settle();
  expect(document.querySelector('[data-testid=foot-work]')).toBeNull();
  // On the other machine, t-trace works and t-descriptors becomes its subagent, mid-turn.
  remote.threads = remote.threads.map(thread => thread.id === 't-trace' ? { ...thread, status: 'running' as const }
    : thread.id === 't-descriptors' ? { ...thread, status: 'running' as const, parentThreadId: 't-trace', projectId: 'p-boite' } : thread);
  await settle();
  expect(document.querySelector('[data-testid=foot-work-threads]')?.textContent).toBe('1');
  expect(document.querySelector('[data-testid=foot-work-subagents]')?.textContent).toBe('1');
  const button = document.querySelector<HTMLButtonElement>('[data-testid=foot-work]')!;
  expect(button.getAttribute('aria-label')).toBe('1 conversation or mochi at work, 1 subagent');
  button.click();
  await settle();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=foot-work-panel] [data-testid=today-tokens]')).not.toBeNull());
  expect(document.querySelector('[data-testid=foot-work-menu] [data-row]')).toBeNull();
});

test("the work count shows today's tokens on every connected machine, by hour and provider, names the ones not counted, and opens Usage", async () => {
  const [local, remote, third] = [await machine('local'), await machine('home'), await machine('lab')];
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }, { id: 'lab', label: 'Lab', store: third }];
  workspace.active = local;
  local.threads = local.threads.map(thread => thread.id === 't-trace' ? { ...thread, status: 'running' as const } : thread);
  // Yesterday's bucket stays out; today's hours add up across machines, by provider.
  const usage = (tokens: number) => ({ inputTokens: tokens, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0 });
  const row = (bucket: number, providerId: string, tokens: number) => ({ bucket, providerId, model: null, turns: 1, reported: 1, priced: 0, usage: usage(tokens) });
  const answer = (rows: ReturnType<typeof row>[]) => (method: string, params: unknown) =>
    method === 'usage.history' ? Promise.resolve({ edges: (params as { edges: number[] }).edges, rows, threads: [] }) : Promise.reject(new Error(method));
  vi.spyOn(local.client!, 'call').mockImplementation(answer([row(0, 'claude', 9_000_000), row(1, 'claude', 1_000_000), row(4, 'codex', 500_000)]) as never);
  vi.spyOn(third.client!, 'call').mockImplementation(answer([row(4, 'claude', 1_500_000)]) as never);
  const read = vi.spyOn(remote.client!, 'call');
  remote.connection = 'closed';
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  document.querySelector<HTMLButtonElement>('[data-testid=foot-work]')!.click();
  await settle();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=today-total]')?.textContent).toBe('3M'));
  expect(document.querySelector('[data-testid=today-curve] path')?.getAttribute('d')).toMatch(/^M0,/);
  const providers = [...document.querySelectorAll('[data-testid=today-providers] li')].map(each => each.textContent?.replace(/\s+/g, ' ').trim());
  expect(providers).toEqual([expect.stringMatching(/^Claude .*83%.*2\.5M$/), expect.stringMatching(/^Codex .*17%.*500K$/)]);
  // The machine that does not answer is named rather than read as zero.
  expect(document.querySelector('[data-testid=foot-work-usage-missing]')?.textContent).toContain('Workstation');
  expect(read.mock.calls.some(([method]) => method === 'usage.history')).toBe(false);
  const settings = vi.spyOn(local, 'showSettings');
  document.querySelector<HTMLButtonElement>('[data-testid=foot-work-usage-page]')!.click();
  await settle();
  expect(settings).toHaveBeenCalledWith('usage');
  expect(document.querySelector('[data-testid=foot-work-menu]')).toBeNull();
});

/** A pointer as the browser sends it, a mouse unless told; jsdom has no PointerEvent of its own. */
function pointer(target: Element, type: string, pointerType = 'mouse') {
  const event = new MouseEvent(type, { bubbles: type !== 'pointerleave' });
  Object.defineProperty(event, 'pointerType', { value: pointerType });
  target.dispatchEvent(event);
}
/** jsdom matches no `:focus-visible`: here the focused element is the keyboard's, as after Tab. */
function keyboardFocus() {
  const matches = Element.prototype.matches;
  vi.spyOn(Element.prototype, 'matches').mockImplementation(function (this: Element, selector: string) {
    return selector === ':focus-visible' ? this === document.activeElement : matches.call(this, selector);
  });
}

test('one name card at a time: the last gesture picks it, Escape closes it alone, a finger opens none', async () => {
  const [local, remote] = [await machine('local'), await machine('home')];
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  keyboardFocus();
  const shown = () => [...document.querySelectorAll<HTMLElement>('[data-slot][data-tip]')].map(slot => `${slot.dataset.slot}:${slot.dataset.tip}`);
  const settings = document.querySelector<HTMLButtonElement>('[data-testid=nav-settings]')!;
  const activity = document.querySelector<HTMLButtonElement>('[data-testid=nav-activity]')!;
  settings.focus();
  await settle();
  expect(shown()).toEqual(['settings:key']);
  // The pointer over another button takes the card: never two at once, whatever kept the focus.
  pointer(activity, 'pointerover');
  await settle();
  expect(shown()).toEqual(['activity:pointer']);
  expect(document.activeElement).toBe(settings);
  pointer(document.querySelector('[data-testid=sidebar-foot]')!, 'pointerleave');
  await settle();
  expect(shown()).toEqual([]);
  // Back to the keyboard: the focused button's card again, and Escape closes it, alone, without going further.
  activity.focus();
  await settle();
  expect(shown()).toEqual(['activity:key']);
  const escape = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  const outside = vi.fn();
  window.addEventListener('keydown', outside);
  activity.dispatchEvent(escape);
  window.removeEventListener('keydown', outside);
  await settle();
  expect([shown(), escape.defaultPrevented, outside.mock.calls.length, document.activeElement === activity]).toEqual([[], true, 0, true]);
  // With no card left, Escape is not taken: the app's own Escape still runs.
  const again = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
  activity.dispatchEvent(again);
  expect(again.defaultPrevented).toBe(false);
  // A finger has no hover: touching a button opens its own surface, never its card.
  pointer(settings, 'pointerover', 'touch');
  await settle();
  expect(shown()).toEqual([]);
});

test("the machines' name card is the menu's own surface: the same rows inert on hover, live on a click", async () => {
  const [local, remote] = [await machine('local'), await machine('home')];
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  mounted = mount(SidebarFoot, { target: document.body, props: { store: local } });
  await settle();
  const card = document.querySelector<HTMLElement>('[data-testid=machine-status-card]')!;
  const lines = (root: Element) => [...root.querySelectorAll('[data-testid=machine-line], [data-testid=machine-filter-all]')].map(line => line.textContent?.replace(/\s+/g, ' ').trim());
  const hovered = lines(card);
  expect(hovered).toHaveLength(3);
  // Inert: seen, never focused or pressed.
  expect([card.querySelector<HTMLElement>('.sheet')!.inert, card.querySelector('[data-row]')]).toEqual([true, null]);
  pointer(document.querySelector('[data-testid=machine-status]')!, 'pointerover');
  await settle();
  expect(document.querySelector('[data-slot=machines]')!.getAttribute('data-tip')).toBe('pointer');
  document.querySelector<HTMLButtonElement>('[data-testid=machine-status]')!.click();
  await settle();
  const live = document.querySelector<HTMLElement>('[data-testid=machine-status-sheet]')!;
  expect([Boolean(live.inert), live.querySelectorAll('[data-row]').length > 0]).toEqual([false, true]);
  expect(lines(live)).toEqual(hovered);
  // Open, the menu is the one surface: the card steps aside.
  expect(document.querySelector('[data-testid=machine-status]')!.getAttribute('aria-expanded')).toBe('true');
});
