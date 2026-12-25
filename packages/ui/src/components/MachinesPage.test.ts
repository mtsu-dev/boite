import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { Store, store as primary } from '../lib/store.svelte';
import { workspace, type Machine } from '../lib/workspace.svelte';
import { fill, strings } from '../lib/strings';
import { closedFailure } from '../lib/rpc-error';
import { confirm } from '../lib/confirm.svelte';
import { setDropped } from '../lib/endpoint';
import MachinesPage from './MachinesPage.svelte';
import { RpcErrorCode } from '@boite/contracts';

let mounted: ReturnType<typeof mount> | undefined;
let stop: (() => void) | undefined;
const stores: Store[] = [];
afterEach(async () => {
  confirm.answer(false);
  if (mounted) await unmount(mounted);
  mounted = undefined;
  stop?.(); stop = undefined;
  for (const store of stores.splice(0)) { store.client?.close(); store.detach(); }
  workspace.machines = [];
  workspace.active = primary;
  workspace.settingsSync.reports = {};
  document.body.innerHTML = '';
  localStorage.clear();
});

/** `routed`: each machine saved at the address its group's roster gives, as a real pairing is, rather than at its bare name. */
async function setup(separate = false, routed = false) {
  const machines: Machine[] = [];
  for (const id of ['source', 'target']) {
    const store = new Store();
    store.attach(new FakeClient({ delayMs: 0, coreId: id, coreName: id, publicUrl: `https://${id}.test` }));
    await store.connect();
    stores.push(store);
    machines.push({ id: routed ? `https://${id}.test` : id, label: id, store });
  }
  workspace.machines = machines;
  workspace.active = machines[0]!.store;
  if (separate) {
    await machines[0]!.store.createGroup('Home');
    await machines[1]!.store.createGroup('Office');
  }
  stop = workspace.settingsSync.start();
  mounted = mount(MachinesPage, { target: document.body, props: { mobile: true } });
  await vi.waitFor(() => { flushSync(); expect(machines[0]!.store.group?.cores).toHaveLength(separate ? 1 : 2); });
  return { source: machines[0]!, target: machines[1]! };
}

