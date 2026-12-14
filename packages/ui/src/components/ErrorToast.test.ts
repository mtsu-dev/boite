import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ThreadSummary } from '@boite/contracts';
import { test } from '../test/fake-client';
import ErrorToast from './ErrorToast.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => { if (mounted) await unmount(mounted); mounted = undefined; document.body.innerHTML = ''; vi.useRealTimers(); });

test('a subagent\'s failure leaves on its own, as its row in Subagents keeps it; a conversation\'s own stays', async ({ ready }) => {
  const { store } = await ready();
  const parent = store.threads.find(thread => !thread.parentThreadId)!;
  const child = { ...parent, id: 'helper-child', title: 'Check the parser', parentThreadId: parent.id } as ThreadSummary;
  store.threads = [...store.threads, child];
  vi.useFakeTimers();
  mounted = mount(ErrorToast, { target: document.body, props: { store, pairingScreen: false, onopen: () => {} } });

  store.error = child.title;
  store.errorThreadId = child.id;
  flushSync();
  expect(document.querySelector('[data-testid=error-toast]')).not.toBeNull();
  vi.advanceTimersByTime(5_000);
  flushSync();
  expect(store.error).toBeNull();

  store.error = parent.title;
  store.errorThreadId = parent.id;
  flushSync();
  vi.advanceTimersByTime(60_000);
  flushSync();
  expect(store.error).toBe(parent.title);
  expect(store.errorThreadId).toBe(parent.id);
});
