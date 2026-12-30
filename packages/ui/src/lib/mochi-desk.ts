import type { AgentWatch, ThreadSummary } from '@boite/contracts';
import { GroupLinks } from './group-links.svelte';
import { atWork, needsYou } from './status-order';
import type { ProjectHold } from './project-hold.svelte';
import type { Machine } from './workspace.svelte';

/** One thread a mochi handles, on the machine of the group that holds it. */
export type DeskThread = { machine: Machine; thread: ThreadSummary };

/**
 * The threads under a card of the sidebar's Mochis category (`deskInHand`'s watches), as this client holds them: a
 * watch without `coreId` lives on the mochi's machine, else on the machine of the group with that core. A thread no
 * store holds yet is left out. The ones that need the user come first, then the ones at work, each in the watches' order.
 */
export function deskThreads(machine: Machine, watches: readonly AgentWatch[], machines: readonly Machine[]): DeskThread[] {
  const threads = watches.flatMap(watch => {
    const owner = watch.coreId === undefined ? machine : machines.find(entry => GroupLinks.coreOf(entry) === watch.coreId);
    const thread = owner?.store.rowOf(watch.threadId);
    return owner && thread ? [{ machine: owner, thread }] : [];
  });
  const rank = (row: DeskThread) => waits(row) ? 0 : atWork(stateOf(row)) ? 1 : 2;
  return threads.sort((a, b) => rank(a) - rank(b));
}

/**
 * The threads under each card as drawn. While the mouse is over the list each keeps its place: a click that reads a
 * failure ranks it last, and one that is over would let what is under it come up. It goes once the mouse has left.
 */
export class DrawnDesks {
  #drawn = new Map<string, DeskThread[]>();

  /** Those of the card `key`: `live` when nothing holds them. A change of `open` puts them in order again. */
  of(key: string, live: DeskThread[], open: boolean, machines: readonly Machine[], hold: ProjectHold | undefined): DeskThread[] {
    const id = ({ machine, thread }: DeskThread) => `${machine.id}:${thread.id}`;
    const known = new Set(live.map(id));
    const over = (hold?.held ? this.#drawn.get(key) ?? [] : []).filter(row => !known.has(id(row))).flatMap(row => {
      const machine = machines.find(entry => entry.id === row.machine.id);
      const thread = machine?.store.rowOf(row.thread.id);
      return machine && thread ? [{ machine, thread }] : [];
    });
    const rows = hold?.order(key, [...live, ...over], id, String(open)) ?? live;
    this.#drawn.set(key, rows);
    return rows;
  }
}

function stateOf({ machine, thread }: DeskThread) {
  return machine.store.stateOf(thread.id);
}

/** Needs the user: their turn, or a failure until they read it, as Activity counts one. */
function waits(row: DeskThread): boolean {
  const state = stateOf(row);
  return needsYou(state) && (state !== 'error' || row.thread.unread);
}

/** Whether `threadId` open on `active` (the window's machine) is one of these. */
export function holdsOpen(threads: readonly DeskThread[], active: Machine['store'], threadId: string | undefined): boolean {
  return threadId !== undefined && threads.some(({ machine, thread }) => machine.store === active && thread.id === threadId);
}

/** What the stack of these threads says of them (MochiStack.svelte): how many need the user, failures alone wearing their own mark, then how many are at work. */
export function deskTells(threads: readonly DeskThread[]): { kind: 'waiting' | 'error' | 'working'; count: number }[] {
  const needs = threads.filter(waits).map(stateOf);
  return [
    { kind: needs.includes('waiting') ? 'waiting' as const : 'error' as const, count: needs.length },
    { kind: 'working' as const, count: threads.filter(row => atWork(stateOf(row))).length }
  ].filter(tell => tell.count > 0);
}
