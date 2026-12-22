import { afterEach, expect, test, vi } from 'vitest';
import { ListFlip } from '../lib/list-flip';
import { projectName } from '../lib/format';
import type { ThreadSummary } from '@boite/contracts';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { snoozeThread } from '../lib/snooze';
import { workspace } from '../lib/workspace.svelte';
import { recentPreferences } from '../lib/recent.svelte';
import { projectThreadView } from '../lib/project-threads.svelte';
import MobileNavigation from './MobileNavigation.svelte';
import { NARROW } from './MobileThreadRow.svelte';
import { activityReturn } from '../lib/activity-return.svelte';
import { tabHeader } from '../lib/tab-header.svelte';
import { resetFeatures, setFeature } from '../lib/features';
import { whipEntry } from '../lib/whip-entry.svelte';
import { contextMenu } from '../lib/context-menu.svelte';
import { announcements } from '../lib/announcements.svelte';
import { takePaletteKeys } from '../lib/palette-typeahead';
import { answerBack } from '../lib/mobile-history';

let mounted: ReturnType<typeof mount> | undefined;
let client: FakeClient;
let store: Store;
const previousActive = workspace.active;
const settle = async () => { for (let i = 0; i < 30; i++) { await Promise.resolve(); flushSync(); } };
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined; store?.detach(); client?.close();
  workspace.machines = []; workspace.active = previousActive;
  activityReturn.away = null; activityReturn.back = null;
  vi.restoreAllMocks(); document.body.innerHTML = ''; localStorage.clear();
  resetFeatures();
});

/** A phone: every media query answers yes. `vi.restoreAllMocks` in the afterEach puts the window back. */
function everyQueryMatches(): void {
  // A phone of common width: a 330 px one (MobileThreadRow's NARROW) moves the row's state under its title.
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), {
    media, matches: media !== NARROW, onchange: null, addListener() {}, removeListener() {}
  }));
}

/** A phone, then `store` connected to a fresh fake `client`; the afterEach detaches and closes them. */
async function onPhone(): Promise<void> {
  everyQueryMatches();
  client = new FakeClient({ delayMs: 0 });
  store = new Store();
  store.attach(client);
  await store.connect();
}

test('a phone row shows its linked pull request under its title, a link outside the row\'s button', async () => {
  await onPhone();
  const thread = store.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null)!;
  thread.branch = null;
  const url = 'https://github.com/example/repo/pull/9951';
  await client.call('threads.linkPullRequest', { threadId: thread.id, url });
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const row = document.querySelector<HTMLElement>(`[data-testid=mobile-row][data-thread-id="${thread.id}"]`)!;
  expect(row.querySelector('.title')?.textContent).toBe(thread.title);
  const badge = row.querySelector<HTMLAnchorElement>('[data-testid=mobile-row-where] [data-testid=thread-pr]');
  expect(badge?.href).toBe(url);
  expect(badge?.textContent).toContain('#9951');
  expect(badge?.closest('button')).toBeNull();
  expect(row.querySelector('[data-testid=thread-headline] [data-testid=thread-pr], .headline [data-testid=thread-pr]')).toBeNull();
});

test('Limits marks the only gateway account serving the open conversation', async () => {
  await onPhone();
  await store.saveSettings({ subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: 'https://gateway.test/v1', dashboardUrl: 'https://gateway.test/admin/' } });
  await store.open(store.threads[0]!.id);
  store.openThread = { ...store.openThread!, providerId: 'codex', accountId: 'a-codex', model: 'codex/gpt-6.1' };
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'limits' } });
  const account = '[data-testid=quota-provider][data-account-id="proxy:codex:codex-1"]';
  await vi.waitFor(async () => { await settle(); expect(document.querySelector(account)).not.toBeNull(); });
  expect(document.querySelector(`${account} [data-testid=quota-current]`)).not.toBeNull();
});

test('Contacts is the header\'s button beside the gear, a page with its way back to the list it covered', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const header = (id: string) => document.querySelector<HTMLElement>(`[data-testid=mobile-header] [data-testid=${id}]`);
  expect(document.querySelector('[data-testid=mobile-tabs] [data-testid=mobile-contacts]')).toBeNull();
  // Beside the gear, before it.
  expect(header('mobile-contacts')!.nextElementSibling?.getAttribute('data-testid')).toBe('mobile-settings');
  header('mobile-contacts')!.click(); await settle();
  expect(store.page).toBe('home');
  expect(header('mobile-contacts')).toBeNull();
  expect(document.querySelector('[data-testid=mobile-tabs] [aria-current=page]')).toBeNull();
  header('mobile-contacts-leave')!.click(); await settle();
  expect(store.page).toBe('chat');
  expect(document.querySelector('[data-testid=mobile-tabs] [data-testid=mobile-activity]')!.getAttribute('aria-current')).toBe('page');
});

for (const back of ['arrow', 'system'] as const) test(`Contacts goes back to the place it covered, Mochis included, by the ${back} back`, async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const button = (id: string) => document.querySelector<HTMLElement>(`[data-testid=mobile-${id}]`)!;
  const current = () => document.querySelector('[data-testid=mobile-tabs] [aria-current=page]')?.getAttribute('data-testid');
  for (const [place, viaSettings] of [['conversations'], ['activity'], ['limits'], ['agents'], ['agents', true]] as const) {
    button(place).click(); await settle();
    expect(current()).toBe(`mobile-${place}`);
    button('contacts').click(); await settle();
    expect([store.page, current()]).toEqual(['home', undefined]);
    if (viaSettings) {
      button('settings').click(); await settle();
      expect(store.page).toBe('settings');
      store.showHome(); await settle(); // App.leaveSettings returns to Contacts.
    }
    if (back === 'system') expect(answerBack()).toBe(true);
    else button('contacts-leave').click();
    await settle();
    expect(current()).toBe(`mobile-${place}`);
  }
});

