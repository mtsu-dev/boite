import { EXPERIMENTS_STORAGE_KEY } from './experiments';
import { desktopShell } from './shell-platform';
import type { Store } from './store.svelte';
import { workspace } from './workspace.svelte';

/** The id the rich presence had while it was an experiment, kept in this device's list (`boite.experiments`). */
export const FORMER_PRESENCE_EXPERIMENT = 'discord-presence';

/** Whether this machine shows the rich presence: its `discordPresence` setting, off by default. */
export function presenceOn(store: Store | null | undefined): boolean {
  return store?.settings?.discordPresence === true;
}

/** The core this desktop app started, once connected: its chat apps' sockets are on its machine, and its setting decides. */
export function presenceCore(): Store | null {
  if (!desktopShell()) return null;
  return workspace.machinesOr(workspace.active).find(machine => machine.store.localCore && machine.store.connection === 'ready')?.store ?? null;
}

/** Whether this device had the experiment on before it became a setting: the raw stored list, which a current app no longer reads. */
function hadPresenceExperiment(): boolean {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(EXPERIMENTS_STORAGE_KEY) ?? '[]');
    return Array.isArray(parsed) && parsed.includes(FORMER_PRESENCE_EXPERIMENT);
  } catch {
    return false;
  }
}

const carrying = new WeakSet<Store>();

/**
 * A desktop app that had the experiment on keeps the presence on: the first
 * time it finds its own core with the setting never saved, it saves it on.
 * A setting already saved, on or off, is the owner's choice and stays. True
 * when it saved.
 */
export async function carryPresenceExperiment(store: Store): Promise<boolean> {
  if (carrying.has(store) || !store.owner || !store.settings || store.settings.discordPresence !== undefined || !hadPresenceExperiment()) return false;
  carrying.add(store);
  try {
    return await store.saveSettings({ discordPresence: true });
  } finally {
    carrying.delete(store);
  }
}

/**
 * Whether the desktop app shows the presence now: the setting of the core it
 * started. A device that had the experiment on carries it there first. Read
 * from an effect, so it runs again as that core connects and its settings land.
 */
export function presenceWanted(): boolean {
  const local = presenceCore();
  if (local) void carryPresenceExperiment(local);
  return presenceOn(local);
}
