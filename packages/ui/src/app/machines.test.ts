import { experimentOn } from '../lib/experiments.svelte';
import { expect, vi } from 'vitest';
import { flushSync } from 'svelte';
import { type RpcMethodName } from '@boite/contracts';
import { store } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { machineFilter } from '../lib/machine-filter.svelte';
import { openArchived } from '../lib/archived-view.svelte';
import { projectMenu } from '../lib/project-menu';
import { limitsKey } from '../lib/notify';
import { mountOnFake, query, test, waitFor } from '../test/app';
import { mockPhoneViewport } from '../test/phone-width';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

test('the default machine is followed outside settings, and a follower names it above its pages and stars what it keeps', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  await store.client!.call('brain.configure', { path: '/home/user/source-brain', enabled: false });
  await remote.store.client!.call('brain.configure', { path: '/home/user/target-brain', enabled: false });
  await remote.store.client!.call('settings.set', { warmProcessMinutes: 3, agentCpuCapPercent: 35 });
  await store.client!.call('settings.set', { asyncQuestions: false, warmProcessMinutes: 9, agentCpuCapPercent: 85 });
  store.showSettings('machines');
  // The page groups the connected machines, then offers a default machine for the group.
  await waitFor(() => remote.store.group?.cores.length === 2 && document.querySelector('[data-testid=group-home-pick]') !== null);
  const home = store.group!.self;
  query<HTMLButtonElement>('[data-testid=group-home-pick]').click();
  flushSync();
  query<HTMLElement>(`[data-testid=group-home-pick-menu] [data-value="${home}"]`).click();
  await waitFor(() => remote.store.settings?.asyncQuestions === false);
  expect(remote.store.group?.settingsHome).toBe(home);
  expect(document.querySelector('[data-testid=confirm-ok]')).toBeNull();
  expect(remote.store.settings).toMatchObject({ warmProcessMinutes: 3, agentCpuCapPercent: 35 });
  store.showChat();
  await store.client!.call('settings.set', { asyncQuestions: true });
  await store.client!.call('keybindings.set', { command: 'terminal', chord: 'Ctrl+Shift+J' });
  await waitFor(() => remote.store.settings?.asyncQuestions === true && remote.store.keybindings?.bindings.terminal === 'ctrl+shift+j');
  const brain = await store.client!.call('brain.status', {});
  await store.client!.call('brain.configure', { ...brain.config, boiteGuide: false });
  await waitFor(() => workspace.settingsSync.reports[remote.id]?.report.brain === 'copied');
  await vi.waitFor(async () => expect((await remote.store.client!.call('brain.status', {})).config).toMatchObject({ path: '/home/user/target-brain', boiteGuide: false }));
  // Missed changes catch up when the follower reconnects.
  remote.store.connection = 'closed';
  flushSync();
  await store.client!.call('settings.set', { asyncQuestions: false });
  remote.store.connection = 'ready';
  flushSync();
  await waitFor(() => remote.store.settings?.asyncQuestions === false);
  expect(remote.store.settings).toMatchObject({ warmProcessMinutes: 3, agentCpuCapPercent: 35 });

  // The follower's settings, picked above the page: the window stays on its own machine.
  store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null);
  expect(document.querySelector('[data-testid=settings-is-home]')).not.toBeNull();
  query<HTMLButtonElement>('[data-testid=settings-machine]').click();
  flushSync();
  query<HTMLElement>(`[data-testid=settings-machine-menu] [data-value="${remote.id}"]`).click();
  await waitFor(() => document.querySelector('[data-testid=settings-follows]') !== null);
  expect(workspace.active).toBe(store);
  expect(document.querySelector('[data-testid=sync-mark]')).toBeNull();
  // A setting changed there stays there, starred, whatever the default machine does next.
  const short = store.settings?.shortAnswers ?? true;
  query<HTMLInputElement>('[data-testid=setting-short-answers]').click();
  await waitFor(() => remote.store.settings?.shortAnswers === !short && remote.store.settings?.syncOverrides?.includes('shortAnswers') === true);
  expect(store.settings?.shortAnswers ?? true).toBe(short);
  await waitFor(() => document.querySelector('[data-testid=sync-mark][data-key=shortAnswers]') !== null);
  await store.client!.call('settings.set', { shortAnswers: short, muteAgents: false });
  await waitFor(() => remote.store.settings?.muteAgents === false);
  expect(remote.store.settings?.shortAnswers).toBe(!short);
  // The star gives it back to the default machine.
  query<HTMLButtonElement>('[data-testid=sync-mark][data-key=shortAnswers]').click();
  await waitFor(() => remote.store.settings?.shortAnswers === short && document.querySelector('[data-testid=sync-mark]') === null);
  expect(remote.store.settings?.syncOverrides).toEqual([]);

  // No default machine any more: nothing follows.
  store.showSettings('machines');
  await waitFor(() => document.querySelector('[data-testid=group-home-pick]') !== null);
  query<HTMLButtonElement>('[data-testid=group-home-pick]').click();
  flushSync();
  query<HTMLElement>('[data-testid=group-home-pick-menu] [data-value=none]').click();
  await waitFor(() => remote.store.group?.settingsHome === undefined);
  await store.client!.call('settings.set', { asyncQuestions: true });
  await new Promise(resolve => setTimeout(resolve, 300));
  expect(remote.store.settings?.asyncQuestions).toBe(false);
});