test('Activity gives each row its reason and its time, a sub-agent under its parent', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  // A sub-agent that asks, under a top thread.
  const parent = store.threads.find(thread => !thread.parentThreadId && thread.projectId && thread.id !== store.openThread?.id)!;
  const child = { ...parent, id: 'helper-child', title: 'Check the parser', status: 'waiting', parentThreadId: parent.id } as ThreadSummary;
  store.threads = [...store.threads, child];
  store.pendingQuestions = [...store.pendingQuestions, { id: 'q-helper', threadId: child.id, text: 'Which retry policy?', options: [], createdAt: Date.now() } as never];
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const rows = Array.from(document.querySelectorAll<HTMLElement>('[data-testid=mobile-row]'));
  expect(rows.length).toBeGreaterThan(0);
  // Every row says where it comes from, its project; since when ends that place line, or an update's event word.
  for (const row of rows) {
    expect(row.querySelector('[data-testid=mobile-row-where]')?.textContent?.trim()).toBeTruthy();
    expect((row.querySelector('[data-testid=mobile-row-meta] > time.since') ?? row.querySelector('[data-testid=activity-kind].news > time'))?.textContent?.trim()).toBeTruthy();
  }
  for (const row of rows) {
    const project = store.projects.find(entry => entry.id === store.threads.find(thread => thread.id === row.dataset['threadId'])?.projectId);
    if (project) expect(row.querySelector('[data-testid=mobile-row-where]')?.textContent).toContain(projectName(project));
  }
  const helpers = Array.from(document.querySelectorAll<HTMLElement>('[data-testid=thread-helper]'));
  const reasons = rows.map(row => row.querySelector('[data-testid=mobile-row-reason]')?.textContent ?? '');
  // A question is its own reason, whole, a permission says what it runs.
  const asked = store.pendingQuestions.map(question => question.text.trim());
  expect(reasons.some(reason => reason.startsWith('Wants to run ') || asked.includes(reason))).toBe(true);
  // Triage: what asks the user under "Needs you", before the updates' heading when there is one.
  const needs = document.querySelector<HTMLElement>('[data-testid=activity-needs]')!;
  // The section says its number, the tab badge's own: one count for both.
  // The amber dot opens the head, as on the desktop Activity, then the words.
  expect(needs.firstElementChild?.classList.contains('feed-dot')).toBe(true);
  expect(needs.querySelector('.feed-dot')?.nextSibling?.textContent).toBe('Needs you');
  expect(needs.querySelector('.feed-count')?.textContent).toBe(document.querySelector('[data-testid=mobile-activity-waiting]')?.textContent);
  const updates = document.querySelector<HTMLElement>('[data-testid=activity-updates]');
  const asking = rows.find(row => asked.includes(row.querySelector('[data-testid=mobile-row-reason]')?.textContent ?? '') || (row.textContent ?? '').startsWith('Wants to run '))!;
  expect(needs.compareDocumentPosition(asking) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  if (updates) expect(updates.compareDocumentPosition(asking) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
  // The asking row says what to do there; its verb opens the thread like the row does.
  const verb = asking.querySelector<HTMLButtonElement>('[data-testid=thread-verb]')!;
  expect(['Answer', 'Allow once']).toContain(verb.textContent);
  if (updates) for (const row of rows.filter(row => updates.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING)) expect(row.querySelector('[data-testid=thread-verb]')).toBeNull();
  const pressed = [...document.querySelectorAll('[data-testid=mobile-list] [data-testid=thread-verb]')].indexOf(verb);
  verb.click(); await settle();
  expect(store.openThread?.id).toBe(asking.dataset['threadId']);
  // The way back to Activity is kept, for the phone's own screens (lib/activity-return.svelte.ts).
  expect(activityReturn.away).toMatchObject({ threadId: asking.dataset['threadId'], phone: true, index: pressed });
  // One thread, one row: a sub-agent that asks is a line inside its parent's row, never a row of its own.
  expect(helpers.length).toBeGreaterThan(0);
  for (const helper of helpers) {
    const child = store.threads.find(t => t.id === helper.dataset['threadId'])!;
    expect(helper.closest<HTMLElement>('[data-testid=mobile-row]')!.dataset['threadId']).toBe(child.parentThreadId);
  }
  for (const row of rows) expect(store.threads.find(t => t.id === row.dataset['threadId'])?.parentThreadId ?? null).toBeNull();
});

test('selecting a conversation beyond the first mobile window finishes loading its history', async () => {
  everyQueryMatches();
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    const root = document.querySelector<HTMLElement>('[data-testid=mobile-list]');
    return new DOMRect(0, this === root ? 0 : -(root?.scrollTop ?? 0), 390, this.dataset.windowKey ? 66 : 400);
  });
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const summary = store.threads.find(thread => thread.id === 't-trace')!;
  const history = await client.call('threads.get', { threadId: summary.id });
  expect(history.messages.length).toBeGreaterThan(0);
  store.threads = Array.from({ length: 1000 }, (_, index) => ({ ...summary, id: index === 999 ? summary.id : `offscreen-${index}`, updatedAt: 1000 - index }));
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  // A big project opens folded to a few rows; its "Show N more" action unfolds it in place, into the window below,
  // and turns into "Show less", which folds it back.
  const folded = document.querySelectorAll('[data-testid^=mobile-thread-]').length;
  expect(folded).toBeLessThan(10);
  const more = document.querySelector<HTMLButtonElement>('[data-testid=project-more]')!;
  expect([more.textContent?.trim(), more.getAttribute('aria-expanded')]).toEqual([expect.stringMatching(/^Show \d+ more$/), 'false']);
  more.click(); await settle();
  expect([more.textContent?.trim(), more.getAttribute('aria-expanded')]).toEqual(['Show less', 'true']);
  more.click(); await settle();
  expect(document.querySelectorAll('[data-testid^=mobile-thread-]').length).toBe(folded);
  expect(more.textContent?.trim()).toMatch(/^Show \d+ more$/);
  more.click(); await settle();
  const selector = `[data-testid="mobile-thread-${summary.id}"]`;
  expect(document.querySelector(selector)).toBeNull();
  const root = document.querySelector<HTMLElement>('[data-testid=mobile-list]')!;
  root.scrollTop = 65_700; root.dispatchEvent(new Event('scroll')); await settle();
  expect(document.querySelectorAll('[data-testid^=mobile-thread-]').length).toBeLessThan(50);
  const row = document.querySelector<HTMLButtonElement>(selector)!;
  expect(row).not.toBeNull(); row.click(); await settle();
  expect(store.openThread?.id).toBe(summary.id);
  expect(store.openThread?.messages).toEqual(history.messages);
  expect(store.loadingThreadId).toBeNull();
});

