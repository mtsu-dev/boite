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
import { formatLocale } from './i18n.svelte';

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

/**
 * Where a card sorts: the mochis the user pinned (`pinned`, a zone of their own whatever their state), then what needs
 * the user (a question, a permission, a failure), then work under way, then the rest.
 */
export type MochiGroup = 'pinned' | 'asks' | 'working' | 'other';
export function mochiGroup(state: RailBotState, pinned = false): MochiGroup {
  if (pinned) return 'pinned';
  if (state === 'waiting' || state === 'failed') return 'asks';
  if (state === 'working' || state === 'queued') return 'working';
  return 'other';
}
const GROUP_RANK: Record<MochiGroup, number> = { pinned: 0, asks: 1, working: 2, other: 3 };

/**
 * The cards in drawn order: the pinned ones first, in the user's order and in
 * place whatever they do, so a favourite is always where the user left it;
 * then the others by group, each keeping the order it was given (the user's,
 * from the rail order); then the cards at rest past `RESTING_SHOWN` that
 * `foldable` lets go, kept apart under the fold. A pinned card is listed once,
 * in its zone, and never folds; what it asks still counts in the category's
 * head (`asksCount`), with the others'.
 */
export function orderMochis<T>(entries: readonly T[], stateOf: (entry: T) => RailBotState, foldable: (entry: T) => boolean = () => true, pinnedOf: (entry: T) => boolean = () => false): { pinned: T[]; shown: T[]; folded: T[] } {
  const sorted = entries.map((entry, index) => ({ entry, index, rank: GROUP_RANK[mochiGroup(stateOf(entry), pinnedOf(entry))] }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map(item => item.entry);
  const pinned: T[] = [];
  const shown: T[] = [];
  const folded: T[] = [];
  let resting = 0;
  for (const entry of sorted) {
    if (pinnedOf(entry)) { pinned.push(entry); continue; }
    if (!atRest(stateOf(entry)) || !foldable(entry)) { shown.push(entry); continue; }
    (++resting > RESTING_SHOWN ? folded : shown).push(entry);
  }
  return { pinned, shown, folded };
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

const wakeFormatters = new Map<string, Intl.DateTimeFormat>();
function formatWake(locale: string, key: string, options: Intl.DateTimeFormatOptions, value: Date | number): string {
  const fullKey = `${locale}\0${key}`;
  let formatter = wakeFormatters.get(fullKey);
  if (!formatter) {
    if (wakeFormatters.size > 32) wakeFormatters.clear();
    wakeFormatters.set(fullKey, formatter = new Intl.DateTimeFormat(locale, options));
  }
  return formatter.format(value);
}

/**
 * A card's next wake, its time at the card's right end, kept whole as the
 * column narrows: the time alone today, the short weekday before it within a
 * week, the date further on.
 */
export function wakeShort(at: number, now: number): string {
  const locale = formatLocale();
  const date = new Date(at);
  const time = formatWake(locale, 'hm', { hour: 'numeric', minute: '2-digit' }, date);
  const start = (value: number) => { const day = new Date(value); day.setHours(0, 0, 0, 0); return day.getTime(); };
  const days = Math.round((start(at) - start(now)) / 86_400_000);
  if (days === 0) return time;
  if (days > 0 && days < 7) return `${formatWake(locale, 'wd', { weekday: 'short' }, date)} ${time}`;
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  return sameYear
    ? formatWake(locale, 'dm', { day: 'numeric', month: 'short' }, date)
    : formatWake(locale, 'dmy', { day: 'numeric', month: 'short', year: 'numeric' }, date);
}

/**
 * The whole date of a wake, as the card says it once focused or hovered: in
 * this device's time. A mochi of another machine adds the zone, and the time
 * in its routine's own zone when that one differs.
 */
export function wakeFull(at: number, remote: { zone?: string | null } | null): string {
  const locale = formatLocale();
  const local = formatWake(locale, 'full-short', { dateStyle: 'full', timeStyle: 'short' }, at);
  if (!remote) return local;
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const zoned = formatWake(locale, 'full-long', { dateStyle: 'full', timeStyle: 'long' }, at);
  const zone = remote.zone;
  if (!zone || zone === here) return zoned;
  let there: string;
  try { there = formatWake(locale, `hm:${zone}`, { hour: 'numeric', minute: '2-digit', timeZone: zone }, at); } catch { return zoned; }
  return fill(strings.sidebar.mochis.wakeZone, { date: zoned, time: there, zone });
}