function query<T extends HTMLElement>(selector: string): T {
  const element = document.querySelector<T>(selector);
  if (!element) throw new Error(`missing ${selector}`);
  return element;
}
/** A row's option, from its menu: the menu opens first when the row does not show it yet. */
function option(machine: string, id: string): HTMLButtonElement {
  const scope = `[data-machine-id="${machine}"]`;
  if (!document.querySelector(`${scope} [data-testid="${id}"]`)) {
    query<HTMLButtonElement>(`${scope} [data-testid="machine-menu"]`).click();
    flushSync();
  }
  return query<HTMLButtonElement>(`${scope} [data-testid="${id}"]`);
}
function input(selector: string, value: string) {
  const field = query<HTMLInputElement>(selector);
  field.value = value;
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

test('the default machine is one choice for the whole group: the others follow it, the window stays where it was', async () => {
  // A copy an earlier version kept for this window alone: the choice in the group replaces it.
  localStorage.setItem('boite.settings-sync', JSON.stringify({ target: 'source' }));
  const { source, target } = await setup();
  expect(query('[data-testid="machines-page"] h1').textContent).toContain(strings.settings.tabs.machines);
  // Nothing to unfold: each machine is one row, its details on the settings pages the bar above them picks.
  expect(document.querySelectorAll('[data-testid="machine-card"]')).toHaveLength(2);
  expect(document.querySelector('[data-testid="machine-details-toggle"], [data-testid="machine-updates-card"], [data-testid="machine-settings-open"]')).toBeNull();
  await source.store.open('t-trace');
  const thread = source.store.openThread;
  await source.store.client!.call('settings.set', { asyncQuestions: false, warmProcessMinutes: 9, agentMemoryBudgetPercent: 70 });
  await target.store.client!.call('settings.set', { warmProcessMinutes: 2, agentMemoryBudgetPercent: 40 });
  expect(query('[data-testid="group-home-pick"]').textContent).toContain(strings.machines.homeNone);

  query<HTMLButtonElement>('[data-testid="group-home-pick"]').click();
  flushSync();
  query<HTMLElement>('[data-testid="group-home-pick-menu"] [data-value="source"]').click();
  // Every member reports the same choice: it lives in the group, not in this window.
  await vi.waitFor(() => expect([source.store.group?.settingsHome, target.store.group?.settingsHome]).toEqual(['source', 'source']));
  await vi.waitFor(() => expect(target.store.settings?.asyncQuestions).toBe(false));
  flushSync();
  expect(query('[data-machine-id="source"] [data-testid="machine-home"]').textContent).toBe(strings.machines.homeBadge);
  expect(document.querySelector('[data-machine-id="target"] [data-testid="machine-home"]')).toBeNull();
  expect(query('[data-testid="group-home-pick"]').textContent).toContain('source');
  // What belongs to each machine stays there.
  expect(target.store.settings).toMatchObject({ warmProcessMinutes: 2, agentMemoryBudgetPercent: 40 });
  expect(localStorage.getItem('boite.settings-sync')).toBeNull();
  await source.store.client!.call('settings.set', { asyncQuestions: true });
  await vi.waitFor(() => expect(target.store.settings?.asyncQuestions).toBe(true));
  expect(workspace.active).toBe(source.store);
  expect(source.store.openThread).toBe(thread);

  query<HTMLButtonElement>('[data-testid="group-home-pick"]').click();
  flushSync();
  query<HTMLElement>(`[data-testid="group-home-pick-menu"] [data-value="none"]`).click();
  await vi.waitFor(() => expect(target.store.group?.settingsHome).toBeUndefined());
  flushSync();
  expect(document.querySelector('[data-testid="machine-home"]')).toBeNull();
  await source.store.client!.call('settings.set', { asyncQuestions: false });
  await new Promise(resolve => setTimeout(resolve, 250));
  expect(target.store.settings?.asyncQuestions).toBe(true);
});

test('the Mochis role is a second choice for the group, with its own badge beside the Settings one', async () => {
  const { source, target } = await setup();
  expect(query('[data-testid="group-bots-pick"]').textContent).toContain(strings.machines.homeNone);
  query<HTMLButtonElement>('[data-testid="group-bots-pick"]').click();
  flushSync();
  query<HTMLElement>('[data-testid="group-bots-pick-menu"] [data-value="target"]').click();
  await vi.waitFor(() => expect([source.store.group?.botsHome, target.store.group?.botsHome]).toEqual(['target', 'target']));
  flushSync();
  expect(query('[data-machine-id="target"] [data-testid="machine-bots"]').textContent).toBe(strings.machines.botsBadge);
  expect(document.querySelector('[data-machine-id="source"] [data-testid="machine-bots"]')).toBeNull();
  // The Settings role is untouched, and one machine may hold both.
  expect(source.store.group?.settingsHome).toBeUndefined();
  await source.store.setSettingsHome('target');
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-machine-id="target"] [data-testid="machine-home"]')).not.toBeNull(); });
  expect(query('[data-machine-id="target"] [data-testid="machine-bots"]').textContent).toBe(strings.machines.botsBadge);
  expect(query('[data-testid="group-bots-pick"]').textContent).toContain('target');
});

