import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { confirm } from '../lib/confirm.svelte';
import { FakeClient } from '../lib/fake-client';
import { fakeCore } from '../lib/fake-client/coordination';
import { fakePolicy } from '../lib/fake-client/policy';
import { Store, store as primary } from '../lib/store.svelte';
import { fill, strings } from '../lib/strings';
import { workspace } from '../lib/workspace.svelte';
import GroupCard from './GroupCard.svelte';

let component: ReturnType<typeof mount> | undefined;
const opened: Store[] = [];
const settle = async () => { for (let index = 0; index < 30; index += 1) { await Promise.resolve(); flushSync(); } };

afterEach(async () => {
  confirm.answer(false);
  if (component) await unmount(component);
  for (const target of opened) { target.client?.close(); target.detach(); }
  opened.length = 0;
  workspace.machines = [];
  workspace.active = primary;
  component = undefined;
  document.body.innerHTML = '';
});

async function machine(id: string, name: string, principal: 'owner' | 'session' = 'owner'): Promise<Store> {
  const target = new Store();
  target.machineId = id;
  target.attach(new FakeClient({ delayMs: 0, principal, coreId: `core-${id}`, coreName: name, publicUrl: `https://${id}.test` }));
  await target.connect();
  opened.push(target);
  return target;
}

function draw(store: Store) {
  workspace.machines = [{ id: store.machineId ?? 'first', label: 'First', store }];
  workspace.active = store;
  component = mount(GroupCard, { target: document.body, props: { store } });
}

const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
const members = () => [...document.querySelectorAll<HTMLElement>('[data-testid="group-member"]')].map((row) => row.dataset.coreId);

function type(testid: string, value: string) {
  const input = one<HTMLInputElement>(testid)!;
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

/** An owner in a group it just created, with the card drawn. */
async function grouped(): Promise<Store> {
  const first = await machine('first', 'First');
  expect(await first.createGroup('Home')).toBe(true);
  draw(first);
  await settle();
  return first;
}

/** Presses "Add a device" and has a second fake core paste the link under Join, as a computer does. */
async function joined(existing?: Store): Promise<Store> {
  const first = workspace.active;
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  const second = existing ?? await machine('second', 'Second');
  expect(await second.joinGroup(first.deviceInvite!.url)).toBe(true);
  await vi.waitFor(() => { flushSync(); expect(members()).toEqual(['core-first', 'core-second']); });
  return second;
}

test('a core older than Add a device says to update it instead of failing once pressed', async () => {
  const first = await machine('first', 'First');
  // A core from before Add a device says no `deviceKeys` at hello.
  first.core!.features = { ...first.core!.features, deviceKeys: false };
  draw(first);
  await settle();
  const call = vi.spyOn(first.client!, 'call');
  expect(one<HTMLButtonElement>('group-add-device')!.disabled).toBe(true);
  expect(one('group-add-older')!.textContent).toBe(fill(strings.group.addOlder, { machine: first.core!.hostname ?? strings.machines.local }));
  one<HTMLButtonElement>('group-add-device')!.click();
  await settle();
  expect(call).not.toHaveBeenCalledWith('group.addDevice', expect.anything());
  expect(first.error).toBeNull();
});

/** A phone admitted by the fake core under its owner's key, as the real one does when the phone opens its link. */
async function enroll(target: Store, publicKey: string): Promise<string> {
  const { id } = await target.client!.call('group.enrollDevice', { publicKey, name: 'phone', at: Date.now(), sig: 'fake-signature' });
  return id;
}

test('an owner with no group gets Add a device and Join; adding a device starts a group of its own', async () => {
  const first = await machine('first', 'First');
  draw(first);
  await settle();
  expect(one('group-card')!.textContent).toContain(strings.group.heading);
  expect(members()).toEqual([]);
  expect(one('group-join-input')).not.toBeNull();
  expect(one<HTMLButtonElement>('group-join')!.disabled).toBe(true);
  expect(one('add-device')).toBeNull();

  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(members()).toEqual(['core-first']); });
  expect(first.group?.cores.map((core) => core.coreId)).toEqual(['core-first']);
  expect(one('group-member')!.textContent).toContain(strings.group.self);
  expect(one('group-member-remove')).toBeNull();
  // Alone in the group it just started: it may still join another, and has nothing to leave.
  expect(one('group-join-input')).not.toBeNull();
  expect(one('group-leave')).toBeNull();
});

