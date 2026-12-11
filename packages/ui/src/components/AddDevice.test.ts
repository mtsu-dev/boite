import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { GRANT_TTL_MS } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { fill, strings } from '../lib/strings';
import AddDevice from './AddDevice.svelte';

let component: ReturnType<typeof mount> | undefined;
const opened: Store[] = [];

afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  for (const store of opened.splice(0)) { store.client?.close(); store.detach(); }
  document.body.innerHTML = '';
});

const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);

/** A machine with no HTTPS address, on a tailnet: its link names its tailnet address, written as numbers. */
async function drawn(): Promise<Store> {
  const store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal: 'owner' }));
  await store.connect();
  opened.push(store);
  await store.addDevice();
  component = mount(AddDevice, { target: document.body, props: { store } });
  flushSync();
  return store;
}

test('a machine with no HTTPS address shows its tailnet number, and turns on HTTPS through a ready Tailscale in one click', async () => {
  const store = await drawn();
  expect(one<HTMLInputElement>('add-device-link')!.value).toMatch(/^http:\/\/100\.101\.102\.103:8777\/\?grant=/);
  await vi.waitFor(() => { flushSync(); expect(one('add-device-tailscale-enable')).not.toBeNull(); });
  expect(one('add-device-tailscale')!.textContent).toContain(fill(strings.group.tailscale.hint, { url: 'https://boite-pc.tail0d6070.ts.net' }));
  const call = vi.spyOn(store.client!, 'call');
  one<HTMLButtonElement>('add-device-tailscale-enable')!.click();
  // A new link through the HTTPS address, and the action is gone with the plain HTTP one.
  await vi.waitFor(() => { flushSync(); expect(one<HTMLInputElement>('add-device-link')!.value).toMatch(/^https:\/\/boite-pc\.tail0d6070\.ts\.net\/\?grant=/); });
  expect(call).toHaveBeenCalledWith('tailscale.enable', { replace: false });
  expect(one('add-device-tailscale')).toBeNull();
});

test('a failed one-click HTTPS leaves no error under a later HTTPS link', async () => {
  const store = await drawn();
  await vi.waitFor(() => { flushSync(); expect(one('add-device-tailscale-enable')).not.toBeNull(); });
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => method === 'tailscale.enable' ? Promise.reject(new Error('serve refused')) : call(method as never, params as never)) as typeof client.call);
  one<HTMLButtonElement>('add-device-tailscale-enable')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('add-device-tailscale')!.querySelector('[role="alert"]')).not.toBeNull(); });
  // HTTPS turned on another way (Settings), then a fresh link: the old failure is gone with the action.
  expect(await store.saveSettings({ publicUrl: 'https://boite.example.com' })).toBe(true);
  await store.addDevice();
  await vi.waitFor(() => { flushSync(); expect(one<HTMLInputElement>('add-device-link')!.value).toMatch(/^https:\/\/boite\.example\.com\/\?grant=/); });
  expect(one('add-device-tailscale')).toBeNull();
});

test('a link that is already HTTPS asks Tailscale nothing, and only the owner is offered the switch', async () => {
  const store = new Store();
  store.attach(new FakeClient({ delayMs: 0, principal: 'owner' }));
  await store.connect();
  opened.push(store);
  expect(await store.saveSettings({ publicUrl: 'https://boite.example.com' })).toBe(true);
  const call = vi.spyOn(store.client!, 'call');
  await store.addDevice();
  component = mount(AddDevice, { target: document.body, props: { store } });
  flushSync();
  await Promise.resolve();
  expect(one<HTMLInputElement>('add-device-link')!.value).toMatch(/^https:\/\/boite\.example\.com\/\?grant=/);
  expect(call).not.toHaveBeenCalledWith('tailscale.status', expect.anything());
  expect(one('add-device-tailscale')).toBeNull();
  await unmount(component);
  component = undefined;

  // A paired phone holds a link to show, but the switch is the owner's: it asks nothing.
  const device = new Store();
  device.attach(new FakeClient({ delayMs: 0, principal: 'session' }));
  await device.connect();
  opened.push(device);
  const asked = vi.spyOn(device.client!, 'call');
  device.deviceInvite = { url: 'http://100.101.102.103:8777/?grant=device-test-grant', expiresAt: Date.now() + 60_000 };
  component = mount(AddDevice, { target: document.body, props: { store: device } });
  flushSync();
  await Promise.resolve();
  expect(one('add-device')).not.toBeNull();
  expect(asked).not.toHaveBeenCalledWith('tailscale.status', expect.anything());
  expect(one('add-device-tailscale')).toBeNull();
});

test('a link past its time says it expired, hides its dead code and offers a new one', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
  try {
    const store = await drawn();
    const first = store.deviceInvite!;
    expect(one('add-device-expired')).toBeNull();
    vi.advanceTimersByTime(GRANT_TTL_MS - 1000);
    flushSync();
    expect(one('add-device-expired')).toBeNull();
    vi.advanceTimersByTime(1000);
    flushSync();
    expect(one('add-device-expired')).not.toBeNull();
    expect(one('add-device-qr')).toBeNull();
    expect(one('add-device-link')).toBeNull();
    expect(one('add-device-copy')).toBeNull();
    vi.useRealTimers();
    one<HTMLButtonElement>('add-device-renew')!.click();
    await vi.waitFor(() => { flushSync(); expect(store.deviceInvite).not.toBe(first); });
    expect(one('add-device-expired')).toBeNull();
    expect(one('add-device-link')).not.toBeNull();
  } finally { vi.useRealTimers(); }
});

test('a new link brings its buttons into view, and a copy is announced', async () => {
  const scrolled: Element[] = [];
  const own = Element.prototype.scrollIntoView;
  Element.prototype.scrollIntoView = function (this: Element) { scrolled.push(this); };
  const writeText = vi.fn(async () => undefined);
  vi.stubGlobal('navigator', { ...navigator, clipboard: { writeText } });
  try {
    await drawn();
    await vi.waitFor(() => expect(scrolled.some((element) => element.classList.contains('buttons'))).toBe(true));
    expect(one('add-device-copied')!.getAttribute('role')).toBe('status');
    expect(one('add-device-copied')!.textContent).toBe('');
    one<HTMLButtonElement>('add-device-copy')!.click();
    await vi.waitFor(() => { flushSync(); expect(one('add-device-copied')!.textContent).toBe(strings.group.copied); });
  } finally {
    vi.unstubAllGlobals();
    Element.prototype.scrollIntoView = own;
  }
});
