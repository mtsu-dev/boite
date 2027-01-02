import { SvelteSet } from 'svelte/reactivity';
import type { Store } from './store.svelte';
import { offerSurface } from './panel-offer';
import { rightPanel } from './right-panel.svelte';

/** The conversations an agent's screen was seen in, by thread key, for this session: their list of panels has Screen. */
const seen = new SvelteSet<string>();
export const hasScreen = (threadKey: string): boolean => seen.has(threadKey);

/** Those whose panel already came forward for one. */
const offered = new Set<string>();

/**
 * Brings the Screen tab forward when the agent of the open conversation starts a program on a screen, as the Device
 * tab does for a device. Only the first one does: a play lasts a minute and the next one follows, so a tab the person
 * left or closed since stays as they left it. One already there when the conversation opens pulls nothing out.
 */
export function watchScreens(store: Store, threadId: string): () => void {
  const client = store.client;
  if (!client) return () => {};
  const key = store.threadKey(threadId), panel = rightPanel.for(key);
  let known: Set<string> | null = null;
  const off = client.on('screens.changed', (event) => {
    if (event.threadId !== threadId) return;
    const before = known;
    known = new Set(event.screens.map((screen) => screen.id));
    if (event.screens.length) seen.add(key);
    // Until the list is there, nobody knows which of them are new.
    if (!before || offered.has(key) || !event.screens.some((screen) => !before.has(screen.id))) return;
    offered.add(key);
    const tab = panel.surfaces.find((surface) => surface.kind === 'screen');
    offerSurface(panel, () => { if (tab) panel.activate(tab.id); else panel.open('screen'); });
  });
  void client.call('screens.list', { threadId }).then(
    ({ screens }) => { known ??= new Set(screens.map((screen) => screen.id)); if (screens.length) seen.add(key); },
    () => {}
  );
  return off;
}

/** Tests start from conversations that never had one. */
export function resetScreens(): void { seen.clear(); offered.clear(); }