test('this computer goes by its own name and "(you)", whatever it was called by default', async () => {
  const { source } = await setup();
  source.store.localCore = true;
  source.store.core = { ...source.store.core!, hostname: 'NUNO-X870' };
  workspace.customize(source.id, strings.machines.local, source.icon);
  flushSync();
  const name = query<HTMLInputElement>('[data-machine-id="source"] [data-testid="machine-rename"]');
  expect(name.value).toBe('NUNO-X870');
  expect(query('[data-machine-id="source"] [data-testid="machine-you"]').textContent).toBe(strings.machines.youTag);
  expect(document.querySelector('[data-machine-id="target"] [data-testid="machine-you"]')).toBeNull();
  // Renamed, it keeps the name it was given.
  name.value = 'Desk';
  name.dispatchEvent(new Event('change', { bubbles: true }));
  flushSync();
  expect(query<HTMLInputElement>('[data-machine-id="source"] [data-testid="machine-rename"]').value).toBe('Desk');
  // Emptied, it keeps that name and says why, until the next keystroke.
  const again = query<HTMLInputElement>('[data-machine-id="source"] [data-testid="machine-rename"]');
  again.value = ' ';
  again.dispatchEvent(new Event('change', { bubbles: true }));
  flushSync();
  expect(again.value).toBe('Desk');
  expect(query('[data-machine-id="source"] [data-testid="machine-rename-empty"]').textContent).toBe(fill(strings.machines.nameEmpty, { machine: 'Desk' }));
  again.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  expect(document.querySelector('[data-machine-id="source"] [data-testid="machine-rename-empty"]')).toBeNull();
});

test('a phone can wear a phone icon, and the choice is saved', async () => {
  const { target } = await setup();
  query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-customize"]').click();
  flushSync();
  const phone = query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-icon-phone"]');
  expect(phone.title).toBe(strings.machines.icons.phone);
  phone.click();
  flushSync();
  expect(phone.getAttribute('aria-pressed')).toBe('true');
  expect(workspace.machines.find(machine => machine.id === target.id)?.icon).toBe('phone');
  const saved = Object.keys(localStorage).map(key => localStorage.getItem(key)).join('\n');
  expect(saved).toContain('"icon":"phone"');
});

test('each row says where its updates stand and one button checks every machine', async () => {
  const { source, target } = await setup();
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="machine-updates-state"]')).toHaveLength(2); });
  const settled = (machine: Machine) => machine.store.harnessUpdates.map(update => ({ ...update, latest: update.current, pending: false, skipped: null, state: 'idle' as const, checkedAt: 1 }));
  source.store.harnessUpdates = settled(source);
  target.store.harnessUpdates = settled(target).map((update, index) => index === 0 ? { ...update, current: '1.0.0', latest: '99.0.0', pending: true } : update);
  flushSync();
  const said = (id: string) => query(`[data-machine-id="${id}"] [data-testid="machine-updates-state"]`);
  expect([said('target').dataset.state, said('target').textContent]).toEqual(['available', strings.harnessUpdates.availableShort]);
  expect([said('source').dataset.state, said('source').textContent]).toEqual(['current', strings.serverUpdate.current]);
  // A version is read once: the card heads with this machine's, so a row repeats it only where it differs.
  const version = (id: string) => document.querySelector(`[data-machine-id="${id}"] [data-testid="machine-version"]`)?.textContent ?? null;
  expect([version('source'), version('target')]).toEqual([null, null]);
  target.store.core = { ...target.store.core!, version: '0.9.0' };
  flushSync();
  expect([version('source'), version('target')]).toEqual([null, '0.9.0']);

  // The page opens on the machines; the tab beside counts what it would install, and a state with something to do opens it.
  expect(query('[data-testid="machines-tab-machines"]').getAttribute('aria-selected')).toBe('true');
  expect(query('[data-testid="machines-tab-pending"]').textContent).toContain(fill(strings.machines.tabs.pending, { count: '1' }));
  expect(document.querySelector('[data-testid="app-updates-card"]')).toBeNull();
  query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-updates-state"]').click();
  flushSync();
  expect(query('[data-testid="machines-tab-updates"]').getAttribute('aria-selected')).toBe('true');
  expect(document.querySelector('[data-testid="machine-card"]')).toBeNull();
  const checks = [source, target].map(machine => vi.spyOn(machine.store, 'loadHarnessUpdates').mockResolvedValue());
  const server = vi.spyOn(target.store.serverUpdater, 'load').mockResolvedValue();
  query<HTMLButtonElement>('[data-testid="updates-check-all"]').click();
  await vi.waitFor(() => expect(checks.map(check => check.mock.calls)).toEqual([[[true]], [[true]]]));
  expect(server).toHaveBeenCalledWith(true);

});

