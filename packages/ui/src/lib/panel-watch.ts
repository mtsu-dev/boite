import { watchDevices } from './device-watch';
import { watchScreens } from './screen-watch';
import type { Store } from './store.svelte';
import { watchWindows } from './window-watch';

/**
 * What the agent of the open conversation shows comes to the panel, here and on a phone: a simulator or emulator it
 * opens (docs/internals/devices.md), a desktop window it watches and its own screen (docs/internals/screens.md).
 */
export function watchPanel(store: Store, threadId: string): () => void {
  const stops = [watchDevices, watchWindows, watchScreens].map((watch) => watch(store, threadId));
  return () => stops.forEach((stop) => stop());
}