test('background compaction turns on for the machine picked above it, not the window\'s', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  store.showSettings('experiments');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null && document.querySelector('[data-testid=experiment-background-compaction]') !== null);
  const bar = query('[data-testid=settings-machine-bar]');
  expect(document.querySelectorAll('[data-testid=settings-machine-bar]')).toHaveLength(1);
  expect(bar.compareDocumentPosition(query('[data-testid=experiment-background-compaction]')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  query<HTMLButtonElement>('[data-testid=settings-machine]').click();
  flushSync();
  query<HTMLElement>(`[data-testid=settings-machine-menu] [data-value="${remote.id}"]`).click();
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
  query<HTMLInputElement>('[data-testid=experiment-background-compaction]').click();
  await waitFor(() => remote.store.settings?.backgroundCompaction === true);
  expect(store.settings?.backgroundCompaction ?? false).toBe(false);
  expect(workspace.active).toBe(store);
  expect(experimentOn('background-compaction')).toBe(false);
  await store.saveSettings({ backgroundCompaction: true });
  await waitFor(() => experimentOn('background-compaction'));
});

// One project's archive used to list every machine's threads: another machine has no such project to narrow to.
test('a project\'s archive opens Settings on that project\'s machine, every project once widened', async () => {
  const viewport = mockPhoneViewport();
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && workspace.machines.every(machine => machine.store.connection === 'ready'));
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  await store.archive('t-trace');
  await remote.store.archive('t-bench');
  // A request another page overtakes before Settings loads moves no machine: Advanced stays on this one.
  void openArchived(remote.store, 'p-boite');
  store.showSettings('advanced');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null);
  expect(query('[data-testid=settings-machine]').textContent).not.toContain(remote.label);
  // The machine dropping between the request and Settings' next update stays the archive's.
  void openArchived(remote.store, 'p-boite');
  remote.store.connection = 'closed';
  await waitFor(() => store.page === 'settings' && document.querySelector('[data-testid=archived-threads]') !== null);
  expect(query('[data-testid=settings-machine]').textContent).toContain(remote.label);
  expect(query('[data-testid=archived-threads]').textContent).not.toContain('Finish the trace tab');
  remote.store.connection = 'ready';
  const list = () => document.querySelector('[data-testid=archived-list]')?.textContent ?? '';
  await waitFor(() => store.page === 'settings' && list().includes('Bench against legacy') && document.querySelector('[data-testid=archived-focus]') !== null, 10_000);
  // The window stays on its own machine; the page shows the remote one's archive, picked in its bar.
  expect(workspace.active).toBe(store);
  expect(list()).not.toContain('Finish the trace tab');
  // The machine dropping while its archive is read keeps it in the bar, its card offline: never this machine's rows.
  remote.store.connection = 'closed';
  flushSync();
  expect(query('[data-testid=settings-machine]').textContent).toContain(remote.label);
  expect(query('[data-testid=archived-threads]').textContent).not.toContain('Finish the trace tab');
  remote.store.connection = 'ready';
  await waitFor(() => list().includes('Bench against legacy'));
  // A window narrowed to a phone's width redraws the same archive: the project's focus stays.
  viewport.resize(true);
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-header]') !== null && list().includes('Bench against legacy'));
  await Promise.resolve();
  flushSync();
  expect(document.querySelector('[data-testid=archived-focus]')).not.toBeNull();
  viewport.resize(false);
  await waitFor(() => document.querySelector('[data-testid=mobile-settings-header]') === null && document.querySelector('[data-testid=archived-focus]') !== null);
  viewport.restore();
  query<HTMLButtonElement>('[data-testid=archived-all]').click();
  await waitFor(() => document.querySelector('[data-testid=archived-focus]') === null);
  expect(list()).toContain('Bench against legacy');
  expect(list()).not.toContain('Finish the trace tab');
  // A remote card's archived count opens that machine's archived threads under the card, never this machine's, and
  // leaves the window where it is.
  store.showChat();
  const view = workspace.view;
  workspace.view = 'projects';
  machineFilter.set(remote.id);
  const remoteCard = `[data-testid=sidebar] section[data-machine-id="${remote.id}"][data-project-id=p-boite]`;
  const archivedCount = `${remoteCard} .head [data-testid=project-archived-toggle]`;
  await waitFor(() => document.querySelector(archivedCount) !== null);
  query<HTMLButtonElement>(archivedCount).click();
  const folded = () => document.querySelector(`${remoteCard} [data-testid=project-archived]`)?.textContent ?? '';
  await waitFor(() => folded().includes('Bench against legacy'));
  expect(folded()).not.toContain('Finish the trace tab');
  expect([store.page, workspace.active === store]).toEqual(['chat', true]);
  query<HTMLButtonElement>(archivedCount).click();
  workspace.view = view;
  // Filter's archive follows the machine the thread list is narrowed to.
  store.showChat();
  await waitFor(() => document.querySelector('[data-testid=grouping-options]') !== null);
  query<HTMLButtonElement>('[data-testid=grouping-options]').click();
  await waitFor(() => document.querySelector('[data-testid=grouping-options-menu] [data-testid$=archived-entry]') !== null);
  query<HTMLButtonElement>('[data-testid=grouping-options-menu] [data-testid$=archived-entry]').click();
  await waitFor(() => store.page === 'settings' && list().includes('Bench against legacy'), 10_000);
  expect(list()).not.toContain('Finish the trace tab');
  // Settings offers no machine that is away: the window moves to it rather than show this one's archive.
  store.showChat();
  remote.store.connection = 'closed';
  await waitFor(() => document.querySelector('[data-testid=grouping-options]') !== null);
  query<HTMLButtonElement>('[data-testid=grouping-options]').click();
  await waitFor(() => document.querySelector('[data-testid=grouping-options-menu] [data-testid$=archived-entry]') !== null);
  query<HTMLButtonElement>('[data-testid=grouping-options-menu] [data-testid$=archived-entry]').click();
  await waitFor(() => workspace.active === remote.store && remote.store.page === 'settings' && document.querySelector('[data-testid=archived-threads]') !== null);
  expect(list()).not.toContain('Finish the trace tab');
  machineFilter.set(null);
});