test('Add a device shows one QR code and no code to type, closes, and a machine that joins with the link spends it', async () => {
  const first = await grouped();
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device-qr')?.querySelector('svg')).toBeTruthy(); });
  expect(one('add-device-code')).toBeNull();
  expect(one('add-device')!.textContent).toContain(strings.group.scanTitle);
  expect(one('lan-reach')).toBeNull();
  one<HTMLButtonElement>('add-device-close')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).toBeNull(); });
  expect(first.deviceInvite).toBeNull();

  // The machine that joins brings the phones it had added.
  const second = await machine('second', 'Second');
  const carried = await enroll(second, 'carried-phone-key');
  await joined(second);
  expect(first.group?.cores.map((core) => core.name)).toEqual(['First', 'Second']);
  expect(document.querySelector('[data-core-id="core-second"]')!.textContent).toContain('Second');
  // It was for one device: used, it leaves the card.
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).toBeNull(); });
  expect(first.deviceInvite).toBeNull();
  // A machine with company has no Join, and may leave.
  expect(one('group-join-input')).toBeNull();
  expect(one('group-leave')).not.toBeNull();
  await vi.waitFor(() => { flushSync(); expect([...document.querySelectorAll<HTMLElement>('[data-testid="group-device"]')].map((row) => row.dataset.deviceId)).toEqual([carried]); });
});

test('clicking the group name edits it, Enter shares the rename, and Escape cancels', async () => {
  const first = await grouped();
  const second = await joined();
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  expect(document.activeElement).toBe(one('group-rename'));
  type('group-rename', 'Studio');
  one('group-rename')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await vi.waitFor(() => { flushSync(); expect(first.group?.name).toBe('Studio'); expect(second.group?.name).toBe('Studio'); });
  expect(one('group-rename')).toBeNull();
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  type('group-rename', 'Cancelled');
  one('group-rename')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  expect(first.group?.name).toBe('Studio');
  expect(one('group-rename')).toBeNull();
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  type('group-rename', 'Office');
  one('group-rename')!.dispatchEvent(new FocusEvent('blur'));
  await vi.waitFor(() => { flushSync(); expect(second.group?.name).toBe('Office'); });
});

test('a member says how it is reached, and the default machine is picked once for every member, an older one named', async () => {
  const first = await grouped();
  const second = await joined();
  const row = () => document.querySelector('[data-core-id="core-second"]')!.textContent;
  first.group!.cores.find(core => core.coreId === 'core-second')!.lastSeenAt = Date.now() - 3 * 86_400_000;
  flushSync();
  expect(row()).toContain('Offline');
  expect(row()).toContain('Last seen');
  workspace.groups.states = { 'core-second': 'connecting' };
  flushSync();
  expect(row()).toContain(strings.group.connecting);
  workspace.groups.states = { 'core-second': 'unreachable' };
  await vi.waitFor(() => { flushSync(); expect(row()).toContain('Offline'); });
  workspace.groups.states = {};
  workspace.machines = [...workspace.machines, { id: 'second', label: 'Second', store: second }];
  await vi.waitFor(() => { flushSync(); expect(row()).toContain(strings.group.connected); });

  // Nothing chosen: each machine keeps its own, and the picker says so.
  expect(one('group-home-pick')!.textContent).toContain(strings.machines.homeNone);
  one<HTMLButtonElement>('group-home-pick')!.click();
  flushSync();
  const options = [...document.querySelectorAll<HTMLElement>('[data-testid="group-home-pick-menu"] [data-value]')].map((item) => item.dataset.value);
  expect(options).toEqual(['none', 'core-first', 'core-second']);
  document.querySelector<HTMLElement>('[data-testid="group-home-pick-menu"] [data-value="core-second"]')!.click();
  await vi.waitFor(() => { flushSync(); expect([first.group?.settingsHome, second.group?.settingsHome]).toEqual(['core-second', 'core-second']); });
  expect(one('group-home-pick')!.textContent).toContain('Second');
  expect(one('group-home-older')).toBeNull();

  // A member whose Boite predates the choice is named: it keeps its own settings until updated.
  second.core = { ...second.core!, features: { ...second.core!.features, settingsHome: false } };
  flushSync();
  expect(one('group-home-older')!.textContent).toContain('Second');
});

