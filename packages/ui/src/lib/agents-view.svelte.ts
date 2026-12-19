/*
 * What another part of the window asks the Bots page to show: the form of a
 * new bot or the engine settings. The window's rail
 * holds those buttons on a desktop while the page owns the forms, so a request
 * is a counter the page answers once, on the machine it names.
 */

import type { Store } from './store.svelte';

export type AgentsIntent = { kind: 'new-bot' | 'engine' };

/** The request counter the page watches; the request itself stays outside the proxy, so its Store is compared as itself. */
export const agentsIntent = $state({ request: 0 });
let pending: { intent: AgentsIntent; store: Store } | null = null;

function ask(store: Store, intent: AgentsIntent): void {
  pending = { intent, store };
  agentsIntent.request += 1;
  store.showAgents();
}

/** Opens the Bots page on `store` with the form that creates a bot. */
export function newBot(store: Store): void { ask(store, { kind: 'new-bot' }); }
/** Opens the Bots page on `store` with the settings every bot shares. */
export function botEngine(store: Store): void { ask(store, { kind: 'engine' }); }

/** The pending request for `store`, taken: the page calls it once it is drawn. */
export function takeAgentsIntent(store: Store): AgentsIntent | null {
  if (!pending || pending.store !== store) return null;
  const { intent } = pending;
  pending = null;
  return intent;
}
