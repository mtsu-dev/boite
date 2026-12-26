import { NEEDS_RANK, statusRank, type ThreadState } from '@boite/contracts';

/** The status order and a row's asks: Activity's derivation, shared with the core (contracts/src/activity.ts). */
export { rowAsks, type RowSource } from '@boite/contracts';

/** What "Needs you" holds everywhere (Activity's section, the rail's badge, a project's header): the user's turn and failures to act on. */
export function needsYou(state: ThreadState | null): boolean {
  return statusRank(state) <= NEEDS_RANK;
}

/** At work: a turn, its delegated agents', what it left running or a pull request it watches. Nothing for the user to do yet. */
export function atWork(state: ThreadState | null): boolean {
  return state !== null && state !== 'done' && !needsYou(state) && state !== 'interrupted';
}

/**
 * How every list marks a state: the user's own (their turn, a failure) by a
 * dot or a "!" disc, work by the accent arc, news ("Done") and rest by no
 * mark. A marked state carries its word beside the mark (ThreadState.svelte).
 */
export function stateForm(state: ThreadState | null): 'act' | 'work' | null {
  if (state === 'waiting' || state === 'error' || state === 'interrupted') return 'act';
  return state === null || state === 'done' ? null : 'work';
}

/** A row says this state in words before its time: every marked state, and "Done" (ThreadState.svelte). */
export function rowSaysState(state: ThreadState | null): boolean {
  return state === 'done' || stateForm(state) !== null;
}