test('a managed server\'s row chooses its channel as the app\'s card does: Release at once, Nightly only once the dialog is confirmed', async () => {
  const { target } = await setup();
  query<HTMLButtonElement>('[data-testid="machines-tab-updates"]').click();
  flushSync();
  const row = `[data-machine-id="${target.id}"]`;
  const button = (channel: 'stable' | 'nightly') => document.querySelector<HTMLButtonElement>(`${row} [data-testid="machine-server-channel-${channel}"]`);
  await vi.waitFor(() => { flushSync(); expect(button('stable')?.getAttribute('aria-pressed')).toBe('true'); });
  const calls = vi.spyOn(target.store.client!, 'call');
  const changes = () => calls.mock.calls.filter(([method]) => method === 'core.updateChannel');

  // The core, and the fake with it, refuse Nightly without the consent the dialog gives.
  await expect(target.store.client!.call('core.updateChannel', { channel: 'nightly' })).rejects.toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'consent' } });
  calls.mockClear();
  button('nightly')!.click();
  await vi.waitFor(() => expect(confirm.current).toMatchObject({ title: strings.appUpdate.nightlyConfirmTitle, body: strings.appUpdate.nightlyConfirmBody,
    confirmLabel: strings.appUpdate.nightlyConfirm, cancelLabel: strings.appUpdate.nightlyStay, danger: true }));
  confirm.answer(false);
  await Promise.resolve();
  flushSync();
  expect([changes(), button('stable')!.getAttribute('aria-pressed')]).toEqual([[], 'true']);
  button('nightly')!.click();
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(button('nightly')!.getAttribute('aria-pressed')).toBe('true'); });
  expect(changes().map(([, params]) => params)).toEqual([{ channel: 'nightly', consent: true }]);
  // Release asks nothing.
  button('stable')!.click();
  await vi.waitFor(() => { flushSync(); expect(button('stable')!.getAttribute('aria-pressed')).toBe('true'); });
  expect(confirm.current).toBeNull();
  expect(changes().map(([, params]) => params)).toEqual([{ channel: 'nightly', consent: true }, { channel: 'stable' }]);

  // The row says the server moved by itself while the move is under way, and how it ends: the Release installs by
  // itself, waits for one that keeps the channel (v2.0.0 does not), or for one that reads the data.
  const state = target.store.serverUpdater.snapshot!;
  const from = '2.1.0-nightly.20261201.1';
  const at = new Date().toISOString();
  const moved = { ...state, currentVersion: from, phase: 'available' as const, version: '2.0.0', movedToRelease: { at, from }, pendingMove: { at, from, install: 'auto' as const } };
  const said = (id: string) => document.querySelector(`${row} [data-testid="${id}"]`)?.textContent?.replace(/\s+/g, ' ').trim() ?? null;
  const note = (end: string) => `${fill(strings.serverUpdate.moved, { version: from })} ${end}`;
  target.store.serverUpdater.apply(moved);
  flushSync();
  expect(said('machine-server-moved')).toBe(note(strings.serverUpdate.movedInstalls));
  target.store.serverUpdater.apply({ ...moved, pendingMove: { at, from, install: 'waits' } });
  flushSync();
  expect(said('machine-server-moved')).toBe(note(strings.serverUpdate.movedWaits));
  target.store.serverUpdater.apply({ ...moved, phase: 'blocked', pendingMove: { at, from, install: 'waits' } });
  flushSync();
  expect(said('machine-server-moved')).toBe(note(strings.appUpdate.movedBlocked));
  // A past move is history: an owner who chose a channel since sees no notice, even on a nightly build an hour later.
  target.store.serverUpdater.apply({ ...moved, pendingMove: null });
  flushSync();
  expect(said('machine-server-moved')).toBeNull();
  target.store.serverUpdater.apply({ ...state, phase: 'blocked', version: '2.0.0' });
  flushSync();
  expect([said('machine-server-moved'), said('machine-server-blocked')]).toEqual([null, fill(strings.appUpdate.blocked, { version: '2.0.0' })]);
  // A server that keeps its own channel, Docker, Android or by hand, offers no choice here.
  target.store.serverUpdater.apply({ ...state, mode: 'android', choosesChannel: false });
  flushSync();
  expect(document.querySelector(`${row} [data-testid="machine-server-channel"]`)).toBeNull();
});