test('machines coexist and disconnecting a remote leaves the primary connected', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  store.showSettings('machines');
  await waitFor(() => document.querySelectorAll('[data-testid=machine-card]').length === 2);
  expect(Array.from(document.querySelectorAll<HTMLInputElement>('[data-testid=machine-rename]')).map(input => input.value)).toContain('Builder');
  // Forgetting a machine sits in its card's menu, and asks first; the answer is the in-app dialog's.
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  query<HTMLButtonElement>(`[data-machine-id="${remote.id}"] [data-testid=machine-menu]`).click();
  await waitFor(() => document.querySelector('[data-testid=machine-remove]') !== null);
  query<HTMLButtonElement>('[data-testid=machine-remove]').click();
  await waitFor(() => document.querySelector('[data-testid=confirm-ok]') !== null);
  query<HTMLButtonElement>('[data-testid=confirm-ok]').click();
  await waitFor(() => document.querySelectorAll('[data-testid=machine-card]').length === 1);
  expect(store.connection).toBe('ready');
  expect(workspace.active).toBe(store);
});

test('a machine filter whose machine goes away lists the remaining machine again', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  const threads = () => document.querySelectorAll('[data-thread-id]').length;
  await waitFor(() => threads() > 0);
  const everything = threads();
  const remote = workspace.machines.find((machine) => machine.store !== store)!;
  // The machine filter sits in the thread list's display menu.
  query<HTMLButtonElement>('[data-testid=grouping-options]').click();
  await waitFor(() => document.querySelector(`[data-testid=machine-filter] [data-value="machine:${remote.id}"]`) !== null);
  query<HTMLButtonElement>(`[data-testid=machine-filter] [data-value="machine:${remote.id}"]`).click();
  await waitFor(() => threads() < everything);
  // The button keeps its word and a dot; the filter's value is a chip in words under the head.
  expect(query('[data-testid=filter-name]').textContent).toBe('Filter');
  expect(document.querySelector('[data-testid=filter-count]')).not.toBeNull();
  expect(query('[data-testid=filter-chip]').textContent?.trim()).toBe(remote.label);
  // The chip's press removes the filter: every machine's threads again, the dot gone.
  query<HTMLButtonElement>('[data-testid=filter-chip]').click();
  await waitFor(() => threads() === everything);
  expect(document.querySelector('[data-testid=filter-count]')).toBeNull();
  machineFilter.set(remote.id);
  await waitFor(() => threads() < everything);
  workspace.machines = workspace.machines.filter((machine) => machine !== remote);
  flushSync();
  // One machine draws no machine choice, so a filter left on the gone one could never be cleared.
  expect(document.querySelector('[data-testid=machine-filter]')).toBeNull();
  expect(document.querySelector('[data-testid=filter-chip]')).toBeNull();
  expect(threads()).toBeGreaterThan(0);
});

