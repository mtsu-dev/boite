import { watchDevices } from './device-watch';
import { watchScreens } from './screen-watch';
import type { Store } from './store.svelte';
import { watchWindows } from './window-watch';

/**
 * Another one each time the connection is back, and null while it is gone. What a surface was told before may be over:
 * the client is the same one after a reconnection, and what happened meanwhile was told to nobody.
 */
export function connectionRound(store: Store): string | null {
  return store.client && store.connection === 'ready' ? `${store.clientGeneration}:${store.returns}` : null;
}

/**
 * What the agent of the open conversation shows comes to the panel, here and on a phone: a simulator or emulator it
 * opens (docs/internals/devices.md), a desktop window it watches and its own screen (docs/internals/screens.md).
 */
export function watchPanel(store: Store, threadId: string): () => void {
  const stops = [watchDevices, watchWindows, watchScreens].map((watch) => watch(store, threadId));
  return () => stops.forEach((stop) => stop());
}
