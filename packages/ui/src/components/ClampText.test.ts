import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ClampText from './ClampText.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; });

test('a text unfolded in a row that a long list let go of comes back unfolded', async () => {
  const draw = () => { mounted = mount(ClampText, { target: document.body, props: { text: 'a question of many lines' } }); flushSync(); };
  vi.spyOn(Element.prototype, 'scrollHeight', 'get').mockReturnValue(200);
  vi.stubGlobal('ResizeObserver', class { constructor(private readonly measure: () => void) {} observe() { this.measure(); } disconnect() {} });
  const toggle = () => document.querySelector<HTMLButtonElement>('[data-testid=clamp-text-toggle]');
  const again = async () => { await unmount(mounted!); draw(); await vi.waitFor(() => expect(toggle()).not.toBeNull()); return toggle()!.ariaExpanded ?? toggle()!.getAttribute('aria-expanded'); };
  draw();
  await vi.waitFor(() => expect(toggle()).not.toBeNull());
  toggle()!.click();
  flushSync();
  expect(await again()).toBe('true');
  toggle()!.click();
  flushSync();
  expect(await again()).toBe('false');
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
