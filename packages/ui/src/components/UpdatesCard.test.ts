import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode, type ServerUpdateStatus } from '@boite/contracts';
import UpdatesCard from './UpdatesCard.svelte';
import MachinesPage from './MachinesPage.svelte';
import { AppUpdater, type AppUpdateBackend, type UpdateSnapshot } from '../lib/app-update.svelte';
import { FakeClient } from '../lib/fake-client';
import { RpcFailure } from '../lib/client';
import { Store, store as primary } from '../lib/store.svelte';
import { workspace } from '../lib/workspace.svelte';
import { confirm } from '../lib/confirm.svelte';
import { fill, strings } from '../lib/strings';
import { setLocaleSetting } from '../lib/i18n.svelte';

let view: ReturnType<typeof mount> | undefined;
const stores: Store[] = [];
const stops: (() => void)[] = [];
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  for (const stop of stops.splice(0)) stop();
  for (const store of stores.splice(0)) { store.client?.close(); store.detach(); }
  workspace.machines = [];
  workspace.active = primary;
  confirm.answer(false);
  document.body.innerHTML = '';
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
});
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
/** The Machines page opens on its machines: the card and each machine's own updates sit in the Updates tab beside them. */
function updatesTab() {
  one<HTMLButtonElement>('machines-tab-updates')!.click();
  flushSync();
}

/** The desktop app's updater, answering `snapshot` and letting the test publish what the shell says next. */
async function app(snapshot: UpdateSnapshot, extra: Partial<AppUpdateBackend> = {}) {
  let publish!: (next: UpdateSnapshot) => void;
  const native: AppUpdateBackend = {
    status: vi.fn(async () => snapshot),
    check: vi.fn(async () => snapshot),
    download: vi.fn(async () => snapshot),
    install: vi.fn(async () => undefined),
    listen: vi.fn(async (handler) => { publish = handler; return () => undefined; }),
    ...extra
  };
  const updater = new AppUpdater(native, undefined, () => true);
  stops.push(updater.start());
  await updater.settled();
  return { updater, native, publish: (next: UpdateSnapshot) => { publish(next); flushSync(); } };
}
const nightly = (phase: UpdateSnapshot['phase'], version: string | null = null): UpdateSnapshot => ({
  phase, currentVersion: '2.0.0-nightly.20261022.1', currentChannel: 'nightly', channel: 'nightly', version,
  notes: null, publishedAt: null, received: 0, total: null, error: null, supported: true
});

async function machine(id: string, offered: boolean) {
  history.replaceState(null, '', offered ? '/?fake=1&serverUpdate=available' : '/?fake=1');
  const store = new Store(); stores.push(store);
  store.machineId = id;
  const client = new FakeClient({ delayMs: 0, coreId: id, coreName: id });
  store.attach(client); await store.connect();
  await store.serverUpdater.load();
  workspace.machines = [...workspace.machines, { id, label: id, store }];
  workspace.active = workspace.machines[0]!.store;
  return { store, client };
}

test('nothing folded: the version, the release found, the channel, one check and one update', async () => {
  const { updater, native } = await app(nightly('available', '2.0.0-nightly.20261022.2'));
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  expect(document.querySelector('details, [aria-expanded]')).toBeNull();
  expect(one('updates-version')!.textContent).toContain('2.0.0-nightly.20261022.1');
  expect(one('updates-found')!.textContent).toBe('2.0.0-nightly.20261022.2');
  expect(one<HTMLAnchorElement>('app-update-changelog')!.href).toBe('https://github.com/mtsu-dev/boite/releases/tag/v2.0.0-nightly.20261022.2');
  expect(one('app-update-status')!.textContent).toContain(strings.harnessUpdates.availableShort);
  const [nightlyButton, release] = [one<HTMLButtonElement>('app-update-nightly')!, one<HTMLButtonElement>('app-update-stable')!];
  expect([nightlyButton.getAttribute('aria-pressed'), nightlyButton.disabled]).toEqual(['true', false]);
  expect([release.getAttribute('aria-pressed'), release.disabled]).toEqual(['false', false]);
  expect(one<HTMLButtonElement>('updates-run-all')!.disabled).toBe(false);
  one<HTMLButtonElement>('updates-check-all')!.click();
  // The owner asked: the shell checks even right after another check (#991).
  await vi.waitFor(() => expect(native.check).toHaveBeenCalledWith('nightly', true, false));
});