test('the header holds the search, opened in place, the new thread and the Settings gear; the bar goes back to the threads', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const list = () => document.querySelector('[data-testid=mobile-list]:not(.covered)')?.getAttribute('aria-label');
  const id = (testid: string) => document.querySelector<HTMLElement>(`[data-testid=${testid}]`);
  expect(list()).toBe('Activity');
  // Activity answers what is asked: it creates nothing, the thread list's "+" is one tab away.
  expect(id('mobile-new')).toBeNull();
  // The Whip stays off the phone's headers, loaded and on: a bare icon there read as a list action.
  setFeature('whip', true);
  whipEntry.need(error => { throw error; });
  await vi.waitFor(() => expect(whipEntry.feature).toBeDefined());
  await settle();
  expect(document.querySelector('.whip')).toBeNull();
  id('mobile-conversations')!.click(); await settle();
  expect(list()).toBe('Conversations');
  expect(document.querySelector('.whip')).toBeNull();
  // "New" is the header's one labelled action, filled, its short word in sight at a phone's width; it opens its menu,
  // a thread first, then Add a project.
  expect(id('mobile-new')?.classList.contains('primary')).toBe(true);
  expect(id('mobile-new')?.getAttribute('aria-label')).toBe('New');
  expect(id('mobile-new')?.getAttribute('aria-haspopup')).toBe('menu');
  expect(id('mobile-new')?.querySelector('.short')?.textContent).toBe('New');
  id('mobile-new')!.click(); await settle();
  expect(contextMenu.current?.items.map(item => item.label)).toEqual(['New conversation', 'Add a project']);
  contextMenu.current!.onpick('project'); contextMenu.current = null; await settle();
  expect(store.projectPickerOpen).toBe(true);
  store.projectPickerOpen = false; await settle();
  // The header keeps one name, its tab's, in either view; the display menu beside it holds the views, as on the desktop.
  const views = () => [...id('mobile-view-switch')!.querySelectorAll('[role=radio]')].map(side => `${side.textContent?.trim()}:${side.getAttribute('aria-checked')}`);
  expect([id('mobile-title')?.textContent, id('mobile-view-switch')]).toEqual(['Conversations', null]);
  id('mobile-grouping-options')!.click();
  await vi.waitFor(() => expect(id('mobile-view-switch')).not.toBeNull());
  expect(views()).toEqual(['Projects:true', 'Recent:false']);
  id('mobile-view-switch')!.querySelector<HTMLButtonElement>('[data-value="view:recent"]')!.click(); await settle();
  expect([workspace.view, id('mobile-title')?.textContent, ...views()]).toEqual(['recent', 'Conversations', 'Projects:false', 'Recent:true']);
  id('mobile-view-switch')!.querySelector<HTMLButtonElement>('[data-value="view:projects"]')!.click(); await settle();
  expect(workspace.view).toBe('projects');
  id('mobile-grouping-options')!.click(); await settle();
  expect(id('mobile-title')?.querySelector('[data-testid=mobile-grouping-options]')).toBeNull();
  expect(id('mobile-grouping-options')).not.toBeNull();
  // Settings is the header's gear, a 44 px target named for a screen reader; it opens a page with no bar and an arrow back.
  const gear = id('mobile-settings')!;
  expect([gear.getAttribute('aria-label'), gear.title]).toEqual(['Settings', 'Settings']);
  expect(gear.closest('[data-testid=mobile-tabs]')).toBeNull();
  gear.click(); await settle();
  expect(store.page).toBe('settings');
  expect(list()).toBeUndefined();
  expect(id('mobile-search-open')).toBeNull();
  expect(id('mobile-settings')).toBeNull();
  expect(id('mobile-conversations')).toBeNull();
  id('mobile-settings-leave')!.click(); await settle();
  expect(store.page).toBe('chat');
  expect(list()).toBe('Conversations');

  // The magnifier swaps the title for the field; closing it clears the filter.
  expect(id('mobile-search')).toBeNull();
  const rows = () => document.querySelectorAll('.mobile-list [data-thread-id]').length;
  const everything = rows();
  id('mobile-search-open')!.click(); await settle();
  await new Promise(resolve => requestAnimationFrame(resolve));
  const field = id('mobile-search') as HTMLInputElement;
  expect(document.activeElement).toBe(field);
  expect(id('mobile-title')).toBeNull();
  expect(id('mobile-new')).toBeNull();
  field.value = 'no thread is called this'; field.dispatchEvent(new Event('input')); await settle();
  expect(rows()).toBe(0);
  id('mobile-search-close')!.click(); await settle();
  expect(id('mobile-search')).toBeNull();
  expect(rows()).toBe(everything);

  // A row has no menu button to see: a long press, Android's contextmenu, opens its menu.
  const row = document.querySelector<HTMLElement>('.mobile-list [data-thread-id]')!;
  const threadId = row.dataset['threadId'];
  row.querySelector('[data-testid^=mobile-thread-]')!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })); await settle();
  expect(id(`mobile-thread-menu-${threadId}-menu`)?.querySelector('[data-value=rename]')).not.toBeNull();
  // A short first level, Open in a new tab on top, a new title beside Rename, Hide until later by Archive; with no bot to give it to, the move is a row of its own and the path stays on the desktop.
  const menuValues = () => Array.from(id(`mobile-thread-menu-${threadId}-menu`)?.querySelectorAll<HTMLElement>('[data-value]') ?? []).map(item => item.dataset['value']);
  const first = menuValues();
  expect(first).toEqual([
    'open-tab', 'rename', 'retitle', 'pin', 'copy-thread-id', 'copy-thread-link',
    'snooze', 'done', 'archive', 'move', 'delete',
  ]);
  // No panel in a row's menu: the panels have their own door, beside the title.
  expect(menuValues().filter(value => value?.startsWith('kind:'))).toEqual([]);

  // The new thread is the header's neutral "+", out of the bottom bar.
  expect(document.querySelector('[data-testid=mobile-tabs] [data-testid=mobile-new]')).toBeNull();
  id('mobile-new')!.click(); await settle();
  contextMenu.current!.onpick('thread'); contextMenu.current = null; await settle();
  expect(store.draft).not.toBeNull();
  expect(document.querySelector('.mobile-list:not(.covered)')).toBeNull();
  expect(id('mobile-back')).not.toBeNull();
  expect(id('mobile-new')).toBeNull();
});

