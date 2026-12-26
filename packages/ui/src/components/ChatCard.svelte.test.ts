import { expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type ChatView from './ChatView.svelte';
import ChatCard from './ChatCard.svelte';
import { LazyComponent } from '../lib/lazy-component.svelte';
import { Store } from '../lib/store.svelte';

test('a chat under a phone\'s list is built once the page is idle, and stays from then on', async () => {
  let idle: (() => void) | undefined;
  vi.stubGlobal('requestIdleCallback', (task: () => void) => { idle = task; return 1; });
  let built = 0;
  const chatView = new LazyComponent(async () => ({ default: (() => { built += 1; }) as unknown as typeof ChatView }));
  await chatView.load();
  const props = $state({ store: new Store(), activity: false, covered: true, chatView });
  const card = mount(ChatCard, { target: document.body, props });
  try {
    flushSync();
    expect(built).toBe(0);
    idle!();
    flushSync();
    expect(built).toBe(1);
    props.covered = false; flushSync();
    props.covered = true; flushSync();
    expect(built).toBe(1);
    await unmount(card);

    // On screen, it waits for nothing.
    props.covered = false;
    const shown = mount(ChatCard, { target: document.body, props });
    expect(built).toBe(2);
    await unmount(shown);
  } finally { vi.unstubAllGlobals(); }
});
