import type { Project, ThreadId, ThreadSummary } from '@boite/contracts';
import { inOrder } from './thread-order';
import type { Glance } from './store/glances.svelte';
import type { Machine } from './workspace.svelte';

/** A row of a list: a conversation where it lives. `glance` is what the lists read of it, `thread` what its row draws. */
export interface ListEntry<P extends Project | undefined = Project | undefined> {
  /** Thread ids can collide between machines. */
  key: string;
  machine: Machine;
  project: P;
  thread: ThreadSummary;
  glance: Glance;
}

const held = new WeakMap<Glance, ListEntry>();

export const entryKey = (machineId: string, threadId: ThreadId): string => JSON.stringify([machineId, threadId]);

/** The same object as long as nothing the lists read of the conversation moved, so a list draws again only the rows that did. */
export function listEntry<P extends Project | undefined>(machine: Machine, project: P, glance: Glance): ListEntry<P> {
  const known = held.get(glance);
  if (known?.machine === machine && known.project === project) return known as ListEntry<P>;
  const entry = { key: entryKey(machine.id, glance.id), machine, project, thread: glance.row, glance };
  held.set(glance, entry);
  return entry;
}

/** The conversations of some machines with their projects: all of them, or those Activity can speak of (`Glances.awake`). */
export function listEntries(machines: readonly Machine[], of: 'all' | 'awake'): ListEntry[] {
  return machines.flatMap(machine => {
    const projects = new Map(machine.store.projects.map(project => [project.id, project]));
    return machine.store.glances[of].map(glance => listEntry(machine, glance.projectId === null ? undefined : projects.get(glance.projectId), glance));
  });
}

/** Pins first, then the status order, then the last message (`thread-order.ts`). */
export function rankedEntries<E extends ListEntry>(entries: readonly E[]): E[] {
  return inOrder(entries, entry => entry.glance);
}
