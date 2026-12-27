/*
 * Keeps the rich presence of this computer true while its switch is on (the
 * `discordPresence` setting of the core this desktop app started):
 * the words come from every machine's work (`activity.ts`), and the core this
 * desktop app started shows them in the chat apps listening here
 * (`presence.set`, docs/internals/presence.md). Off, or the app gone, the
 * presence is cleared.
 */
import { untrack } from 'svelte';
import { type PresenceActivity, type PresenceStatus, type ThreadSummary } from '@boite/contracts';
import { experimentOn } from '../experiments.svelte';
import { presenceCore, presenceOn } from '../presence-switch';
import type { Store } from '../store.svelte';
import { dayEdges, totalTokens } from '../usage';
import { subagentsWorkingIn, threadsAndMochisWorkingIn } from '../work-counts';
import { followAgentDirectories } from '../agent-directory.svelte';
import { workspace } from '../workspace.svelte';
import { presenceActivity, type PresenceWork } from './activity';
import { whipsAcross, whipTally } from '../whip/tally.svelte';

/** This device's choice to name the projects: off by default, since a profile is seen by everyone on the friend list. */
export const SHOW_PROJECTS_KEY = 'boite.presence.projects';
/** This device's choice to show the whips cracked today: off by default, a choice for the ones who whip. */
export const SHOW_WHIPS_KEY = 'boite.presence.whips';

/** How often the tokens of the day are read again while nothing starts or ends: the long turns, and midnight. */
const TOKENS_EVERY_MS = 60_000;
/** A burst of turns that end together asks for the day's tokens once. */
const TOKENS_SETTLE_MS = 1_500;

/**
 * The tokens one machine's finished turns burned since local midnight; null
 * when it could not say. A private conversation still open is in the day's
 * sums until it is erased: the core says what it and every thread below it
 * spent, archived ones included, and that is taken back out, since a profile
 * is seen by everyone on the friend list. An older core does not say it, so
 * its machine counts nothing rather than the private turns.
 */
export async function tokensToday(store: Store, now = Date.now()): Promise<number | null> {
  const client = store.client;
  if (!client || store.connection !== 'ready') return null;
  try {
    const history = await client.call('usage.history', { edges: dayEdges(1, now) });
    if (!history.incognito) return null;
    const all = history.rows.reduce((sum, row) => sum + totalTokens(row.usage), 0);
    return Math.max(0, all - totalTokens(history.incognito));
  } catch {
    return null;
  }
}

function readSwitch(key: string): boolean {
  try { return window.localStorage.getItem(key) === '1'; } catch { return false; }
}

/**
 * Today's tokens over every machine that answered, null when none did. One
 * `now` for all of them, so a read across midnight never sums two days.
 */
export async function tokensAcross(stores: readonly Store[], now = Date.now()): Promise<number | null> {
  const totals = (await Promise.all(stores.map(store => tokensToday(store, now)))).filter((total): total is number => total !== null);
  return totals.length > 0 ? totals.reduce((sum, total) => sum + total, 0) : null;
}

/**
 * The work on one machine, as the rail counts it (`work-counts.ts`): its
 * conversations at work and, with Mochis on, each mochi at work as an agent
 * too, then their subagents. A mochi waiting on the user is not at work, as a
 * conversation asking is not. Private ones and every thread below them are
 * left out, and only a row its core vouches for (`incognitoParent` false)
 * counts, so a row an older core sent, still held after an upgrade until the
 * new list arrives, shows nothing.
 */
export function storeWork(store: Store): PresenceWork[] {
  const names = new Map(store.projects.map(project => [project.id, project.name]));
  const shown = (thread: ThreadSummary) => !thread.incognito && thread.incognitoParent === false;
  const work = (thread: ThreadSummary, child: boolean): PresenceWork => ({
    project: thread.projectId ? names.get(thread.projectId) ?? null : null,
    child,
    at: thread.runningSince ?? thread.requestSince ?? thread.updatedAt,
  });
  return [
    ...threadsAndMochisWorkingIn(store, experimentOn('resident-agents')).filter(shown).map(thread => work(thread, false)),
    ...subagentsWorkingIn(store).filter(shown).map(thread => work(thread, true)),
  ];
}

class PresencePublisher {
  showProjects = $state(readSwitch(SHOW_PROJECTS_KEY));
  showWhips = $state(readSwitch(SHOW_WHIPS_KEY));
  /** What the core last said: which chat apps show it. Null before the first answer. */
  status = $state.raw<PresenceStatus | null>(null);
  /** The tokens every connected machine burned today, null before the first answer. */
  tokens = $state<number | null>(null);
  /** The whips every connected machine kept since midnight, null before the first answer. */
  whips = $state<number | null>(null);
  /** Which reading is the latest asked, so a slow answer does not replace a newer one. */
  #tokensAsk = 0;
  #whipsAsk = 0;
  /** How often the core spoke of the chat apps: what it says since a question is newer than the answer, which can come after it. */
  #told = 0;
  #settle: ReturnType<typeof setTimeout> | null = null;
  /** When the current stretch of work began, kept while any agent works so a finished one does not reset the timer. */
  #since: number | null = null;
  /** The timer counts no further back than this app's start: a question left waiting for days is not days of play. */
  readonly #opened = Date.now();
  #stop: (() => void) | null = null;

  /** The core this desktop app started, once connected: the chat apps' sockets are on its machine. */
  get local(): Store | null {
    return presenceCore();
  }

