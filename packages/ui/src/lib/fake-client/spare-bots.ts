import type { Store } from '../store.svelte';

/**
 * `?fake=1&machines=1&spare=1`: each machine made its own Contacts mochi
 * before the group picked this window's machine as its Mochis machine, so
 * Builder's is a copy the group does not use and its menu archives it.
 */
export async function spareBots(store: Store, remote: Store): Promise<void> {
  if (!store.client || !remote.client) return;
  await Promise.all([store.client.call('agents.builtin.ensure', { kind: 'contacts' }), remote.client.call('agents.builtin.ensure', { kind: 'contacts' })]);
  const group = await store.client.call('group.get', {});
  if (group?.self) await store.client.call('group.botsHome', { coreId: group.self });
  await Promise.all([store.loadGroup(), remote.loadGroup()]);
}