test('a machine that does not answer is grey and offers only its name, its icon and its removal', async () => {
  const { target } = await setup(false, true);
  const address = target.id;
  const card = () => query(`[data-machine-id="${address}"]`);
  const has = (id: string) => card().querySelector(`[data-testid="${id}"]`) !== null;
  expect([has('machine-open'), has('machine-menu'), card().dataset.away]).toEqual([true, true, undefined]);
  // Online, its menu holds the group's two switches before its removal.
  option(address, 'machine-remove');
  expect([has('machine-group-threads-switch'), has('machine-group-bots-switch')]).toEqual([true, true]);
  // The screenshot's case: the first attempt timed out and the client keeps retrying behind the card.
  target.store.threads = target.store.threads.map(thread => ({ ...thread, status: 'idle' }));
  target.store.connection = 'connecting';
  target.store.booted = true;
  target.store.error = 'connection did not answer within 10 seconds';
  flushSync();
  expect(card().dataset.away).toBe('offline');
  // The words a project card's head says, beside the same Reconnect.
  expect(query(`[data-machine-id="${address}"] [data-testid="machine-card-status"]`).textContent).toBe(fill(strings.machines.offlineLine, { machine: query<HTMLInputElement>(`[data-machine-id="${address}"] [data-testid="machine-rename"]`).value }));
  // Away, the menu keeps only the removal: the switches need the machine.
  expect([has('machine-open'), has('machine-rename'), has('machine-customize'), has('machine-remove'), has('machine-group-threads-switch')]).toEqual([false, true, true, true, false]);
  expect(card().querySelector('.error')).toBeNull();
  // The remedy sits beside the state, in words: one press tries now instead of at the next deadline.
  expect([has('machine-reconnect'), query(`[data-machine-id="${address}"] [data-testid="machine-reconnect"]`).textContent]).toEqual([true, strings.connection.reconnect]);
  const retry = vi.spyOn(target.store, 'connect').mockResolvedValue();
  query<HTMLButtonElement>(`[data-machine-id="${address}"] [data-testid="machine-reconnect"]`).click();
  await vi.waitFor(() => expect(retry).toHaveBeenCalled());
  option(address, 'machine-remove').click();
  await vi.waitFor(() => expect(confirm.current?.title).toContain(target.label));
  confirm.answer(false);
  // A machine with a turn still running when it went away stays a warning, with its error.
  target.store.threads = target.store.threads.map((thread, index) => index === 0 ? { ...thread, status: 'running' } : thread);
  flushSync();
  expect([card().dataset.away, card().querySelector('.error')?.textContent]).toEqual(['lost', 'connection did not answer within 10 seconds']);
  expect([has('machine-open'), has('machine-menu')]).toEqual([false, true]);
  // A call that found it away only repeats "Offline": the card stays quiet, and anywhere else it names the machine.
  target.store.reportError(closedFailure());
  flushSync();
  expect([card().dataset.away, card().querySelector('.error'), target.store.error]).toEqual(['lost', null, target.store.core?.hostname ? fill(strings.errors.notConnected, { machine: target.store.core.hostname }) : strings.errors.notConnectedHere]);
  // Back online, the card is whole again without a click.
  target.store.connection = 'ready';
  flushSync();
  expect([has('machine-open'), has('machine-menu'), card().dataset.away, has('machine-reconnect')]).toEqual([true, true, undefined, false]);
});