test('Release on a nightly fetches the release at once, then one click restarts; one that cannot read the data says so', async () => {
  const offer = (phase: UpdateSnapshot['phase']): UpdateSnapshot => ({ ...nightly(phase, '0.1.0'), channel: 'stable' });
  let stable: UpdateSnapshot['phase'] = 'available';
  const { updater, native, publish } = await app(nightly('current'), {
    check: vi.fn(async (channel) => (channel === 'stable' ? offer(stable) : nightly('current'))),
    download: vi.fn(async () => offer('ready'))
  });
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  one<HTMLButtonElement>('app-update-stable')!.click();
  await vi.waitFor(() => expect(native.download).toHaveBeenCalledOnce());
  await updater.settled();
  flushSync();
  expect(native.check).toHaveBeenCalledWith('stable', true, false);
  expect(confirm.current).toBeNull();
  expect(one('app-update-stable')!.getAttribute('aria-pressed')).toBe('true');
  expect(one('updates-found')!.textContent).toBe('0.1.0');
  expect(one('updates-run-all')!.textContent).toContain(strings.updateAll.restart);

  one<HTMLButtonElement>('app-update-nightly')!.click();
  await vi.waitFor(() => expect(confirm.current?.title).toBe(strings.appUpdate.nightlyConfirmTitle));
  confirm.answer(true);
  await vi.waitFor(() => expect(native.check).toHaveBeenLastCalledWith('nightly', true, true));
  await updater.settled();
  stable = 'blocked';
  one<HTMLButtonElement>('app-update-stable')!.click();
  await vi.waitFor(() => expect(native.check).toHaveBeenLastCalledWith('stable', true, false));
  await updater.settled();
  publish(offer('blocked'));
  expect(one('app-update-status')!.textContent).toContain(fill(strings.appUpdate.blocked, { version: '0.1.0' }));
  expect(one('updates-found')).toBeNull();
  expect(one<HTMLButtonElement>('updates-run-all')?.disabled ?? true).toBe(true);
  expect(native.download).toHaveBeenCalledOnce();
});

test('Nightly asks first: cancelling changes nothing, confirming records the consent with the switch', async () => {
  const release = (phase: UpdateSnapshot['phase']): UpdateSnapshot => ({ ...nightly(phase), channel: 'stable' });
  const { updater, native } = await app(release('current'), {
    check: vi.fn(async (channel, _force, consent) => {
      if (channel === 'nightly' && !consent) throw new Error('Nightly needs your consent');
      return channel === 'nightly' ? nightly('current') : release('current');
    })
  });
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  expect(one('app-update-stable')!.getAttribute('aria-pressed')).toBe('true');

  one<HTMLButtonElement>('app-update-nightly')!.click();
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  expect(confirm.current).toMatchObject({
    title: strings.appUpdate.nightlyConfirmTitle, body: strings.appUpdate.nightlyConfirmBody,
    confirmLabel: strings.appUpdate.nightlyConfirm, cancelLabel: strings.appUpdate.nightlyStay
  });
  // The dialog is open: nothing has been asked of the shell yet.
  expect(native.check).not.toHaveBeenCalled();
  confirm.answer(false);
  await updater.settled();
  flushSync();
  expect(native.check).not.toHaveBeenCalled();
  expect(updater.snapshot.channel).toBe('stable');
  expect(one('app-update-stable')!.getAttribute('aria-pressed')).toBe('true');

  one<HTMLButtonElement>('app-update-nightly')!.click();
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  confirm.answer(true);
  await vi.waitFor(() => expect(native.check).toHaveBeenCalledWith('nightly', true, true));
  await updater.settled();
  flushSync();
  expect(one('app-update-nightly')!.getAttribute('aria-pressed')).toBe('true');

  // Release asks nothing.
  one<HTMLButtonElement>('app-update-stable')!.click();
  await vi.waitFor(() => expect(native.check).toHaveBeenLastCalledWith('stable', true, false));
  expect(confirm.current).toBeNull();
});