test('a parent on another machine shows its working sub-agents, counted, and Recent filters what is at work', async () => {
  await onPhone();
  // The phone's own core is not the one the parent runs on: a second machine, not the active one.
  const remoteClient = new FakeClient({ delayMs: 0, coreId: 'fake-builder', coreName: 'Builder' });
  const remote = new Store(); remote.machineId = 'http://builder.test'; remote.visible = false;
  remote.attach(remoteClient); await remote.connect();
  try {
    const parent = remote.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null && t.status === 'idle')!;
    const now = Date.now();
    remote.threads = [
      ...remote.threads.map(t => t.id === parent.id ? { ...t, unread: true, pinned: false, backgroundWork: null } : t),
      { ...parent, id: 'child-1', parentThreadId: parent.id, status: 'running', runningSince: now - 60_000, unread: false },
      { ...parent, id: 'child-2', parentThreadId: parent.id, status: 'queued', runningSince: null, unread: false }
    ];
    workspace.machines = [{ id: 'local', label: 'Local', store }, { id: remote.machineId, label: 'Builder', store: remote }];
    workspace.active = store;
    workspace.view = 'recent';
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    const state = () => document.querySelector<HTMLElement>(`[data-machine-id="${remote.machineId}"][data-thread-id="${parent.id}"] [data-testid=thread-state]`);
    // Recent marks the state, as a computer's Recent row does; the count stays in the tooltip, never written out.
    expect(state()?.dataset['state']).toBe('delegating');
    expect(state()?.textContent).not.toContain('sub-agents');
    // The mark ends the title's own line, as on the desktop, instead of a line of its own under it.
    expect(state()?.parentElement?.classList.contains('headline')).toBe(true);
    expect(state()?.getAttribute('title')).toMatch(/^Waiting on 2 sub-agents/);
    // A child is never a row of its own.
    expect(document.querySelector('[data-thread-id="child-1"]')).toBeNull();

    // Conversations only: the Contacts rows under them land when the contacts load, on in every build.
    const rows = () => [...document.querySelectorAll<HTMLElement>('.mobile-list .row[data-thread-id]')].map(row => row.dataset['threadId']);
    const everything = rows().length;
    expect(everything).toBeGreaterThan(1);
    // The filter lives in the display menu; once on, it is a chip in words under the head, the button keeps its glyph.
    expect(document.querySelector('.mobile-list [data-testid=mobile-at-work]')).toBeNull();
    const count = () => document.querySelector('[data-testid=mobile-filter-chips]')?.textContent?.trim() ?? null;
    expect(count()).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-testid=mobile-grouping-options]')!.click();
    await vi.waitFor(() => expect(document.querySelector('[data-testid=mobile-at-work]')).not.toBeNull());
    const chip = () => document.querySelector<HTMLButtonElement>('[data-testid=mobile-at-work]');
    expect(chip()?.textContent?.trim()).toBe('1 at work');
    expect(chip()?.getAttribute('aria-checked')).toBe('false');
    const measure = vi.spyOn(ListFlip.prototype, 'measure');
    chip()!.click(); await settle();
    expect(chip()?.getAttribute('aria-checked')).toBe('true');
    expect(count()).toBe('Working');
    expect(document.querySelector('[data-testid=mobile-filter-name]')).toBeNull();
    expect(document.querySelector('[data-testid=mobile-filter-count]')).not.toBeNull();
    expect(rows()).toEqual([parent.id]);
    expect(measure).toHaveBeenCalled();

    // Opening the parent and coming Back finds the list still filtered.
    document.querySelector<HTMLButtonElement>(`[data-testid="mobile-thread-${parent.id}"]`)!.click(); await settle();
    expect(document.querySelector('.mobile-list:not(.covered)')).toBeNull();
    // The list stays drawn under the conversation, hidden and out of reach, so Back reveals it instead of building it again.
    // Under another name, so what looks for the list on screen (toasts, Activity's return, tests) never finds it.
    const kept = document.querySelector<HTMLElement>('[data-testid=mobile-list-kept]');
    expect([kept?.inert, kept?.getAttribute('aria-hidden'), kept?.querySelector(`[data-thread-id="${parent.id}"]`) !== null]).toEqual([true, 'true', true]);
    document.querySelector<HTMLButtonElement>('[data-testid=mobile-back]')!.click(); await settle();
    expect(count()).toBe('Working');
    expect(rows()).toEqual([parent.id]);

    // The Projects list reads the same store: the same pulsing subagent chip and clock there. Back in Recent, the filter holds.
    workspace.view = 'projects'; await settle();
    expect(state()?.dataset['state']).toBe('delegating');
    expect(state()?.closest('[data-testid=mobile-row]')?.querySelector('[data-testid=thread-wait]')).toBeNull();
    expect(state()?.querySelector('.work-ring')).toBeNull();
    expect(state()?.querySelector('[data-testid=thread-elapsed]')?.textContent).toMatch(/^1m/);
    const chipEl = state()?.querySelector<HTMLElement>('[data-testid=thread-subagents]');
    expect(chipEl?.dataset['count']).toBe('2');
    expect(chipEl?.classList.contains('pulse')).toBe(true);
    expect(state()?.getAttribute('title')).toContain('Waiting on 2 sub-agents');
    workspace.view = 'recent'; await settle();
    expect(count()).toBe('Working');
    expect(rows()).toEqual([parent.id]);

    // The last sub-agent ends: the radar, the chip and its filter go. The parent was read when opened, so nothing replaces the radar.
    for (const row of remote.threads) if (row.parentThreadId === parent.id) { row.status = 'idle'; row.runningSince = null; }
    await settle();
    expect(document.querySelector(`[data-thread-id="${parent.id}"]`)).not.toBeNull();
    expect(state()).toBeNull();
    expect(count()).toBeNull();
    expect(rows().length).toBe(everything);
  } finally {
    remote.detach(); remoteClient.close();
  }
});

test("a contact's page opened from the list leaves for a conversation on the chat screen, and Back returns to the list", async () => {
  everyQueryMatches();
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  // What the contact's row under the projects does.
  store.showHome('core-chris'); await settle();
  expect(document.querySelector('.mobile-list:not(.covered)')).toBeNull();

  await store.open(store.threadsOf('p-boite').find(thread => !thread.archived && !thread.incognito)!.id); await settle();
  expect([store.page, store.openThread?.projectId]).toEqual(['chat', 'p-boite']);
  expect(document.querySelector('.mobile-list:not(.covered)')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=mobile-back]')!.click(); await settle();
  expect(document.querySelector('.mobile-list:not(.covered)')).not.toBeNull();
});

test("a project header's menu starts a thread there and leaves the list for its composer", async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const group = document.querySelector<HTMLElement>('[data-testid=mobile-project-group][data-project-id=p-boite]')!;
  group.querySelector<HTMLButtonElement>('[data-testid=mobile-project-menu]')!.click(); await settle();
  expect(contextMenu.current?.items.map(item => item.id)).toContain('new');
  contextMenu.current!.onpick('new'); await settle();
  // The draft was made, yet the list stayed over it.
  expect(store.draft?.projectId).toBe('p-boite');
  expect(document.querySelector('.mobile-list:not(.covered)')).toBeNull();
});

test("with two machines the gear names the machine on the threads list only: Activity gathers every machine", async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }, { id: 'pc', label: 'PC', store: new Store() }]; workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  // One row: the gear names the machine in its label, no dot for a machine in reach, no line of its own.
  const gear = document.querySelector<HTMLElement>('[data-testid=mobile-settings]')!;
  expect(gear.getAttribute('aria-label')).toBe('Settings, Local');
  expect(gear.querySelector('.dot')).toBeNull();
  expect(gear.parentElement?.dataset['testid']).toBe('mobile-header');
  expect(document.querySelector('[data-testid=mobile-connection]')).toBeNull();
  await unmount(mounted);
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  expect(document.querySelector('[data-testid=mobile-settings]')?.getAttribute('aria-label')).toBe('Settings');
  expect(document.querySelector('[data-testid=mobile-settings] .dot')).toBeNull();
});

test("the team's news closes Activity, under Needs you, and marks its tab with a dot, never a number; the header keeps no megaphone", async () => {
  // No contact's ask (`contactNotice=0`): once the conversations are cleared, nothing waits.
  history.replaceState(null, '', '/?announcements=seed&contactNotice=0');
  try {
    await onPhone();
    workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
    await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=mobile-list] [data-testid=announcement]')).toHaveLength(2); });
    expect(document.querySelector('[data-testid=mobile-header] [data-testid=nav-announcements]')).toBeNull();
    // The news section comes last, after what waits on the user.
    const news = document.querySelector('[data-testid=activity-news]')!;
    const needs = document.querySelector<HTMLElement>('[data-testid=activity-needs]')!;
    expect(news.compareDocumentPosition(needs) & Node.DOCUMENT_POSITION_PRECEDING).toBeTruthy();
    // The tab's number is what waits, the news left out of it, and its dot keeps back while that number shows.
    const tab = () => document.querySelector<HTMLElement>('[data-testid=mobile-activity]')!;
    const dot = () => tab().querySelector('[data-testid=activity-news-dot]');
    const badge = () => tab().querySelector('[data-testid=mobile-activity-waiting]')?.textContent ?? null;
    expect(badge()).toBe(needs.dataset.count);
    expect(dot()).toBeNull();
    store.threads = [];
    await settle();
    expect(badge()).toBeNull();
    expect(dot()).not.toBeNull();
    expect(document.getElementById(tab().getAttribute('aria-describedby')!)!.textContent).toBe('News from Boite, 2 unread');
    // Opening a card shows its whole text; dismissing it clears only that one: the dot stays for the other.
    document.querySelector<HTMLElement>('[data-testid=announcement][data-id=seed-release] [data-testid=announcement-open]')!.click();
    await settle();
    expect(document.querySelector('[data-testid=announcement][data-id=seed-release] [data-testid=announcement-body]')!.textContent).toContain('\n');
    document.querySelector<HTMLElement>('[data-testid=announcement][data-id=seed-release] [data-testid=announcement-dismiss]')!.click();
    await vi.waitFor(async () => { await settle(); expect(announcements.unread).toBe(1); });
    expect(dot()).not.toBeNull();
    expect(document.querySelectorAll('[data-testid=mobile-list] [data-testid=announcement]')).toHaveLength(1);
  } finally {
    announcements.follow(null, false);
    history.replaceState(null, '', '/');
  }
});