test('Reconnect on a machine joined to the group at an address its roster does not give leaves it to the group, as a page return does', async () => {
  // Saved at its bare name, the roster giving https://target.test: the migration's key is for an address nobody gives.
  const { target } = await setup();
  expect(workspace.machines.find((machine) => machine.id === 'target')).toMatchObject({ coreId: 'target' });
  target.store.connection = 'connecting';
  target.store.booted = true;
  flushSync();
  const connect = vi.spyOn(target.store, 'connect').mockResolvedValue(), retry = vi.spyOn(workspace.groups, 'retry');
  query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-reconnect"]').click();
  await vi.waitFor(() => expect(retry).toHaveBeenCalledWith('target'));
  expect(connect).not.toHaveBeenCalled();
});

test.each([false, true])('Reconnect on a key the group brought, with no witness of its group here, keeps to the group\'s drop mark (marked: %s)', async (marked) => {
  const { target } = await setup(true);
  const entry = workspace.machines.find((machine) => machine.id === target.id)!;
  Object.assign(entry, { coreId: 'far-member', groupId: 'far', epoch: 1 });
  if (marked) setDropped(target.id, 1);
  target.store.connection = 'connecting';
  target.store.booted = true;
  flushSync();
  const connect = vi.spyOn(target.store, 'connect').mockResolvedValue(), retry = vi.spyOn(workspace.groups, 'retry');
  query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-reconnect"]').click();
  // Marked, the key is not woken: the group's pass lets it go. Unmarked and unwitnessed, the press tries it now.
  await vi.waitFor(() => expect(marked ? retry : connect).toHaveBeenCalled());
  expect((marked ? connect : retry).mock.calls).toEqual([]);
  if (marked) return;
  // Its socket may open late: the mark, written meanwhile, is read again just before the hello.
  const admit = connect.mock.calls[0]![0]!;
  expect(admit()).toBe(true);
  setDropped(target.id, 1);
  expect(admit()).toBe(false);
});

test('a thread that failed on a machine reads as that thread, and its button opens it', async () => {
  const { target } = await setup();
  const thread = target.store.threads[0]!;
  (target.store.client as FakeClient).emitCoreLog('error', 'turn failed: the context refilled to the limit', { threadId: thread.id });
  await vi.waitFor(() => { flushSync(); expect(query('[data-machine-id="target"] [data-testid="machine-thread-failed"] p').textContent).toBe(fill(strings.machines.threadFailed, { thread: thread.title })); });
  query<HTMLButtonElement>('[data-machine-id="target"] [data-testid="machine-thread-failed-open"]').click();
  await vi.waitFor(() => expect([workspace.active, target.store.openThread?.id]).toEqual([target.store, thread.id]));
  flushSync();
  expect([target.store.error, document.querySelector('[data-testid="machine-thread-failed"]')]).toEqual([null, null]);
});

test('removing a connected row removes the group member and keeps the current conversation on its owner', async () => {
  const { source, target } = await setup();
  await source.store.open('t-trace');
  const thread = source.store.openThread;
  option('target', 'machine-remove').click();
  await vi.waitFor(() => expect(confirm.current?.title).toContain(target.label));
  confirm.answer(true);
  await vi.waitFor(() => expect(workspace.machines).toHaveLength(1));
  expect((await source.store.client!.call('group.get', {}))?.cores.map(core => core.coreId)).toEqual(['source']);
  expect(workspace.active).toBe(source.store);
  expect(source.store.openThread).toBe(thread);
});