test.each([false, true])('device dates distinguish identically named phones (mobile: %s)', async (mobile) => {
  const first = await grouped();
  const second = await joined();
  await unmount(component!);
  const today = new Date().setHours(12, 0, 0, 0);
  const older = today - 3 * 86_400_000;
  first.group!.devices = [
    { id: 'recent', name: 'Phone', role: 'device', addedAt: older, lastSeenAt: older },
    { id: 'older', name: 'Phone', role: 'device', addedAt: older - 86_400_000, lastSeenAt: older - 86_400_000 },
  ];
  second.group!.devices = [
    { id: 'recent', name: 'Phone', role: 'device', lastSeenAt: today, online: true },
    { id: 'older', name: 'Phone', role: 'device', lastSeenAt: older },
  ];
  workspace.machines = [...workspace.machines, { id: 'second', label: 'Second', store: second }];
  component = mount(GroupCard, { target: document.body, props: { store: first, mobile } });
  flushSync();
  const rows = [...document.querySelectorAll('[data-testid="group-device"]')];
  expect(rows[0]?.textContent).toContain('Online now');
  expect(rows[1]?.textContent).toContain('Last online');
  expect(rows.map(row => [...row.querySelectorAll('time')].map(time => time.dateTime))).toEqual([
    [new Date(older).toISOString()],
    [new Date(older - 86_400_000).toISOString(), new Date(older).toISOString()],
  ]);
});

test('the Mochis machine is a second role picked the same way, shut on a core that cannot store it', async () => {
  const first = await grouped();
  const second = await joined();
  workspace.machines = [...workspace.machines, { id: 'second', label: 'Second', store: second }];
  flushSync();
  expect(one('group-home')!.textContent).toContain(strings.machines.home);
  expect(one('group-bots')!.textContent).toContain(strings.machines.bots);
  expect(one('group-bots-pick')!.textContent).toContain(strings.machines.homeNone);
  one<HTMLButtonElement>('group-bots-pick')!.click();
  flushSync();
  const options = [...document.querySelectorAll<HTMLElement>('[data-testid="group-bots-pick-menu"] [data-value]')].map((item) => item.dataset.value);
  expect(options).toEqual(['none', 'core-first', 'core-second']);
  document.querySelector<HTMLElement>('[data-testid="group-bots-pick-menu"] [data-value="core-second"]')!.click();
  await vi.waitFor(() => { flushSync(); expect([first.group?.botsHome, second.group?.botsHome]).toEqual(['core-second', 'core-second']); });
  expect(one('group-bots-pick')!.textContent).toContain('Second');
  // The Settings role is its own choice.
  expect(first.group?.settingsHome).toBeUndefined();
  expect(one('group-home-pick')!.textContent).toContain(strings.machines.homeNone);
  expect(one('group-bots-older')).toBeNull();

  // A core from before the role: every option is shut and the hint says to update it.
  first.core = { ...first.core!, features: { ...first.core!.features, botsHome: false } };
  flushSync();
  expect(one('group-bots-older')!.textContent).toBe(fill(strings.machines.botsOlder, { machine: first.core!.hostname ?? strings.machines.local }));
  one<HTMLButtonElement>('group-bots-pick')!.click();
  flushSync();
  const shut = [...document.querySelectorAll<HTMLButtonElement>('[data-testid="group-bots-pick-menu"] [data-value]')];
  expect(shut.length).toBe(3);
  expect(shut.every((item) => item.disabled || item.getAttribute('aria-disabled') === 'true')).toBe(true);
});

test('removing a member asks first, then takes it off the list', async () => {
  await grouped();
  const second = await joined();
  one<HTMLButtonElement>('group-member-remove')!.click();
  await settle();
  expect(confirm.current?.title).toContain('Second');
  expect(confirm.current?.danger).toBe(true);
  expect(members()).toEqual(['core-first', 'core-second']);

  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(members()).toEqual(['core-first']); });
  await vi.waitFor(() => expect(second.group).toBeNull());
});

test('a device is listed after the machines, says where it was added, and removing it asks first', async () => {
  const first = await grouped();
  const id = await enroll(first, 'listed-phone-key');
  await vi.waitFor(() => { flushSync(); expect(one('group-device')).not.toBeNull(); });
  const rows = [...document.querySelectorAll<HTMLElement>('[data-testid="group-member"], [data-testid="group-device"]')];
  expect(rows.map((row) => row.dataset.testid)).toEqual(['group-member', 'group-device']);
  expect(one('group-device')!.dataset.deviceId).toBe(id);
  expect(one('group-device')!.textContent).toContain(strings.group.phone);
  // The name this window gives the machine that added it.
  expect(one('group-device')!.querySelector('time')?.textContent).toContain(' on First');

  one<HTMLButtonElement>('group-device-remove')!.click();
  await settle();
  expect(confirm.current?.title).toBe(fill(strings.group.revokeDeviceTitle, { device: strings.group.phone }));
  expect(confirm.current?.danger).toBe(true);
  confirm.answer(false);
  await settle();
  expect(first.group?.devices.map((device) => device.id)).toEqual([id]);

  one<HTMLButtonElement>('group-device-remove')!.click();
  await settle();
  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(one('group-device')).toBeNull(); });
  expect(first.group?.devices).toEqual([]);
});