test('Move to Done under a search clears the finished threads it lists and leaves the news the search hides', async () => {
  history.replaceState(null, '', '/?announcements=seed&contactNotice=0');
  try {
    await onPhone();
    const done = store.threads.find(thread => thread.id === 't-trace')!;
    store.threads = store.threads.map(thread => thread === done ? { ...thread, status: 'idle', unread: true, agentDoneAt: 1, backgroundWork: null, backgroundWait: null } : thread);
    workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
    const calls = vi.spyOn(client, 'call');
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
    await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2); });
    document.querySelector<HTMLElement>('[data-testid=mobile-search-open]')!.click(); await settle();
    const field = document.querySelector<HTMLInputElement>('[data-testid=mobile-search]')!;
    field.value = done.title; field.dispatchEvent(new Event('input')); await settle();
    expect(document.querySelector('[data-testid=activity-news]')).toBeNull();
    expect(document.querySelector('[data-testid=activity-mark-all-read]')).toBeNull();
    document.querySelector<HTMLElement>('[data-testid=activity-mark-finished]')!.click();
    await vi.waitFor(() => expect(calls).toHaveBeenCalledWith('threads.markRead', expect.objectContaining({ threadId: done.id })));
    await settle();
    expect(calls.mock.calls.some(([method]) => method === 'announcements.markRead')).toBe(false);
    expect((await client.call('announcements.list', {})).items.filter(item => !item.read)).toHaveLength(2);
  } finally {
    announcements.follow(null, false);
    history.replaceState(null, '', '/');
  }
});

test('with nothing but the news in Activity, Mark news as read dismisses every card', async () => {
  history.replaceState(null, '', '/?announcements=seed&contactNotice=0');
  try {
    await onPhone();
    store.threads = [];
    workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
    const calls = vi.spyOn(client, 'call');
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
    await vi.waitFor(async () => { await settle(); expect(document.querySelectorAll('[data-testid=announcement]')).toHaveLength(2); });
    expect(document.querySelector('[data-testid=activity-empty]')).not.toBeNull();
    const button = document.querySelector<HTMLElement>('[data-testid=activity-news] [data-testid=activity-mark-all-read]')!;
    expect(document.querySelectorAll('[data-testid=activity-mark-all-read]')).toHaveLength(1);
    button.click();
    await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=activity-news]')).toBeNull(); });
    expect(calls).toHaveBeenCalledWith('announcements.markRead', { ids: ['seed-release', 'seed-warning'] });
  } finally {
    announcements.follow(null, false);
    history.replaceState(null, '', '/');
  }
});

test("a project header names another machine as a place once two are connected, and an unreachable one's state once, in a line with Reconnect", async () => {
  await onPhone();
  const remoteClient = new FakeClient({ delayMs: 0, coreId: 'fake-builder', coreName: 'Builder' });
  const remote = new Store(); remote.machineId = 'http://builder.test'; remote.visible = false;
  remote.attach(remoteClient); await remote.connect();
  try {
    workspace.machines = [{ id: 'local', label: 'Local', store }, { id: remote.machineId, label: 'Builder', store: remote }];
    workspace.active = store;
    workspace.view = 'projects';
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    const host = () => document.querySelector<HTMLElement>(`[data-testid=mobile-project-group][data-machine-id="${remote.machineId}"] [data-testid=mobile-project-host]`);
    expect(host()?.textContent).toBe('on Builder');
    expect(document.querySelector('[data-testid=mobile-project-group][data-machine-id="local"] [data-testid=mobile-project-host]')?.textContent).toBe('on Local');
    expect(host()?.querySelector('[data-testid=machine-away]')).toBeNull();
    expect(host()?.classList.contains('offline')).toBe(false);
    const reconnect = () => document.querySelector<HTMLButtonElement>(`[data-testid=mobile-project-group][data-machine-id="${remote.machineId}"] [data-testid=project-reconnect]`);
    expect(reconnect()).toBeNull();
    const line = () => document.querySelector<HTMLElement>(`[data-testid=mobile-project-group][data-machine-id="${remote.machineId}"] [data-testid=project-offline]`);
    expect(line()).toBeNull();
    expect(host()?.classList.contains('dim')).toBe(false);
    // Retrying a dropped link: the name dims, no offline line yet.
    remote.connection = 'connecting'; await settle();
    expect(host()?.classList.contains('dim')).toBe(true);
    expect(line()).toBeNull();
    remote.connection = 'closed'; await settle();
    // The state said once under the name, with its next step on that same line.
    expect(line()?.textContent).toContain('Builder is offline');
    expect(line()?.querySelector('[data-testid=project-reconnect]')?.textContent).toBe('Reconnect');
    reconnect()!.click();
    await vi.waitFor(() => expect(remote.connection).toBe('ready'));
    await settle();
    expect(reconnect()).toBeNull();
    remote.connection = 'closed'; await settle();
    // Out of reach: the name keeps its place, with no Offline chip repeating the line under it.
    expect(host()?.textContent).toBe('on Builder');
    expect(host()?.querySelector('[data-testid=machine-away]')).toBeNull();
  } finally {
    remote.detach(); remoteClient.close();
  }
});

test("a subagent's conversation on a phone has one back arrow, and it returns to the thread that started it", async () => {
  await onPhone();
  const parent = store.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null && t.status === 'idle')!;
  const child = (await client.call('delegation.spawn', { threadId: parent.id, task: 'Audit the edge cases', requestId: 'phone-back' })).thread;
  await vi.waitFor(() => expect(store.threads.some(t => t.id === child.id)).toBe(true));
  workspace.machines = [{ id: 'local', label: 'Local', store }];
  workspace.active = store;
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'chat' } });
  await store.open(child.id); await settle();
  expect(store.openThread?.id).toBe(child.id);
  const backs = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=mobile-header] button.back, [data-testid=delegation-back-parent]')];
  expect(backs.length).toBe(1);
  expect(backs[0]!.dataset['testid']).toBe('delegation-back-parent');
  expect(document.querySelector('[data-testid=mobile-back]')).toBeNull();
  backs[0]!.click(); await settle();
  expect(store.openThread?.id).toBe(parent.id);
  expect(document.querySelector('[data-testid=delegation-back-parent]')).toBeNull();
  expect(document.querySelector('[data-testid=mobile-back]')).not.toBeNull();
});