test('existing separate groups keep their own actions and removing their row leaves the correct group', async () => {
  const { source, target } = await setup(true);
  const cards = document.querySelectorAll<HTMLElement>('[data-testid="group-card"]');
  expect(cards).toHaveLength(2);
  const office = [...cards].find(card => card.querySelector('[data-testid="group-rename-start"]')?.textContent === 'Office')!;
  expect(office.querySelector('[data-machine-id="target"]')).not.toBeNull();
  office.querySelector<HTMLButtonElement>('[data-testid="group-rename-start"]')!.click();
  flushSync();
  input('[data-testid="group-rename"]', 'Work');
  query('[data-testid="group-rename"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await vi.waitFor(() => expect(target.store.group?.name).toBe('Work'));
  expect(source.store.group?.name).toBe('Home');
  option('target', 'machine-remove').click();
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  confirm.answer(true);
  await vi.waitFor(() => expect(workspace.machines).toHaveLength(1));
  expect(target.store.group).toBeNull();
  expect(source.store.group?.name).toBe('Home');
});

test('a link minted on another machine of the group, by the Tailscale switch on its Advanced page, is the one the group card shows', async () => {
  const { target } = await setup();
  expect(document.querySelector('[data-testid="add-device"]')).toBeNull();
  target.store.deviceInvite = { url: 'https://target.tail.ts.net/?grant=g#join=j', expiresAt: Date.now() + 60_000 };
  flushSync();
  await vi.waitFor(() => { flushSync(); expect(query('[data-testid="add-device"]').dataset.link).toBe('https://target.tail.ts.net/?grant=g#join=j'); });
});

test('each machine says for itself whether the others may start threads on it, and the default machine does not copy it', async () => {
  const { source, target } = await setup();
  await source.store.client!.call('group.settingsHome', { coreId: 'source' });
  await vi.waitFor(() => expect(target.store.group?.settingsHome).toBe('source'));
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="machine-menu"]')).toHaveLength(2); });
  const switches = ['source', 'target'].map(id => option(id, 'machine-group-threads-switch'));
  expect(switches.map(toggle => toggle.getAttribute('aria-checked'))).toEqual(['false', 'false']);
  // Each switch is named in full in its row's menu, its explanation in sight under the name: a finger has no hover.
  expect(switches.map(toggle => [toggle.querySelector('.label')!.textContent!.trim(), toggle.querySelector('.hint')?.textContent])).toEqual([
    [strings.machines.groupThreads, strings.machines.groupThreadsBrief], [strings.machines.groupThreads, strings.machines.groupThreadsBrief]
  ]);
  expect(option('source', 'machine-group-bots-switch').querySelector('.hint')?.textContent).toBe(strings.machines.groupBotsBrief);

  // The default machine, the one the others copy, accepts them: the machine that follows it keeps its own answer.
  option('source', 'machine-group-threads-switch').click();
  await vi.waitFor(() => expect(source.store.settings?.groupThreads).toBe(true));
  await source.store.client!.call('settings.set', { asyncQuestions: false });
  await vi.waitFor(() => expect(target.store.settings?.asyncQuestions).toBe(false));
  expect(target.store.settings?.groupThreads ?? false).toBe(false);
  expect(target.store.settings?.syncOverrides ?? []).not.toContain('groupThreads');
  // Its own switch changes that machine alone.
  option('target', 'machine-group-threads-switch').click();
  await vi.waitFor(() => expect(target.store.settings?.groupThreads).toBe(true));
  await target.store.saveSettings({ groupThreads: false });
  expect([source.store.settings?.groupThreads, target.store.settings?.groupThreads]).toEqual([true, false]);
});

test('a machine with a fleet lends itself to the builds of the others by its own switch, and one without shows none', async () => {
  const { source, target } = await setup();
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="machine-menu"]')).toHaveLength(2); });
  const toggle = option('target', 'machine-group-builds-switch');
  expect([toggle.getAttribute('aria-checked'), toggle.querySelector('.hint')?.textContent]).toEqual(['false', strings.machines.groupBuildsBrief]);
  toggle.click();
  await vi.waitFor(() => expect(target.store.settings?.groupBuilds).toBe(true));
  expect(source.store.settings?.groupBuilds ?? false).toBe(false);
  source.store.core = { ...source.store.core!, features: { ...source.store.core!.features, fleet: false } };
  flushSync();
  option('source', 'machine-group-threads-switch');
  expect(document.querySelector('[data-machine-id="source"] [data-testid="machine-group-builds-switch"]')).toBeNull();
});

