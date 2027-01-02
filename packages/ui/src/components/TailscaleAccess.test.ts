import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { TailscaleStatus } from '@boite/contracts';
import type { Store } from '../lib/store.svelte';
import TailscaleAccess from './TailscaleAccess.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

test('a Tailscale that cannot be read says one thing: why, when that is known', async () => {
  const nothing = { dnsName: null, url: null, servedTarget: null, target: 'http://127.0.0.1:7337', publicUrlMatches: false };
  for (const [detail, said] of [['permission-denied', 'sudo tailscale set'], ['timeout', 'did not answer in time'], ['unknown', 'did not answer as expected']] as const) {
    const status = { ...nothing, state: 'error', detail } as TailscaleStatus;
    const store = { owner: true, connection: 'ready', policy: null, client: { call: vi.fn(async () => status) } };
    mounted = mount(TailscaleAccess, { target: document.body, props: { store: store as unknown as Store } });
    await vi.waitFor(() => { flushSync(); expect(document.querySelector('[data-testid=tailscale-access]')?.getAttribute('data-state')).toBe('error'); });
    expect(document.querySelector('[data-testid=tailscale-state]')?.textContent).toContain(said);
    expect(document.querySelector('[data-testid=tailscale-detail]')).toBeNull();
    await unmount(mounted);
    mounted = undefined;
  }
});