test('a phone opened on a machine with no AI keeps its Back to the list, where the other machine\'s threads are', async () => {
  everyQueryMatches();
  // The phone paired to a machine with no AI, beside one that has threads.
  client = new FakeClient({ delayMs: 0, uninstalled: true, principal: 'session' });
  store = new Store(); store.attach(client); await store.connect();
  const otherClient = new FakeClient({ delayMs: 0 });
  const other = new Store(); other.attach(otherClient); await other.connect();
  try {
    workspace.machines = [{ id: 'm3', label: 'm3', store }, { id: 'm1', label: 'm1', store: other }];
    workspace.active = store;
    store.startDraft();
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'chat' } });
    await settle();
    // The first run's header: the machine named, no thread heading.
    expect(document.querySelector('[data-testid=mobile-connection]')?.textContent).toContain('m3');
    expect(document.querySelector('[data-testid=mobile-title]')).toBeNull();
    const back = document.querySelector<HTMLButtonElement>('[data-testid=mobile-back]');
    expect(back).not.toBeNull();
    back!.click(); await settle();
    expect(document.querySelector('[data-testid=mobile-list]:not(.covered)')?.getAttribute('aria-label')).toBe('Conversations');
    const row = other.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null)!;
    expect(document.querySelector(`[data-testid=mobile-row][data-thread-id="${row.id}"]`)).not.toBeNull();
  } finally {
    other.detach(); otherClient.close();
  }
});

test("a tap on a project's header folds it as the sidebar does, and the fold outlives a restart", async () => {
  everyQueryMatches();
  const { projectView } = await import('../lib/project-view.svelte');
  const order = projectView.order;
  client = new FakeClient({ delayMs: 0 });
  store = new Store(); store.attach(client); await store.connect();
  const thread = store.threadsOf('p-boite').find(t => !t.parentThreadId)!;
  store.threads = store.threads.map(t => t.id === thread.id ? { ...t, status: 'error' } : t);
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  projectView.order = 'manual';
  try {
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    const group = () => document.querySelector<HTMLElement>('[data-testid=mobile-project-group][data-project-id=p-boite]')!;
    const toggle = () => group().querySelector<HTMLButtonElement>('[data-testid=mobile-project-toggle]')!;
    const body = () => document.getElementById(toggle().getAttribute('aria-controls')!)!;
    expect(toggle().getAttribute('aria-expanded')).toBe('true');
    expect(body().inert).toBe(false);
    expect(body().querySelector(`[data-thread-id="${thread.id}"]`)).not.toBeNull();
    expect(group().querySelector('[data-testid=project-rollup]')).toBeNull();

    expect(group().querySelector('[data-testid=project-thread-count]')).toBeNull();

    toggle().click(); await settle();
    // The same fold as the desktop's: the store's, not a second one for the phone.
    expect(store.isCollapsed('p-boite')).toBe(true);
    expect(toggle().getAttribute('aria-expanded')).toBe('false');
    expect(body().inert).toBe(true);
    expect(body().classList.contains('open')).toBe(false);
    expect(group().querySelector('[data-testid=project-thread-count]')?.textContent).toBe(String(store.threadsOf('p-boite').length));
    const total = group().querySelector('[data-testid=project-thread-count]');
    expect(total?.parentElement).toBe(toggle());
    expect(total?.previousElementSibling).toBe(toggle().querySelector('.name'));
    // Folded, the head still says what needs the user: its count of threads that need the user, with their state named.
    const waiting = group().querySelector<HTMLElement>('[data-testid=project-waiting-count]');
    expect(waiting?.dataset.state).toBeTruthy();
    expect(waiting?.getAttribute('aria-label')).toBeTruthy();
    expect(store.isCollapsed('p-notes')).toBe(false);

    // The order and project menus beside the name open their own menus and leave the fold alone.
    group().querySelector<HTMLButtonElement>('[data-testid=mobile-project-order]')!.click(); await settle();
    expect(document.querySelector('[data-testid=mobile-project-order-menu]')).not.toBeNull();
    group().querySelector<HTMLButtonElement>('[data-testid=mobile-project-order]')!.click(); await settle();
    group().querySelector<HTMLButtonElement>('[data-testid=mobile-project-menu]')!.click(); await settle();
    expect(contextMenu.current?.items.map(item => item.id)).toContain('new');
    contextMenu.current = null; await settle();
    expect(store.isCollapsed('p-boite')).toBe(true);

    // A search lists the matches of a folded project, then the fold comes back with the search cleared.
    document.querySelector<HTMLButtonElement>('[data-testid=mobile-search-open]')!.click(); await settle();
    const search = document.querySelector<HTMLInputElement>('[data-testid=mobile-search]')!;
    search.value = thread.title; search.dispatchEvent(new Event('input', { bubbles: true })); await settle();
    expect(body().inert).toBe(false);
    expect(body().querySelector(`[data-thread-id="${thread.id}"]`)).not.toBeNull();
    expect(toggle().disabled).toBe(true);
    expect(group().querySelector('[data-testid=project-thread-count]')).toBeNull();
    search.value = ''; search.dispatchEvent(new Event('input', { bubbles: true })); await settle();
    expect(toggle().getAttribute('aria-expanded')).toBe('false');

    // A new start of the app finds it folded: only this device's storage carried it.
    await unmount(mounted); mounted = undefined; store.detach(); client.close();
    client = new FakeClient({ delayMs: 0 });
    store = new Store(); store.attach(client); await store.connect();
    workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    expect(toggle().getAttribute('aria-expanded')).toBe('false');
    toggle().click(); await settle();
    expect(toggle().getAttribute('aria-expanded')).toBe('true');
    expect(body().inert).toBe(false);
    expect(store.collapsedProjects).toEqual([]);
  } finally { projectView.order = order; }
});

test('a machine out of reach keeps its projects\' count of what needs the user, the count Activity\'s tab shows', async () => {
  await onPhone();
  const thread = store.threadsOf('p-boite').find(t => !t.parentThreadId)!;
  store.threads = store.threads.map(t => t.id === thread.id ? { ...t, status: 'error' } : t);
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const counts = () => ({
    card: Number(document.querySelector<HTMLElement>('[data-testid=mobile-project-group][data-project-id=p-boite] [data-testid=project-waiting-count]')?.dataset.count ?? 0),
    tab: Number(document.querySelector('[data-testid=mobile-activity-waiting]')?.textContent ?? 0)
  });
  const reached = counts();
  expect(reached.card).toBeGreaterThan(0);
  store.connection = 'closed';
  await settle();
  expect(document.querySelector('[data-testid=mobile-project-group][data-project-id=p-boite]')).not.toBeNull();
  // The conversations' count stays; a contact's ask, which Contacts (on in every build) add to the tab, is read live
  // and leaves it with the connection. Only p-boite has a conversation waiting here.
  expect(counts()).toEqual({ card: reached.card, tab: reached.card });
});