test('leaving asks first, then returns to Add a device and Join', async () => {
  const first = await grouped();
  // Alone in its group, a machine has nothing to leave.
  expect(one('group-leave')).toBeNull();
  await joined();
  one<HTMLButtonElement>('group-leave')!.click();
  await settle();
  expect(confirm.current?.title).toContain('Home');
  expect(first.group).not.toBeNull();

  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(one('group-join')).not.toBeNull(); });
  expect(one('group-add-device')).not.toBeNull();
  expect(members()).toEqual([]);
  expect(first.group).toBeNull();
});

test('a paired device sees nothing without a group, and only the members in one', async () => {
  const host = await machine('first', 'First');
  const phone = await machine('phone', 'Phone', 'session');
  draw(phone);
  await settle();
  expect(phone.owner).toBe(false);
  // Nothing drawn: no element, only the anchors Svelte leaves for its blocks.
  expect(document.body.childElementCount).toBe(0);
  expect(document.body.textContent?.trim()).toBe('');

  // The core the phone is paired with joins as its owner would, with the link Add a device gives; the phone only reads the roster.
  expect(await host.createGroup('Home')).toBe(true);
  await host.addDevice();
  await enroll(host, 'other-phone-key');
  const client = phone.client as FakeClient;
  client.becomes('owner');
  await client.call('group.join', { invite: host.deviceInvite!.url });
  client.becomes('session');
  // Read again as the phone: the read the join set off may have answered as the owner.
  await phone.loadGroup();
  await vi.waitFor(() => { flushSync(); expect(members()).toEqual(['core-phone', 'core-first']); });
  expect(phone.group?.devices).toEqual([]);
  expect(phone.owner).toBe(false);
  for (const control of ['group-add-device', 'add-device', 'group-member-remove', 'group-device', 'group-device-remove', 'group-leave', 'group-sync', 'group-join-input', 'group-rename-start']) {
    expect(one(control), control).toBeNull();
  }
});

/** An owner grouped alone on a machine with no public address, its own line drawn under its row. */
async function onLan(options: ConstructorParameters<typeof FakeClient>[0]): Promise<Store> {
  const target = new Store();
  target.machineId = 'first';
  target.attach(new FakeClient({ delayMs: 0, principal: 'owner', coreId: 'core-first', coreName: 'First', lan: true, ...options }));
  await target.connect();
  opened.push(target);
  expect(await target.createGroup('Home')).toBe(true);
  draw(target);
  await settle();
  return target;
}

const reach = () => one('own-reach');

test('a grouped machine names the address it listens on in this network, and no longer says it listens only on itself', async () => {
  await onLan({ firewall: 'unsupported' });
  expect(reach()!.dataset.state).toBe('ready');
  expect(reach()!.textContent).toContain(fill(strings.group.lan.ready, { address: '192.168.1.20:8777' }));
  expect(document.body.textContent).not.toContain(strings.group.loopback);
});

test('Windows still closed: the owner allows Boite on private networks, then the line names the address', async () => {
  const first = await onLan({ firewall: 'unset' });
  expect(reach()!.dataset.state).toBe('closed');
  expect(reach()!.textContent).toContain(strings.group.lan.closed);
  const call = vi.spyOn(first.client!, 'call');
  const allow = one<HTMLButtonElement>('own-reach-allow')!;
  expect(allow.disabled).toBe(false);
  expect(allow.textContent).toBe(strings.group.lan.allow);
  allow.click();
  await vi.waitFor(() => { flushSync(); expect(reach()!.dataset.state).toBe('ready'); });
  expect(call).toHaveBeenCalledWith('firewall.allow', {});
  expect(reach()!.textContent).toContain('192.168.1.20:8777');
  // A new address is no new admission: members that let it read threads still do.
  expect(fakeCore('core-first')!.roster!.cores.find((core) => core.coreId === 'core-first')!.epoch).toBe(1);
});