test('an emptied machine name says why until the field is left or Escape restores it, and a full one says it is full', async () => {
  await setup();
  const name = () => query<HTMLInputElement>('[data-machine-id="source"] [data-testid="machine-rename"]');
  const refused = () => document.querySelector('[data-machine-id="source"] [data-testid="machine-rename-empty"]');
  name().value = ' ';
  name().dispatchEvent(new Event('change', { bubbles: true }));
  flushSync();
  expect(refused()).not.toBeNull();
  name().dispatchEvent(new FocusEvent('blur'));
  flushSync();
  expect(refused()).toBeNull();

  name().value = ' ';
  name().dispatchEvent(new Event('change', { bubbles: true }));
  flushSync();
  expect(refused()).not.toBeNull();
  name().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(refused()).toBeNull();
  expect(name().value).toBe('source');

  input('[data-machine-id="source"] [data-testid="machine-rename"]', 'x'.repeat(79));
  expect(document.querySelector('[data-machine-id="source"] [data-testid="machine-rename-full"]')).toBeNull();
  input('[data-machine-id="source"] [data-testid="machine-rename"]', 'x'.repeat(80));
  expect(query('[data-machine-id="source"] [data-testid="machine-rename-full"]').textContent).toBe(fill(strings.machines.nameMax, { count: '80' }));
  expect(name().maxLength).toBe(80);
  name().dispatchEvent(new FocusEvent('blur'));
  flushSync();
  expect(document.querySelector('[data-machine-id="source"] [data-testid="machine-rename-full"]')).toBeNull();
});

test('the page opens on the machines, the updates in the tab beside them: arrows walk the tabs, and a link to the updates card opens its tab', async () => {
  await setup();
  const tab = (id: string) => query<HTMLButtonElement>(`[data-testid="machines-tab-${id}"]`);
  const selected = () => ['machines', 'updates'].filter((id) => tab(id).getAttribute('aria-selected') === 'true');
  expect([query('[data-testid="machines-tabs"]').getAttribute('role'), selected()]).toEqual(['tablist', ['machines']]);
  // The machines first, their group and its ways to connect, no updates card above them.
  expect(document.querySelectorAll('[data-testid="machine-card"]')).toHaveLength(2);
  expect(query('[data-testid="group-connect"]')).toBeTruthy();
  expect(document.querySelector('[data-testid="app-updates-card"]')).toBeNull();
  const press = (key: string) => (document.activeElement as HTMLElement).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
  tab('machines').focus();
  press('ArrowRight');
  await vi.waitFor(() => { flushSync(); expect(document.activeElement).toBe(tab('updates')); });
  expect([selected(), tab('updates').tabIndex, tab('machines').tabIndex]).toEqual([['updates'], 0, -1]);
  expect(query('[data-testid="app-updates-card"]').closest('[role=tabpanel]')!.getAttribute('aria-labelledby')).toBe(tab('updates').id);
  expect(document.querySelector('[data-testid="machine-card"]')).toBeNull();
  press('Home');
  await vi.waitFor(() => { flushSync(); expect(document.activeElement).toBe(tab('machines')); });
  expect(selected()).toEqual(['machines']);
  // A link to the updates card (the tray's update, the settings search) opens its tab; one to the group, the machines'.
  primary.showSettings('machines', 'updates');
  flushSync();
  expect(selected()).toEqual(['updates']);
  primary.showSettings('machines', 'group');
  flushSync();
  expect(selected()).toEqual(['machines']);
  // The window crossing the phone width draws the page again: the tab picked since stays, the link is not followed twice.
  tab('updates').click();
  flushSync();
  const remount = async () => {
    await unmount(mounted!);
    mounted = mount(MachinesPage, { target: document.body, props: { mobile: false } });
    flushSync();
  };
  await remount();
  expect(selected()).toEqual(['updates']);
  // Settings left: the next visit opens on the machines again.
  primary.showSettings('home');
  await remount();
  expect(selected()).toEqual(['machines']);
});