test('an older core names the host that needs goals support and keeps the unsent prompt', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null);
  store.core!.hostname = 'Older host';
  const client = store.client!;
  const call = client.call.bind(client);
  const { RpcFailure } = await import('../lib/client');
  const spy = vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'threads.activity.set') return Promise.reject(new RpcFailure({code:-32601,message:'unknown method threads.activity.set'}));
    return call<RpcMethodName>(method, params);
  });
  try {
    const field = query<HTMLTextAreaElement>('[data-testid=composer-input]');
    field.value = '/goal Verify two tasks';
    field.dispatchEvent(new Event('input', {bubbles:true}));
    await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
    query<HTMLButtonElement>('[data-testid=composer-send]').click();
    await waitFor(() => store.error !== null);
    expect(store.error).toContain(store.core!.hostname);
    expect(store.error).toContain('Update Boite');
    expect(field.value).toBe('/goal Verify two tasks');
    expect(spy.mock.calls.some(([method]) => method === 'turns.start')).toBe(false);
  } finally { spy.mockRestore(); }
});

test('sending waits for reconnect history to finish loading', async ({ app: _app }) => {
  await waitFor(() => store.openThread !== null);
  const client = store.client!;
  const call = client.call.bind(client);
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const spy = vi.spyOn(client, 'call').mockImplementation((method, params) => {
    if (method === 'threads.get') return gate.then(() => call<RpcMethodName>(method, params));
    return call<RpcMethodName>(method, params);
  });
  try {
    const loading = store.reload();
    await waitFor(() => spy.mock.calls.some(([method]) => method === 'threads.get'));
    const sending = store.send('after reconnect');
    await Promise.resolve();
    expect(spy.mock.calls.some(([method]) => method === 'turns.start')).toBe(false);
    release();
    await loading;
    expect(await sending).toBe(true);
  } finally { release(); spy.mockRestore(); }
});