test('a public network says Windows keeps Boite closed there and how to change it, with nothing to press', async () => {
  await onLan({ firewall: 'public' });
  expect(reach()!.dataset.state).toBe('public');
  expect(reach()!.textContent).toContain(strings.group.lan.public);
  expect(one('own-reach-allow')).toBeNull();
});

test('a policy that keeps the machine off the local network says so, locked, instead of offering the firewall', async () => {
  // `network.lan: false` locks the key; groups stay allowed, so the machine is still grouped.
  await onLan({ firewall: 'unset', policy: fakePolicy({ network: { lan: false } }) });
  expect(reach()!.dataset.state).toBe('policy');
  expect(reach()!.textContent).toContain(strings.group.lan.policy);
  expect(reach()!.querySelector('[data-testid="policy-lock"]')).not.toBeNull();
  expect(one('own-reach-allow')).toBeNull();
});

test('back from Windows settings, a network now marked private is read again and the line names the address', async () => {
  const first = await onLan({ firewall: 'public' });
  expect(reach()!.dataset.state).toBe('public');
  const call = vi.spyOn(first.client!, 'call');
  // The owner marks the Wi-Fi private in Windows settings, whose rule Boite already has, and comes back to the window.
  fakeCore('core-first')!.firewall = { state: 'ready', networks: ['private'], allowed: ['private'], blocked: [] };
  window.dispatchEvent(new Event('focus'));
  await vi.waitFor(() => { flushSync(); expect(reach()!.dataset.state).toBe('ready'); });
  expect(call).toHaveBeenCalledWith('firewall.status', {});
  expect(reach()!.textContent).toContain('192.168.1.20:8777');
});

test('a link Join cannot read is refused under its field, in plain words, once, and the field is emptied', async () => {
  const first = await machine('first', 'First');
  draw(first);
  await settle();
  type('group-join-input', 'https://first.test/?grant=abc');
  one<HTMLButtonElement>('group-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('group-join-error')?.textContent).toBe(strings.group.joinInvalid); });
  // Said here only: the store's error, which a toast would repeat, stays empty.
  expect(first.error).toBeFalsy();
  expect(one<HTMLInputElement>('group-join-input')!.value).toBe('');
  expect(one('group-join-input')!.getAttribute('aria-invalid')).toBe('true');
  type('group-join-input', 'x');
  expect(one('group-join-error')).toBeNull();
});

test('an emptied group name is refused on Enter with a reason, and leaving the field keeps the old name', async () => {
  const first = await grouped();
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  type('group-rename', '  ');
  one('group-rename')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await settle();
  expect(one('group-rename')).not.toBeNull();
  expect(one('group-rename-empty')!.textContent).toBe(strings.group.nameEmpty);
  expect(one('group-rename')!.getAttribute('aria-invalid')).toBe('true');
  one('group-rename')!.dispatchEvent(new FocusEvent('blur'));
  await settle();
  expect(one('group-rename')).toBeNull();
  expect(first.group?.name).toBe('Home');
});

test('Enter closes the rename field at once: the header shows the new name while the group takes it', async () => {
  const first = await grouped();
  let answer!: () => void;
  const held = new Promise<void>((resolve) => { answer = resolve; });
  const rename = first.renameGroup.bind(first);
  vi.spyOn(first, 'renameGroup').mockImplementation(async (next) => { await held; return rename(next); });
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  type('group-rename', 'Studio');
  one('group-rename')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  await settle();
  expect(one('group-rename')).toBeNull();
  expect(one('group-rename-start')!.textContent).toBe('Studio');
  answer();
  await vi.waitFor(() => { flushSync(); expect(first.group?.name).toBe('Studio'); });
  expect(one('group-rename-start')!.textContent).toBe('Studio');
  expect(first.renameGroup).toHaveBeenCalledTimes(1);
});

test('a name long enough to fill the field says so, and the header reads it on its own side', async () => {
  await grouped();
  expect(one('group-rename-start')!.getAttribute('dir')).toBe('auto');
  one<HTMLButtonElement>('group-rename-start')!.click();
  await settle();
  expect(one('group-rename')!.getAttribute('dir')).toBe('auto');
  type('group-rename', 'x'.repeat(79));
  expect(one('group-rename-full')).toBeNull();
  type('group-rename', 'x'.repeat(80));
  expect(one('group-rename-full')!.textContent).toBe(fill(strings.machines.nameMax, { count: '80' }));
  expect(one<HTMLInputElement>('group-rename')!.maxLength).toBe(80);
});

test('the link Add a device made, pasted under Join on the same machine, says it is this machine\'s own; a new link clears it', async () => {
  const first = await grouped();
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  type('group-join-input', first.deviceInvite!.url);
  one<HTMLButtonElement>('group-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('group-join-error')?.textContent).toBe(strings.group.joinOwn); });
  // Closing the link starts over: the refusal of the last attempt goes with it.
  one<HTMLButtonElement>('add-device-close')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).toBeNull(); });
  expect(one('group-join-error')).toBeNull();

  type('group-join-input', 'https://first.test/?grant=abc');
  one<HTMLButtonElement>('group-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('group-join-error')).not.toBeNull(); });
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  expect(one('group-join-error')).toBeNull();
});

