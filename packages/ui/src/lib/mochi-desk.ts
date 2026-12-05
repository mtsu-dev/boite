import type { AgentWatch, ThreadSummary } from '@boite/contracts';
import { GroupLinks } from './group-links.svelte';
import { rowAsks } from './status-order';
import { projectRollup } from './thread-state';
import type { Machine } from './workspace.svelte';

/** One thread a mochi handles, on the machine of the group that holds it. */
export type DeskThread = { machine: Machine; thread: ThreadSummary };

/**
 * The threads under a card of the sidebar's Mochis category (`deskInHand`'s watches), as this client holds them: a
 * watch without `coreId` lives on the mochi's machine, else on the machine of the group with that core. A thread no
 * store holds yet is left out.
 */
export function deskThreads(machine: Machine, watches: readonly AgentWatch[], machines: readonly Machine[]): DeskThread[] {
  return watches.flatMap(watch => {
    const owner = watch.coreId === undefined ? machine : machines.find(entry => GroupLinks.coreOf(entry) === watch.coreId);
    const thread = owner?.store.threads.find(entry => entry.id === watch.threadId);
    return owner && thread ? [{ machine: owner, thread }] : [];
  });
}

/** Whether `threadId` open on `active` (the window's machine) is one of these. */
export function holdsOpen(threads: readonly DeskThread[], active: Machine['store'], threadId: string | undefined): boolean {
  return threadId !== undefined && threads.some(({ machine, thread }) => machine.store === active && thread.id === threadId);
}

/** What a folded card's line says of its threads, as a folded project's does (ProjectRollup.svelte): the most urgent state and its count, never Done. */
export function deskRollup(threads: readonly DeskThread[]): ReturnType<typeof projectRollup> {
  const owners = new Map(threads.map(({ machine, thread }) => [thread, machine.store]));
  const rollup = projectRollup([...owners.keys()], thread => rowAsks(owners.get(thread)!, thread.id));
  return rollup && rollup.kind !== 'done' ? rollup : null;
}