test('the Mochis search lent to the header carries no thread display options, though the thread list was the last screen', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  store.page = 'agents';
  const release = tabHeader.lend({ searchLabel: 'Search mochis', searchTestid: 'agents-search-toggle', create: null });
  try {
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=agents-search-toggle]')!.click(); await settle();
    expect(document.querySelector('[data-testid=mobile-search]')).not.toBeNull();
    expect(document.querySelector('[data-testid=mobile-grouping-options]')).toBeNull();
  } finally { release(); store.page = 'chat'; }
});

test('a phone\'s Recent heads its rows by day as the sidebar does; a project card keeps none', async () => {
  await onPhone();
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const listed = store.threads.filter(t => !t.parentThreadId && !t.archived && t.projectId !== null);
  store.threads = store.threads.map(t => {
    const index = listed.indexOf(t);
    return index < 0 ? t : { ...t, pinned: false, lastUserMessageAt: today.getTime() + (index % 2 ? -6 : 6) * 3_600_000 - index * 1000 };
  });
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.view = 'recent';
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const heads = () => [...document.querySelectorAll('.mobile-list [data-testid=list-day]')].map(head => head.textContent?.trim());
  expect(heads()).toEqual(['Today', 'Yesterday']);
  workspace.view = 'projects';
  await settle();
  expect(heads()).toEqual([]);
  // Isolate a reorder inside one project from a change in the order of the projects.
  workspace.view = 'recent';
  store.threads = store.threads.map(t => t.projectId === null ? t : { ...t, projectId: listed[0]!.projectId });
  await settle();
  const measure = vi.spyOn(ListFlip.prototype, 'measure');
  const latest = listed[0]!, older = listed[1]!;
  const bump = async (id: string, offset: number) => {
    store.threads = store.threads.map(t => t.id === id ? { ...t, lastUserMessageAt: today.getTime() + offset } : t);
    await settle();
  };
  await bump(latest.id, 7 * 3_600_000);
  expect(measure).not.toHaveBeenCalled();
  await bump(older.id, 8 * 3_600_000);
  expect(document.querySelector<HTMLElement>('[data-testid=mobile-row]')?.dataset.threadId).toBe(older.id);
  expect(measure).toHaveBeenCalled();
});

test('a phone\'s Recent and Activity slide whenever the drawn rows change place, the threads\' own order unchanged', async () => {
  await onPhone();
  const today = new Date(); today.setHours(0, 0, 0, 0);
  const [source] = store.threads.filter(t => !t.parentThreadId && !t.archived && t.projectId !== null);
  const at = (hours: number) => today.getTime() + hours * 3_600_000;
  const row = (id: string, hours: number, patch: Partial<ThreadSummary> = {}): ThreadSummary => ({ ...source!, id: id as ThreadSummary['id'], title: id, pinned: false, unread: false, openQuestions: 0,
    backgroundWork: null, backgroundWait: null, pullRequestWatches: [], agentDoneAt: null, status: 'idle', createdAt: at(hours), updatedAt: at(hours), lastUserMessageAt: at(hours), ...patch });
  const drawn = () => [...document.querySelectorAll<HTMLElement>('.mobile-list [data-window-key]')].map(each => each.dataset['windowKey']);
  const threads = () => [...document.querySelectorAll<HTMLElement>('.mobile-list [data-testid=mobile-row]')].map(each => each.dataset['threadId']);
  const change = async (id: string, patch: Partial<ThreadSummary>) => { store.threads = store.threads.map(t => t.id === id ? { ...t, ...patch } : t); await settle(); };
  store.threads = [row('first', 8), row('second', 7), row('older', -6)];
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.view = 'recent';
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const measure = vi.spyOn(ListFlip.prototype, 'measure');
  let before = drawn();
  const moved = async (id: string, patch: Partial<ThreadSummary>, order: string[]) => {
    measure.mockClear();
    await change(id, patch);
    expect(threads()).toEqual(order);
    expect(drawn()).not.toEqual(before);
    expect(measure).toHaveBeenCalled();
    before = drawn();
  };
  // A pin takes the top row over the day head; its thread was first already.
  await moved('first', { pinned: true }, ['first', 'second', 'older']);
  // The last row joins today: its day head goes, and nothing passes anything.
  await moved('older', { lastUserMessageAt: at(1) }, ['first', 'second', 'older']);
  await unmount(mounted!);

  // The answered question leaves Needs you for the updates, between the same neighbours.
  store.threads = [row('asking', 8, { status: 'waiting', openQuestions: 1 }), row('failed', 7, { status: 'error', unread: true }), row('done', 6, { unread: true, agentDoneAt: at(6) })];
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const places = () => [...document.querySelectorAll<HTMLElement>('.mobile-list .feed-tiles')].map(list => [...list.querySelectorAll<HTMLElement>('[data-testid=mobile-row]')].map(each => each.dataset['threadId']));
  expect(places()).toEqual([['asking', 'failed'], ['done']]);
  measure.mockClear();
  await change('failed', { status: 'idle', agentDoneAt: at(7) });
  expect(places()).toEqual([['asking'], ['failed', 'done']]);
  expect(measure).toHaveBeenCalled();
});

test('a phone\'s project card slides its rows when one joins or leaves its Working group or its quiet fold', async () => {
  await onPhone();
  const now = Date.now(), source = store.threadsOf('p-boite').find(t => !t.parentThreadId)!;
  const card = Array.from({ length: 8 }, (_, index) => ({ ...source, id: `slide-${index}` as ThreadSummary['id'], title: `Slide ${index}`, pinned: false, unread: false,
    openQuestions: 0, backgroundWork: null, backgroundWait: null, pullRequestWatches: [], status: index < 2 ? 'running' as const : 'idle' as const, createdAt: now - index * 60_000, updatedAt: now - index * 60_000, lastUserMessageAt: now - index * 60_000 }));
  store.threads = [...store.threads.filter(t => t.projectId !== source.projectId), ...card];
  const change = async (id: string, patch: Partial<ThreadSummary>) => { store.threads = store.threads.map(t => t.id === id ? { ...t, ...patch } : t); await settle(); };
  const rows = () => [...document.querySelectorAll<HTMLElement>('[data-project-id=p-boite] [data-testid=mobile-row]')].map(row => row.dataset.threadId);
  const grouping = recentPreferences.groupWorking;
  try {
    recentPreferences.groupWorking = true;
    projectThreadView.quiet = [];
    workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
    workspace.setView('projects');
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
    await settle();
    expect(rows()).toEqual(['slide-2', 'slide-3', 'slide-4']);
    const measure = vi.spyOn(ListFlip.prototype, 'measure');
    // A turn that streams on moves nothing.
    await change('slide-0', { updatedAt: now + 1000 });
    expect(measure).not.toHaveBeenCalled();
    // The other turn keeps the project at work and the order as it was: only the row's group changes.
    await change('slide-1', { status: 'idle' });
    expect(rows()).toEqual(['slide-1', 'slide-2', 'slide-3']);
    expect(measure).toHaveBeenCalled();
    measure.mockClear();
    await change('slide-5', { unread: true });
    expect(rows()).toEqual(['slide-1', 'slide-2', 'slide-3', 'slide-4', 'slide-5']);
    expect(measure).toHaveBeenCalled();
  } finally { recentPreferences.groupWorking = grouping; }
});