  /** Whether the presence shows: this desktop app's own core is connected and its switch is on. */
  get on(): boolean {
    return presenceOn(this.local);
  }

  /** The activity now, for the chat apps and the Settings preview alike. */
  activity(): PresenceActivity {
    const work = workspace.machinesOr(workspace.active).flatMap(machine => storeWork(machine.store));
    if (work.length === 0) this.#since = null;
    else this.#since ??= Math.max(this.#opened, Math.min(...work.map(each => each.at)));
    // Shown, the count reads 0 until the first answer: the line is there from the moment the switch is on.
    return presenceActivity(work, { projects: this.showProjects, startedAt: this.#since, tokensToday: this.tokens, whipsToday: this.showWhips ? this.whips ?? 0 : null });
  }

  /** Reads the day's tokens from every connected machine and sums those that answered. */
  async refreshTokens(): Promise<void> {
    const ask = ++this.#tokensAsk;
    const total = await tokensAcross(workspace.machinesOr(workspace.active).map(machine => machine.store));
    if (ask !== this.#tokensAsk) return;
    this.tokens = total;
  }

  /** Reads today's whips from every connected machine: they reset at local midnight, as the tokens. */
  async refreshWhips(): Promise<void> {
    const ask = ++this.#whipsAsk;
    const total = await whipsAcross(workspace.machinesOr(workspace.active).map(machine => machine.store));
    if (ask !== this.#whipsAsk) return;
    this.whips = total;
  }

  setShowProjects(on: boolean): void {
    this.showProjects = on;
    try { window.localStorage.setItem(SHOW_PROJECTS_KEY, on ? '1' : '0'); } catch { /* the choice lasts this session */ }
  }

  setShowWhips(on: boolean): void {
    this.showWhips = on;
    try { window.localStorage.setItem(SHOW_WHIPS_KEY, on ? '1' : '0'); } catch { /* the choice lasts this session */ }
    if (on) void this.refreshWhips();
  }

  /** Follows the work and the switch until the app closes; once. */
  start(): void {
    if (this.#stop !== null) return;
    this.#stop = $effect.root(() => {
      // The mochis at work count as agents: their machines' agents snapshot stays loaded while the presence shows.
      followAgentDirectories(() => workspace.machinesOr(workspace.active).map(machine => machine.store), () => this.on && experimentOn('resident-agents'));
      // Who the presence went to, and as what: a change of thread that changes no word sends nothing.
      let shown: { store: Store; generation: number; text: string } | null = null;
      $effect(() => {
        const store = this.local;
        const activity = store && presenceOn(store) ? this.activity() : null;
        const target = store && activity ? { store, generation: store.clientGeneration, text: JSON.stringify(activity) } : null;
        if (shown && target && shown.store === target.store && shown.generation === target.generation && shown.text === target.text) return;
        // Off now, or another core: the one that showed it clears it. A client that reconnected has a new socket, whose close already cleared it.
        if (shown && (!target || shown.store !== target.store) && shown.store.client && shown.store.clientGeneration === shown.generation) {
          void shown.store.client.call('presence.set', { activity: null }).catch(() => {});
        }
        shown = target;
        if (!target || !activity) { this.status = null; return; }
        const told = this.#told;
        void target.store.client?.call('presence.set', { activity }).then(status => { if (shown === target && told === this.#told) this.status = status; }, () => {});
      });
      // The day's tokens: read again when a conversation starts or ends or a machine connects, since a turn's usage lands as it ends, and every minute.
      let worked = '';
      $effect(() => {
        if (!this.on) { worked = ''; return; }
        // A machine that connects counts too.
        const now = workspace.machinesOr(workspace.active).map(machine => [machine.store.connection, ...storeWork(machine.store).map(each => `${each.at}:${each.child}`)].join(',')).join(';');
        if (now === worked) return;
        worked = now;
        // Not the effect's cleanup: a pass that changes nothing must not cancel the reading a change asked for.
        if (this.#settle !== null) clearTimeout(this.#settle);
        this.#settle = setTimeout(() => { this.#settle = null; void this.refreshTokens(); }, TOKENS_SETTLE_MS);
      });
      $effect(() => {
        if (!this.on) return;
        const whips = this.showWhips;
        if (whips) void this.refreshWhips();
        const every = setInterval(() => { void this.refreshTokens(); if (whips) void this.refreshWhips(); }, TOKENS_EVERY_MS);
        return () => clearInterval(every);
      });
      // A crack from this app counts at once, the core having kept it; a burst is read back once, when it settles.
      let cracks = whipTally.cracks;
      let whipSettle: ReturnType<typeof setTimeout> | null = null;
      $effect(() => {
        const now = whipTally.cracks;
        const added = now - cracks;
        cracks = now;
        if (added <= 0 || !this.on || !this.showWhips) return;
        this.#whipsAsk += 1;
        this.whips = (untrack(() => this.whips) ?? 0) + added;
        if (whipSettle !== null) clearTimeout(whipSettle);
        whipSettle = setTimeout(() => { whipSettle = null; void this.refreshWhips(); }, TOKENS_SETTLE_MS);
      });
      // The chat apps that come and go while it shows.
      $effect(() => {
        const client = this.local?.client;
        if (!client || !this.on) return;
        return client.on('presence.status', (status) => { this.#told += 1; this.status = status; });
      });
    });
  }
}

export const presence = new PresencePublisher();
