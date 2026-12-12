import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import TelemetrySettings from './TelemetrySettings.svelte';
import { FakeClient } from '../lib/fake-client';
import { RpcFailure } from '../lib/rpc-error';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';

let view: ReturnType<typeof mount> | undefined;
let store: Store | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  store?.client?.close(); store?.detach(); store = undefined;
  document.body.innerHTML = '';
});
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);

async function card(state: { configured: boolean }, failure?: RpcFailure) {
  store = new Store();
  const client = new FakeClient({ delayMs: 0 });
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'telemetry.state') return { mode: 'enhanced', configured: state.configured, pendingDeletion: true, undecided: false };
    if (failure && (method === 'telemetry.export' || method === 'telemetry.retryForget')) throw failure;
    return call(method as never, params as never);
  }) as never);
  store.attach(client); await store.connect();
  view = mount(TelemetrySettings, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(one('telemetry-export')).not.toBeNull(); });
}

test('a build without a relay offers no export or deletion it cannot do, and says why on the buttons', async () => {
  await card({ configured: false });
  expect(one<HTMLButtonElement>('telemetry-export')!.disabled).toBe(true);
  expect(one<HTMLButtonElement>('telemetry-retry')!.disabled).toBe(true);
  expect(one('telemetry-export')!.title).toBe(strings.telemetry.unconfigured);
});

test('a relay that does not answer is said once, in words, beside the buttons', async () => {
  await card({ configured: true }, new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'telemetry: deletion is still pending; retry when the relay is available' }));
  one<HTMLButtonElement>('telemetry-retry')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('telemetry-error')?.textContent).toBe(strings.telemetry.relayDown); });
  expect(one('telemetry-error')!.textContent).not.toContain('RpcFailure');
  expect(store!.error).toBeNull();
});

test('a choice made in another window shows here when this one comes back to the front', async () => {
  const shown = { mode: 'enhanced' };
  store = new Store();
  const client = new FakeClient({ delayMs: 0 });
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'telemetry.state') return { mode: shown.mode, configured: true, pendingDeletion: shown.mode !== 'enhanced', undecided: false };
    return call(method as never, params as never);
  }) as never);
  store.attach(client); await store.connect();
  view = mount(TelemetrySettings, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(one<HTMLInputElement>('telemetry-enhanced')?.checked).toBe(true); });
  shown.mode = 'basic';
  window.dispatchEvent(new Event('focus'));
  await vi.waitFor(() => { flushSync(); expect(one<HTMLInputElement>('telemetry-enhanced')!.checked).toBe(false); });
  expect(one<HTMLInputElement>('telemetry-basic')!.checked).toBe(true);
  expect(document.body.textContent).toContain(strings.telemetry.pending);
});