test('a second Add a device keeps the link already shown, copied or scanned', async () => {
  const first = await grouped();
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  const shown = first.deviceInvite!.url;
  const call = vi.spyOn(first.client!, 'call');
  one<HTMLButtonElement>('group-add-device')!.click();
  await settle();
  expect(first.deviceInvite!.url).toBe(shown);
  expect(call.mock.calls.some(([method]) => method === 'group.addDevice')).toBe(false);
});

test('a device added on this computer says so in lower case, inside the sentence', async () => {
  const first = await grouped();
  workspace.machines = [{ id: first.machineId!, label: strings.machines.local, store: first }];
  await enroll(first, 'local-phone-key');
  await vi.waitFor(() => { flushSync(); expect(one('group-device')).not.toBeNull(); });
  const added = one('group-device')!.querySelector('time')!.textContent!;
  expect(added).toContain(` on ${strings.group.thisComputer}`);
  expect(added).not.toContain(strings.machines.local);
});

test('closing the link brings back a group header the page had scrolled past, and leaves one in view where it is', async () => {
  await grouped();
  const card = one('group-card')!;
  const scrolled = vi.fn();
  card.scrollIntoView = scrolled;
  for (const top of [-120, 40]) {
    one<HTMLButtonElement>('group-add-device')!.click();
    await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
    vi.spyOn(card, 'getBoundingClientRect').mockReturnValue({ top, bottom: top + 300, left: 0, right: 600, width: 600, height: 300, x: 0, y: top, toJSON: () => ({}) });
    one<HTMLButtonElement>('add-device-close')!.click();
    await vi.waitFor(() => { flushSync(); expect(one('add-device')).toBeNull(); });
    await settle();
  }
  expect(scrolled.mock.calls).toEqual([[{ block: 'start' }]]);
});

test('closing the link of Add a device cancels it: a machine pasting it afterwards is refused', async () => {
  const first = await grouped();
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  const url = first.deviceInvite!.url;
  const call = vi.spyOn(first.client!, 'call');
  one<HTMLButtonElement>('add-device-close')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).toBeNull(); });
  await vi.waitFor(() => expect(call).toHaveBeenCalledWith('group.cancelDevice', { url }));
  await settle();
  const second = await machine('second', 'Second');
  const refusals: unknown[] = [];
  expect(await second.joinGroup(url, (error) => refusals.push(error))).toBe(false);
  expect(String(refusals[0])).toContain('already used');
  expect(first.error).toBeNull();
  expect(members()).toEqual(['core-first']);
});

test('Connect gathers both ways in under one title after the list, and the header keeps only the name', async () => {
  await grouped();
  const connect = one('group-connect')!;
  expect(connect.querySelector('h3')!.textContent).toBe(strings.group.connect);
  expect(connect.textContent).toContain(strings.group.connectAlone);
  // Add a device and Join, side by side under Connect, never in the header.
  expect([connect.contains(one('group-add-device')), connect.contains(one('group-join-input'))]).toEqual([true, true]);
  expect(one('group-card')!.querySelector('header button.add')).toBeNull();
  expect(one('group-member')!.compareDocumentPosition(connect) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await joined();
  // In a group of two, Join leaves; Add a device stays under Connect, its link opening there.
  expect(one('group-join-input')).toBeNull();
  expect(one('group-connect')!.textContent).toContain(strings.group.connectGroup);
  one<HTMLButtonElement>('group-add-device')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device')).not.toBeNull(); });
  expect(one('group-connect')!.contains(one('add-device'))).toBe(true);
});
