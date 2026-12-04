import type { RailBotState } from './app-rail';
import type { Store } from './store.svelte';
import { agentDirectory } from './agent-directory.svelte';
import { agentRows } from './agents.svelte';
import { experimentOn } from './experiments.svelte';
import { count } from './format';
import { fill, strings } from './strings';

/**
 * The mochis at the head of the desktop's list (SidebarMochis.svelte). One
 * that has something in hand (a turn, a queued one, a question for you, a
 * failure) keeps a row in words; one idle or paused folds into a small face
 * after them, then "N at rest". Both keep the order the user dragged
 * (lib/rail-order.svelte.ts): the split never sorts.
 */
export function atRest(state: RailBotState): boolean {
  return state === 'idle' || state === 'paused';
}

export function splitMochis<T>(entries: readonly T[], stateOf: (entry: T) => RailBotState): { rows: T[]; resting: T[] } {
  const rows: T[] = [];
  const resting: T[] = [];
  for (const entry of entries) (atRest(stateOf(entry)) ? resting : rows).push(entry);
  return { rows, resting };
}

export type MochiLineTone = 'working' | 'waiting' | 'failed' | 'queued';
export interface MochiLine { tone: MochiLineTone; text: string; since: number | null }

/**
 * The live line under a row's name: the step its turn is on and when that
 * turn started (the row counts the time from it), what it asks (drawn in the
 * waiting colour), why it failed, or that its turn queues. None at rest.
 */
export function mochiLine(state: RailBotState, facts: { step?: string | null; asking?: string | null; problem?: string | null; since?: number | null }): MochiLine | null {
  const words = strings.agents.state;
  if (state === 'working') return { tone: 'working', text: facts.step || words.working, since: facts.since ?? null };
  if (state === 'waiting') return { tone: 'waiting', text: facts.asking || words.waiting, since: null };
  if (state === 'failed') return { tone: 'failed', text: facts.problem || words.error, since: null };
  if (state === 'queued') return { tone: 'queued', text: words.queued, since: null };
  return null;
}

/** "3 at rest", after the faces. */
export function restingLabel(total: number): string {
  return fill(strings.sidebar.mochis.resting, { count: count(total) });
}

/**
 * The whole order after the keyboard moved `key` within the group it is
 * drawn in, the rows or the faces, so a move is always one the eye sees:
 * `back` and `ahead` swap it with its neighbour there, `first` and `last`
 * send it to that group's ends. Null when it does not move.
 */
export function moveInGroup(order: readonly string[], group: readonly string[], key: string, to: 'back' | 'ahead' | 'first' | 'last'): string[] | null {
  const at = group.indexOf(key);
  if (at < 0) return null;
  const target = to === 'back' ? at - 1 : to === 'ahead' ? at + 1 : to === 'first' ? 0 : group.length - 1;
  if (target === at || target < 0 || target >= group.length) return null;
  const next = order.filter(id => id !== key);
  const anchor = next.indexOf(group[target]!);
  if (anchor < 0) return null;
  next.splice(target > at ? anchor + 1 : anchor, 0, key);
  return next;
}

/** Some machine has a mochi to list: the sidebar stays drawn for them before any project (lib/list-absent.ts). */
export function mochisListed(stores: readonly Store[]): boolean {
  return experimentOn('resident-agents') && stores.some(store => agentRows(agentDirectory(store).snapshot).length > 0);
}