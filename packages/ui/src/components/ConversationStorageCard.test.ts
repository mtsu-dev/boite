import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import ConversationStorageCard from './ConversationStorageCard.svelte';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { strings } from '../lib/strings';

let running: Record<string, unknown> | null = null;
const cleanups: (() => void)[] = [];
afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  for (const cleanup of cleanups.splice(0)) cleanup();
  document.body.innerHTML = '';
});
async function settle() { for (let i = 0; i < 6; i++) { flushSync(); await tick(); await new Promise(done => setTimeout(done, 0)); } }
const at = (testid: string) => document.querySelector<HTMLElement>(`[data-testid=${testid}]`);

test('how long conversations stay is one choice that says what it does, and an older core has none', async () => {
  const store = new Store(), client = new FakeClient({ delayMs: 0 });
  store.attach(client); await store.connect();
  cleanups.push(() => { store.detach(); client.close(); });
  running = mount(ConversationStorageCard, { target: document.body, props: { store } });
  await settle();
  const { effects } = strings.settings.storage;
  expect(at('conversation-storage-thirty-days')!.ariaPressed).toBe('true');
  expect(at('conversation-storage-effect')!.textContent).toBe(effects['thirty-days']);
  at('conversation-storage-persistent')!.click();
  await settle();
  expect((await client.call('settings.get', {})).conversationStorage).toBe('persistent');
  expect(at('conversation-storage-effect')!.textContent).toBe(effects.persistent);

  const { conversationStorage: _, ...older } = store.settings!;
  store.settings = older;
  await settle();
  expect(at('conversation-storage')).toBeNull();
});