test('on a phone a thread hidden until later leaves Recent and Activity for the Recent fold, until it is shown again', async () => {
  await onPhone();
  const thread = store.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null && !t.incognito && !t.agentSessionId)!;
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('recent');
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const row = () => document.querySelector<HTMLElement>(`[data-testid=mobile-row][data-thread-id="${thread.id}"]`);
  expect(row()).not.toBeNull();
  expect(await snoozeThread(store, thread.id, Date.now() + 3_600_000)).toBe(true);
  // The row follows the core's thread.updated, sent before its answer.
  await vi.waitFor(async () => { await settle(); expect(row()).toBeNull(); });
  document.querySelector<HTMLButtonElement>('[data-testid=recent-snoozed-toggle]')!.click(); await settle();
  expect(row()?.closest('[data-testid=recent-snoozed]')).not.toBeNull();
  expect(row()?.querySelector('[data-testid=thread-snoozed]')?.textContent).toMatch(/^Back /);
  expect(await snoozeThread(store, thread.id, null)).toBe(true);
  await vi.waitFor(async () => { await settle(); expect(document.querySelector('[data-testid=recent-snoozed]')).toBeNull(); });
  expect(row()?.closest('[data-testid=recent-snoozed]') ?? null).toBeNull();
  expect(row()).not.toBeNull();
});

test('a conversation archived or marked done while read leaves the phone on its list, not on an empty new conversation', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  const thread = store.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null && t.status === 'idle')!;
  await store.open(thread.id);
  let screen: 'chat' | 'threads' | 'activity' = 'chat';
  const props = { store, get screen() { return screen; }, set screen(next) { screen = next; } };
  mounted = mount(MobileNavigation, { target: document.body, props });
  await settle();
  expect(screen).toBe('chat');
  // Another conversation opened stays on screen.
  const other = store.threads.find(t => t.id !== thread.id && !t.parentThreadId && !t.archived && t.projectId !== null)!;
  await store.open(other.id);
  await settle();
  expect(store.openThread?.id).toBe(other.id);
  expect(screen).toBe('chat');
  await store.archive(other.id);
  await settle();
  expect([store.openThread?.id === other.id, store.threads.some(t => t.id === other.id)]).toEqual([false, false]);
  expect(screen).toBe('threads');
});

test('Search all opens the whole search on the words typed in the list filter, from Threads and from Activity', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  for (const screen of ['threads', 'activity'] as const) {
    mounted = mount(MobileNavigation, { target: document.body, props: { store, screen } });
    await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=mobile-search-open]')!.click(); await settle();
    const field = document.querySelector<HTMLInputElement>('[data-testid=mobile-search]')!;
    field.value = 'orchard'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
    document.querySelector<HTMLButtonElement>('[data-testid=mobile-global-search]')!.click(); await settle();
    expect(store.paletteOpen).toBe(true);
    expect(takePaletteKeys().text).toBe('orchard');
    expect(document.querySelector('[data-testid=mobile-search]')).toBeNull();
    store.paletteOpen = false;
    await unmount(mounted); mounted = undefined;
  }
});

test('the phone Filter sheet sorts projects, says under each switch what it does, and closes once the focus leaves it', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.setView('projects');
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const button = document.querySelector<HTMLButtonElement>('[data-testid=mobile-grouping-options]')!;
  button.click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=mobile-grouping-options-menu]')).not.toBeNull());
  await settle();
  const menu = document.querySelector<HTMLElement>('[data-testid=mobile-grouping-options-menu]')!;
  const sort = menu.querySelector<HTMLElement>('[data-testid=mobile-project-sort]');
  expect([...sort?.querySelectorAll('[role=radio]') ?? []].map(radio => radio.textContent?.trim())).toEqual(['Last activity', 'Custom order']);
  expect([...menu.querySelectorAll('[data-testid=display-switch-line]')].map(line => line.textContent)).toEqual([
    'Folds conversations at work', 'Lists conversations marked done', 'Folds projects at rest',
  ]);
  // Tab past the last row: the focus lands outside, and the sheet goes with it.
  const outside = document.body.appendChild(document.createElement('button'));
  const last = [...menu.querySelectorAll<HTMLButtonElement>('button')].at(-1)!;
  last.focus();
  outside.focus(); await settle();
  expect(button.getAttribute('aria-expanded')).toBe('false');
});

test("a phone's Recent names each row's project in words, even when every row is in one project", async () => {
  await onPhone();
  const thread = store.threads.find(t => !t.parentThreadId && !t.archived && t.projectId !== null)!;
  const project = store.projects.find(p => p.id === thread.projectId)!;
  // One project and no repeated title: the rows alone used to carry its one-letter tile only.
  store.threads = store.threads.filter(t => t.projectId === project.id && !t.parentThreadId).map((t, index) => ({ ...t, title: `Thread ${index}` }));
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  workspace.view = 'recent';
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } });
  await settle();
  const rows = [...document.querySelectorAll<HTMLElement>('.mobile-list [data-testid=mobile-row]')];
  expect(rows.length).toBeGreaterThan(0);
  for (const row of rows) expect(row.querySelector('[data-testid=mobile-row-where]')?.textContent).toContain(projectName(project));
});

test('Activity on a phone filters requests and offers to read just the finished threads', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  store.threads = store.threads.map(thread => thread.id === 't-descriptors'
    ? { ...thread, status: 'idle', unread: true, agentDoneAt: 1, backgroundWork: null, backgroundWait: null } : thread);
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const pick = (kind: string) => document.querySelector<HTMLButtonElement>(`[data-testid=activity-filter][data-kind=${kind}]`)!.click();
  const finished = () => document.querySelector<HTMLButtonElement>('[data-testid=activity-mark-finished]');
  pick('question');
  await settle();
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=mobile-row]')].map(row => row.dataset.threadId)).toEqual(['t-scheduler']);
  expect(finished()).toBeNull();
  pick('all');
  await settle();
  expect(finished()?.textContent).toBe('Move to Done (1)');
});

test('the phone failure filter includes an idle parent with a failed sub-agent', async () => {
  await onPhone();
  workspace.machines = [{ id: 'local', label: 'Local', store }]; workspace.active = store;
  const parent = { ...store.threads.find(t => t.id === 't-trace')!, id: 'idle-parent', status: 'idle' as const, unread: false };
  store.threads = [...store.threads, parent, { ...parent, id: 'failed-child', status: 'error', unread: true, parentThreadId: parent.id }];
  mounted = mount(MobileNavigation, { target: document.body, props: { store, screen: 'activity' } });
  await settle();
  const failed = document.querySelector<HTMLButtonElement>('[data-testid=activity-filter][data-kind=failed]');
  expect(failed?.querySelector('.n')?.textContent).toBe('1');
  failed!.click();
  await settle();
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=mobile-row]')].map(row => row.dataset.threadId)).toEqual([parent.id]);
});