test('a project card shows its machine\'s icon once two machines are listed', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2);
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  workspace.view = 'projects';
  // Both machines' cards in one list: an earlier test may have left the list on one machine.
  machineFilter.set(null);
  const card = (machine: string) => document.querySelector<HTMLElement>(`[data-testid=project][data-machine-id="${machine}"]`);
  const own = workspace.machines.find(machine => machine.store === store)!;
  await waitFor(() => card(own.id) !== null && card(remote.id) !== null);
  // The same names on both machines need visible labels, including on the home machine.
  expect(card(own.id)!.querySelector('[data-testid=project-host]')?.getAttribute('aria-label')).toBe(own.label);
  expect(card(remote.id)!.querySelector('[data-testid=project-host]')?.getAttribute('aria-label')).toBe(remote.label);
  expect(card(remote.id)!.querySelector('[data-testid=project-host-name]')?.textContent).toBe(remote.label);
  expect(card(own.id)!.querySelector('[data-testid=project-host-name]')?.textContent).toBe(own.label);
  // Out of reach, the head says it once in a line of its own with Reconnect on it, above the rows, and the button
  // goes once the machine answers.
  const line = () => card(remote.id)?.querySelector<HTMLElement>('[data-testid=project-offline]') ?? null;
  const reconnect = () => line()?.querySelector<HTMLButtonElement>('[data-testid=project-reconnect]') ?? null;
  expect(line()).toBeNull();
  // A machine retrying a dropped link: its icon marks it, no line, no "Connecting" banner.
  remote.store.connection = 'connecting';
  await waitFor(() => card(remote.id)!.querySelector('[data-testid=project-host].away') !== null);
  expect(line()).toBeNull();
  expect(card(remote.id)!.textContent).not.toContain('Connecting');
  remote.store.connection = 'closed';
  await waitFor(() => reconnect()?.textContent === 'Reconnect');
  expect(line()!.textContent).toContain(`${remote.label} is offline`);
  expect(card(remote.id)!.querySelectorAll('[data-testid=project-reconnect]')).toHaveLength(1);
  // No second Offline chip beside the name, and the line sits under the head, before any row.
  expect(card(remote.id)!.querySelector('[data-testid=project-host]')?.classList.contains('away')).toBe(true);
  expect(card(remote.id)!.querySelector('[data-testid=machine-away]')).toBeNull();
  const firstRow = card(remote.id)!.querySelector('[data-testid=thread-row]');
  if (firstRow) expect(line()!.compareDocumentPosition(firstRow) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  reconnect()!.click();
  await waitFor(() => remote.store.connection === 'ready' && reconnect() === null);
  // The other copy still needs a machine name after it moves under Archived.
  const projectId = card(remote.id)!.dataset.projectId!;
  remote.store.projects = remote.store.projects.map(project => project.id === projectId ? { ...project, archived: true } : project);
  const toggle = () => document.querySelector<HTMLButtonElement>('[data-testid=archived-shelf-toggle]');
  await waitFor(() => !!toggle());
  if (toggle()!.getAttribute('aria-expanded') !== 'true') toggle()!.click();
  const archived = () => document.querySelector(`[data-testid=archived-project][data-machine-id="${remote.id}"][data-project-id="${projectId}"]`);
  await waitFor(() => !!archived());
  expect(archived()!.querySelector('[data-testid=project-host-name]')?.textContent).toBe(remote.label);
  toggle()!.click();
});

// Settings opened from a thread of another machine used to change that machine: they belong to the one the window runs on.
test('Settings open on the window\'s own machine, not on the open thread\'s', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && workspace.machines.every(machine => machine.store.connection === 'ready'));
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  const own = workspace.machines.find(machine => machine.store === store)!;
  await workspace.select(remote.store);
  await waitFor(() => workspace.active === remote.store);
  remote.store.showSettings('general');
  await waitFor(() => document.querySelector('[data-testid=settings-machine]') !== null);
  expect(query('[data-testid=settings-machine]').textContent).toContain(own.label);
  expect(query('[data-testid=settings-machine]').textContent).not.toContain(remote.label);
  // Picking the thread's machine in the bar still changes that one.
  query<HTMLButtonElement>('[data-testid=settings-machine]').click();
  flushSync();
  query<HTMLElement>(`[data-testid=settings-machine-menu] [data-value="${remote.id}"]`).click();
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
});

// A remote project's Worktrees entry opened this PC's settings once Settings followed the window.
test('a remote project\'s Worktrees shortcut opens on that project\'s machine', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && workspace.machines.every(machine => machine.store.connection === 'ready'));
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  const project = remote.store.projects.find(candidate => candidate.repository === true && candidate.kind !== 'drafts')!;
  projectMenu(new MouseEvent('contextmenu', { clientX: 40, clientY: 30 }), remote.store, project);
  await waitFor(() => document.querySelector('[data-testid=context-menu] [data-value=manage]') !== null);
  query<HTMLButtonElement>('[data-testid=context-menu] [data-value=manage]').click();
  await waitFor(() => document.querySelector('[data-testid=menu-cascade] [data-value=worktrees]') !== null);
  query<HTMLButtonElement>('[data-testid=menu-cascade] [data-value=worktrees]').click();
  await waitFor(() => workspace.active === remote.store && document.querySelector('[data-testid=settings-machine]') !== null);
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
});

// A limit alert of another machine opened Limits on this PC, the machine it did not name.
test('a remote machine\'s limit alert opens Limits on that machine', async () => {
  await mountOnFake('/?fake=1&machines=1');
  await waitFor(() => workspace.machines.length === 2 && workspace.machines.every(machine => machine.store.connection === 'ready'));
  const remote = workspace.machines.find(machine => machine.store !== store)!;
  await workspace.openNotification(limitsKey(remote.id));
  await waitFor(() => workspace.active === remote.store && remote.store.settingsTab === 'limits' && document.querySelector('[data-testid=settings-machine]') !== null);
  await waitFor(() => query('[data-testid=settings-machine]').textContent?.includes(remote.label) === true);
});