test('a downloaded release restarts on a confirmed click, and waiting offers a cancel that locks the channel', async () => {
  let finishCancel!: (accepted: boolean) => void;
  const { updater, native, publish } = await app(nightly('ready', '2.0.0-nightly.20261022.2'), {
    cancelInstall: vi.fn(() => new Promise<boolean>((resolve) => { finishCancel = resolve; }))
  });
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  const run = one<HTMLButtonElement>('updates-run-all')!;
  expect(run.textContent).toContain(strings.updateAll.restart);
  run.click();
  await vi.waitFor(() => expect(confirm.current?.title).toBe(strings.appUpdate.installTitle));
  confirm.answer(true);
  await vi.waitFor(() => expect(native.install).toHaveBeenCalledOnce());
  publish(nightly('waiting', '2.0.0-nightly.20261022.2'));
  expect(one('updates-run-all')).toBeNull();
  expect(one<HTMLButtonElement>('app-update-nightly')!.disabled).toBe(true);
  one<HTMLButtonElement>('app-update-cancel')!.click();
  flushSync();
  expect(one<HTMLButtonElement>('app-update-cancel')!.disabled).toBe(true);
  finishCancel(true);
  publish(nightly('ready', '2.0.0-nightly.20261022.2'));
  expect(one('app-update-cancel')).toBeNull();
  expect(one<HTMLButtonElement>('app-update-nightly')!.disabled).toBe(false);
});

test('a downloaded release can restart while an agent of this computer waits for a conversation, not while its updater runs', async () => {
  const { updater } = await app(nightly('ready', '2.0.0-nightly.20261022.2'));
  const { store } = await machine('local', false);
  const claude = (waitingFor?: number) => [{ providerId: 'claude', name: 'Claude', route: 'self', current: '1.0.0', latest: '1.1.0',
    pending: false, skipped: null, state: 'updating', message: null, checkedAt: null, waitingFor }] as never;
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  // A conversation can hold an agent update for hours; the next core picks that update up.
  store.harnessUpdates = claude(4);
  flushSync();
  expect(one<HTMLButtonElement>('updates-run-all')?.textContent).toContain(strings.updateAll.restart);
  expect(one<HTMLButtonElement>('updates-run-all')!.disabled).toBe(false);
  for (const running of [0, undefined]) {
    store.harnessUpdates = claude(running);
    flushSync();
    expect(one('updates-run-all')).toBeNull();
  }
});

test("another machine's update is listed under the app's, starts with the same button, and can be cancelled while it waits", async () => {
  const { updater } = await app(nightly('current'));
  const server = await machine('builder', true);
  const other = await machine('other', false);
  const call = vi.spyOn(server.client, 'call');
  const otherCall = vi.spyOn(other.client, 'call');
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="updates-other"][data-part="boite"]')).toHaveLength(1); });
  const row = one('updates-other')!;
  expect(row.textContent).toContain('builder');
  expect(row.textContent).toContain('2.0.0-beta.2');
  // One state: the app is current but builder is not, so the card offers the update and never says "Up to date" beside its button.
  expect(one('app-update-status')!.textContent).toContain(strings.harnessUpdates.availableShort);
  expect(one('app-update-status')!.textContent).not.toContain(strings.serverUpdate.current);
  one<HTMLButtonElement>('updates-run-all')!.click();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('core.updateEverything', expect.objectContaining({ server: '2.0.0-beta.2' })));
  expect(otherCall).not.toHaveBeenCalledWith('core.updateEverything', expect.anything());
  await vi.waitFor(() => { flushSync(); expect(one('server-update-cancel')).not.toBeNull(); });
  one<HTMLButtonElement>('server-update-cancel')!.click();
  await vi.waitFor(() => expect(server.store.serverUpdater.snapshot?.phase).toBe('available'));
});

