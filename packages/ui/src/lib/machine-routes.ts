// Owns the ways to one core: which entries reach it, and where the window goes when the one on screen does not.
import { signsFor } from './endpoint';
import type { Store } from './store.svelte';
import type { Machine, Workspace } from './workspace.svelte';

/** The core an entry reaches, with the names its projects are drawn under (`projectKey`): as it said, or as the copy kept here does before any hello. */
export function reaches({ store }: Machine): string | null {
  const said = store.core ?? store.startupProjectIdentity, coreId = store.core?.coreId ?? store.startupCoreId;
  return said?.hostname && coreId ? JSON.stringify([coreId, said.hostname, said.dataDir, said.channel]) : null;
}

/**
 * Where the core of an entry that does not answer answers this window: an entry paired by hand, or one the group brought
 * for that very core. The core a machine of the group says it is counts for nothing.
 */
export function answersAt(workspace: Workspace, away: Store): Machine | undefined {
  const entry = away.connection === 'ready' || away.localCore ? undefined : workspace.machines.find((m) => m.store === away);
  const core = entry === undefined ? null : reaches(entry);
  return core === null ? undefined : workspace.machines.find((m) => m.store.connection === 'ready' && reaches(m) === core
    && (m.coreId ?? signsFor(m.id) ?? m.store.core?.coreId) === m.store.core?.coreId);
}

/** A socket that only closed is open again by then, on the page as it was read. */
export const FOLLOW_AFTER_MS = 3_000;

/**
 * A machine out of reach where it was paired, reached another way: the window goes there, on the conversation it shows.
 * It stays while something written on this entry has not reached the machine: that waits in this entry. Returns what
 * takes it back.
 */
export function followMachine(workspace: Workspace): (() => void) | undefined {
  const { active } = workspace, there = workspace.settled ? answersAt(workspace, active) : undefined;
  if (!there || active.page !== 'chat' || active.unsent) return undefined;
  const soon = setTimeout(() => void workspace.select(there.store, active.openThread?.id), FOLLOW_AFTER_MS);
  return () => clearTimeout(soon);
}
