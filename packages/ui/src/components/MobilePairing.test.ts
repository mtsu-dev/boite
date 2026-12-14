import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { Store } from '../lib/store.svelte';
import MobilePairing from './MobilePairing.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});

test('a phone not paired yet gets the pairing screen with no bottom bar whose places have nothing to show', () => {
  mounted = mount(MobilePairing, { target: document.body, props: { store: new Store(), onpaired: vi.fn() } });
  flushSync();
  expect(document.querySelector('[data-testid=mobile-header]')).not.toBeNull();
  expect(document.querySelector('[data-testid=mobile-tabs]')).toBeNull();
});