test("failed checks and retryable installs keep their error look while another machine's update is offered", async () => {
  const { updater, publish } = await app({ ...nightly('error'), error: 'signature mismatch' });
  await machine('builder', true);
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  await vi.waitFor(() => { flushSync(); expect(one('updates-other')).not.toBeNull(); });
  const status = one('app-update-status')!;
  expect(status.textContent).toContain('signature mismatch');
  // `.offer` paints the first line in the foreground color over the error's danger color.
  expect([status.classList.contains('error'), status.classList.contains('offer')]).toEqual([true, false]);
  publish({ ...nightly('ready', '2.0.0-nightly.20261022.2'), error: 'installer could not start' });
  expect(status.textContent).toContain('installer could not start');
  expect([status.classList.contains('error'), status.classList.contains('offer')]).toEqual([true, false]);
  expect(one<HTMLButtonElement>('updates-run-all')!.disabled).toBe(false);
});

test('an update error links to a manual download: the release found, else the newest of the channel', async () => {
  const limited = 'GitHub is limiting release lookups from this network: the next automatic check waits 25 min';
  const { updater, publish } = await app({ ...nightly('error'), error: limited });
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  const link = () => one<HTMLAnchorElement>('app-update-manual');
  expect(one('app-update-status')!.textContent).toContain(limited);
  // Nightly builds are prereleases, which releases/latest skips.
  expect([link()!.href, link()!.textContent, link()!.target]).toEqual(['https://github.com/mtsu-dev/boite/releases', strings.appUpdate.manualDownload, '_blank']);
  publish({ ...nightly('error'), channel: 'stable', error: limited });
  expect(link()!.href).toBe('https://github.com/mtsu-dev/boite/releases/latest');
  publish({ ...nightly('ready', '2.0.0-nightly.20261022.2'), error: 'installer could not start' });
  expect(link()!.href).toBe('https://github.com/mtsu-dev/boite/releases/tag/v2.0.0-nightly.20261022.2');
  expect(one('app-update-changelog')).toBeNull();
  // No error, no manual download: the changelog of the release found.
  publish(nightly('available', '2.0.0-nightly.20261022.2'));
  expect(link()).toBeNull();
  expect(one('app-update-changelog')).not.toBeNull();
});

test('a browser has no app updater: it shows the version of the machine it is on and no channel', async () => {
  await machine('builder', false);
  view = mount(UpdatesCard, { target: document.body, props: { native: false } });
  flushSync();
  expect(one('updates-version')!.textContent).toContain(workspace.active.core!.version);
  expect(one('app-update-nightly')).toBeNull();
  // Nothing to start: no Update button at all, rather than a grey one beside "Up to date".
  expect(one('updates-run-all')).toBeNull();
});

test.each([false, true])('an Android controller check failure appears and retries only on its machine row (mobile: %s)', async (mobile) => {
  const { store, client } = await machine('android', false);
  const error = 'Android server controller does not support managed updates; run boite-server update in Termux once';
  store.serverUpdater.apply({ ...store.serverUpdater.snapshot!, mode: 'android', phase: 'error', version: null,
    error });
  const calls = vi.spyOn(client, 'call');
  view = mount(MachinesPage, { target: document.body, props: { mobile } });
  flushSync();
  updatesTab();
  expect(one('app-updates-card')?.textContent).not.toContain(error);
  expect(one('machine-update-failure')?.textContent).toContain(error);
  one('machine-update-failure')!.querySelector('button')!.click();
  await vi.waitFor(() => expect(calls).toHaveBeenCalledWith('core.updateStatus', { refresh: true }));
});

test('a failed server install keeps its retry even when its detail is on the machine row', async () => {
  const { store, client } = await machine('builder', true);
  const error = 'the archive was incomplete';
  store.serverUpdater.apply({ ...store.serverUpdater.snapshot!, phase: 'error', error });
  const call = vi.spyOn(client, 'call');
  view = mount(MachinesPage, { target: document.body, props: {} });
  flushSync();
  updatesTab();
  expect(one('app-updates-card')!.textContent).not.toContain(error);
  expect(one('machine-update-failure')!.textContent).toContain(error);
  one<HTMLButtonElement>('updates-run-all')!.click();
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('core.updateEverything', expect.objectContaining({ server: '2.0.0-beta.2' })));
});

