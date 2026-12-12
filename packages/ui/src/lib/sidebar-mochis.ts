import type { AgentWatch } from '@boite/contracts';
import type { RailBotState } from './app-rail';
import type { Store } from './store.svelte';
import type { Machine } from './workspace.svelte';
import type { TeamRow } from './teams.svelte';
import { agentDirectory } from './agent-directory.svelte';
import { splitDesk } from './agent-desk';
import { agentRows, type AgentRowData } from './agents.svelte';
import { experimentOn } from './experiments.svelte';
import { count } from './format';
import { fill, strings } from './strings';

/**
 * The Mochis category at the head of the desktop's list (SidebarMochis.svelte):
 * a fold like Inactive or No threads, a card per mochi or team inside it, in
 * the shape of a project card. The cards that need the user come first, then
 * those at work, then the rest, each group in the order the user dragged
 * (lib/rail-order.svelte.ts). A card at rest past the fourth folds under
 * "N more at rest".
 */

/**
 * A mochi's desk threads also stand under its card, while they are still in
 * hand; they stay in their project's card too. The one switch for that
 * double listing: false takes the rows off the cards and stops reading the
 * desks (MochiDeskRows.svelte, SidebarMochis.svelte).
 */
export const DESK_UNDER_MOCHI = true;

/** How many cards at rest show before "N more at rest" folds the others. */
export const RESTING_SHOWN = 4;

/** One card of the category: a mochi of some machine, or a team. `key` is its place in the rail order. */
export type MochiEntry = { key: string; state: RailBotState }
  & ({ kind: 'team'; team: TeamRow } | { kind: 'bot'; bot: { machine: Machine; row: AgentRowData } });

export function atRest(state: RailBotState): boolean {
  return state === 'idle' || state === 'paused';
}

/** Where a card sorts: what needs the user (a question, a permission, a failure), then work under way, then the rest. */
export type MochiGroup = 'asks' | 'working' | 'other';
export function mochiGroup(state: RailBotState): MochiGroup {
  if (state === 'waiting' || state === 'failed') return 'asks';
  if (state === 'working' || state === 'queued') return 'working';
  return 'other';
}
const GROUP_RANK: Record<MochiGroup, number> = { asks: 0, working: 1, other: 2 };

/**
 * The cards in drawn order: by group, each group keeping the order it was
 * given (the user's, from the rail order), then the cards at rest past
 * `RESTING_SHOWN` that `foldable` lets go, kept apart under the fold.
 */
export function orderMochis<T>(entries: readonly T[], stateOf: (entry: T) => RailBotState, foldable: (entry: T) => boolean = () => true): { shown: T[]; folded: T[] } {
  const sorted = entries.map((entry, index) => ({ entry, index, rank: GROUP_RANK[mochiGroup(stateOf(entry))] }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map(item => item.entry);
  const shown: T[] = [];
  const folded: T[] = [];
  let resting = 0;
  for (const entry of sorted) {
    if (!atRest(stateOf(entry)) || !foldable(entry)) { shown.push(entry); continue; }
    (++resting > RESTING_SHOWN ? folded : shown).push(entry);
  }
  return { shown, folded };
}

/** How many cards ask something of the user: the category's count, beside its name even folded. */
export function asksCount(states: readonly RailBotState[]): number {
  return states.filter(state => mochiGroup(state) === 'asks').length;
}

export type MochiLineTone = 'working' | 'waiting' | 'failed' | 'queued' | 'rest';
export interface MochiLine { tone: MochiLineTone; text: string; since: number | null }

/**
 * The line under a card's name: the step its turn is on and when that turn
 * started (the card counts the time from it), what it asks (drawn in the
 * waiting colour), why it failed, that its turn queues; at rest, Paused, its
 * next wake (`wake`, already in words) or Idle.
 */
export function mochiLine(state: RailBotState, facts: { step?: string | null; asking?: string | null; problem?: string | null; since?: number | null; wake?: string | null }): MochiLine {
  const words = strings.agents.state;
  if (state === 'working') return { tone: 'working', text: facts.step || words.working, since: facts.since ?? null };
  if (state === 'waiting') return { tone: 'waiting', text: facts.asking || words.waiting, since: null };
  if (state === 'failed') return { tone: 'failed', text: facts.problem || words.error, since: null };
  if (state === 'queued') return { tone: 'queued', text: words.queued, since: null };
  return { tone: 'rest', text: state === 'paused' ? words.paused : facts.wake || words.idle, since: null };
}

/** "3 more at rest", the fold under the cards shown. */
export function restingLabel(total: number): string {
  return fill(strings.sidebar.mochis.moreResting, { count: count(total) });
}

/**
 * The whole order after the keyboard moved `key` within the group it is
 * drawn in, so a move is always one the eye sees: `back` and `ahead` swap it
 * with its neighbour there, `first` and `last` send it to that group's ends.
 * Null when it does not move.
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

/**
 * The desk threads a card lists: those the mochi started, was handed or
 * follows (not the ones it only touched), while it still handles them (not
 * merged, finished or archived), in the order they were launched.
 */
export function deskInHand(watches: readonly AgentWatch[], agentId: string): AgentWatch[] {
  return splitDesk(watches.filter(watch => watch.agentId === agentId && watch.origin !== 'touched')).handling;
}

/** Some machine has a mochi to list: the sidebar stays drawn for them before any project (lib/list-absent.ts). */
export function mochisListed(stores: readonly Store[]): boolean {
  return experimentOn('resident-agents') && stores.some(store => agentRows(agentDirectory(store).snapshot).length > 0);
}