test('a server too old for the button says it updates once by hand, and a paired device asks it nothing', async () => {
  const { store, client } = await machine('older', false);
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'core.updateStatus'
    ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'unknown method core.updateStatus' })) : original(method, params));
  store.serverUpdater.reset(); await store.serverUpdater.load();
  expect(store.error).toBeNull();
  view = mount(MachinesPage, { target: document.body, props: {} });
  await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-machine-id="older"] .info-tip')).not.toBeNull(); });
  unmount(view, { outro: false }); view = undefined; document.body.innerHTML = '';
  history.replaceState(null, '', '/?fake=1&serverUpdate=available');
  const paired = new Store(); stores.push(paired);
  const pairedClient = new FakeClient({ delayMs: 0, principal: 'session' });
  paired.attach(pairedClient); await paired.connect();
  const call = vi.spyOn(pairedClient, 'call');
  await paired.serverUpdater.load();
  expect(call).not.toHaveBeenCalledWith('core.updateStatus', expect.anything());
});

test('a late status response cannot undo a newer update event', async () => {
  const { store, client } = await machine('builder', false);
  const current = store.serverUpdater.snapshot!;
  let finish!: (value: ServerUpdateStatus) => void;
  const original = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((method, params) => method === 'core.updateStatus'
    ? new Promise(resolve => { finish = resolve; }) : original(method, params));
  const read = store.serverUpdater.load();
  store.serverUpdater.apply({ ...current, phase: 'waiting', version: '2.1.0' });
  finish(current); await read;
  expect(store.serverUpdater.snapshot?.phase).toBe('waiting');
});

test('two machines under one name keep their own rows, and a refused cancel says why', async () => {
  const first = await machine('server-a', true);
  const second = await machine('server-b', true);
  workspace.machines = workspace.machines.map((entry) => ({ ...entry, label: 'Server' }));
  view = mount(MachinesPage, { target: document.body, props: {} });
  updatesTab();
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="updates-other"][data-part="boite"]')).toHaveLength(2); });
  one<HTMLButtonElement>('updates-run-all')!.click();
  await vi.waitFor(() => { flushSync(); expect(document.querySelectorAll('[data-testid="server-update-cancel"]')).toHaveLength(2); });
  const original = second.client.call.bind(second.client);
  vi.spyOn(second.client, 'call').mockImplementation((method, params) => method === 'core.updateCancel'
    ? Promise.reject(new Error('the download is already verified')) : original(method, params));
  document.querySelectorAll<HTMLButtonElement>('[data-testid="server-update-cancel"]')[1]!.click();
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('[data-machine-id="server-b"] [data-testid="machine-update-failure"]')?.textContent)
      .toContain('the download is already verified');
  });
  expect(one('app-updates-card')!.textContent).not.toContain('the download is already verified');
  expect(first.store.serverUpdater.error).toBeNull();
});

test('this computer installs updates by itself only once its own switch is on, saved on its core', async () => {
  const { updater } = await app(nightly('current'));
  const { store: here } = await machine('here', false);
  const { store: server } = await machine('server', false);
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  flushSync();
  // No core started by this window's shell: nothing to save the choice on.
  expect(one('app-update-auto')).toBeNull();
  here.localCore = true;
  flushSync();
  const toggle = one<HTMLInputElement>('app-update-auto-switch')!;
  expect(one('app-update-auto')!.textContent).toContain(strings.appUpdate.autoInstall);
  expect([toggle.checked, toggle.getAttribute('role')]).toEqual([false, 'switch']);
  toggle.click();
  await vi.waitFor(() => expect(here.settings?.autoInstallUpdates).toBe(true));
  expect(server.settings?.autoInstallUpdates ?? false).toBe(false);
});

test('a browser has no updater to install by itself: the switch is not drawn', async () => {
  const { store } = await machine('here', false);
  store.localCore = true;
  view = mount(UpdatesCard, { target: document.body, props: { native: false } });
  flushSync();
  expect(one('app-update-auto')).toBeNull();
});

test("app updates the policy turns off hold the channel: both buttons are disabled beside the policy's lock", async () => {
  const { updater } = await app(nightly('current'));
  history.replaceState(null, '', '/?fake=1&policy=broken');
  const here = new Store(); stores.push(here);
  here.machineId = 'here';
  here.attach(new FakeClient({ delayMs: 0, coreId: 'here', coreName: 'here' })); await here.connect();
  here.localCore = true;
  workspace.machines = [{ id: 'here', label: 'here', store: here }];
  workspace.active = here;
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  await vi.waitFor(() => expect(here.policy?.values.updates?.app).toBe('off'));
  flushSync();
  expect(one<HTMLButtonElement>('app-update-nightly')!.disabled).toBe(true);
  expect(one<HTMLButtonElement>('app-update-stable')!.disabled).toBe(true);
  expect(document.querySelector('.channel-box [data-testid=policy-lock]')).not.toBeNull();
});

test('a check the policy turns off is a muted state with one lock, no check time and no manual download', async () => {
  const blocked = new Error("updates.app: blocked by your organization's policy, key updates.app in /etc/boite/policy.json");
  const { updater } = await app(nightly('current'), { check: vi.fn(async () => { throw blocked; }) });
  history.replaceState(null, '', '/?fake=1&policy=broken');
  const here = new Store(); stores.push(here);
  here.machineId = 'here';
  here.attach(new FakeClient({ delayMs: 0, coreId: 'here', coreName: 'here' })); await here.connect();
  here.localCore = true;
  workspace.machines = [{ id: 'here', label: 'here', store: here }];
  workspace.active = here;
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  updater.check();
  await vi.waitFor(() => expect(updater.snapshot.phase).toBe('error'));
  await vi.waitFor(() => expect(here.policy?.values.updates?.app).toBe('off'));
  flushSync();
  const status = one('app-update-status')!;
  expect(status.textContent!.trim()).toBe(strings.appUpdate.policyOff);
  expect(status.classList.contains('error')).toBe(false);
  expect(document.querySelectorAll('.line [data-testid=policy-lock]')).toHaveLength(1);
  expect(one('app-update-manual')).toBeNull();
  expect(updater.lastCheckedAt).not.toBeNull();
  expect(status.textContent).not.toContain(fill(strings.appUpdate.lastChecked, { time: '' }).trim());
});

test('a check the policy refuses says so in the language the page speaks now, not the one it failed in', async () => {
  const blocked = new Error("updates.app: blocked by your organization's policy, key updates.app in /etc/boite/policy.json");
  const { updater } = await app(nightly('current'), { check: vi.fn(async () => { throw blocked; }) });
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  updater.check();
  const hint = (locale: typeof strings) => fill(locale.policy.lockedHint, { key: 'updates.app', file: '/etc/boite/policy.json' });
  try {
    await vi.waitFor(() => { flushSync(); expect(one('app-update-status')!.textContent).toContain(hint(strings)); });
    expect(hint(strings)).toMatch(/^Managed by/);
    await setLocaleSetting('fr');
    flushSync();
    expect(hint(strings)).toMatch(/^Géré par/);
    expect(one('app-update-status')!.textContent).toContain(hint(strings));
  } finally {
    await setLocaleSetting('en');
  }
});

test('a browser whose machine went offline says so instead of "Up to date", and cannot check', async () => {
  const { store } = await machine('builder', false);
  view = mount(UpdatesCard, { target: document.body, props: { native: false } });
  flushSync();
  expect(one('app-update-status')!.textContent!.trim()).toBe(strings.serverUpdate.current);
  store.connection = 'closed';
  flushSync();
  expect(one('app-update-status')!.textContent!.trim()).toBe(fill(strings.machines.offlineLine, { machine: 'builder' }));
  expect(one<HTMLButtonElement>('updates-check-all')!.disabled).toBe(true);
});

test("a refusal the desktop app pushes as it is reads in the page's language", async () => {
  const { updater, publish } = await app(nightly('current'));
  view = mount(UpdatesCard, { target: document.body, props: { updater, native: true } });
  try {
    await setLocaleSetting('fr');
    publish({ ...nightly('error'), error: "Desktop app updates: blocked by your organization's policy, key updates.app in /etc/boite/policy.json" });
    expect(one('app-update-status')!.textContent).toContain(fill(strings.policy.lockedHint, { key: 'updates.app', file: '/etc/boite/policy.json' }));
    expect(one('app-update-status')!.textContent).not.toContain('blocked by');
  } finally {
    await setLocaleSetting('en');
  }
});
