import { WsClient, type Client, type ClientState } from '../client';
import { confirm } from '../confirm.svelte';
import { fromTauri, restartTauriCore, shellEndpointError, takeShellRestartGeneration, type Endpoint } from '../endpoint';
import { keptText } from '../kept-words';
import { desktopShell } from '../shell-platform';
import { fill, strings } from '../strings';
import { STEADY_MS } from '../ws-client-utils';
import type { Connection } from './connection.svelte';
import type { StoreContext } from './context';

/** How long a first connection is left to itself, and the soonest a start that failed is asked for again. */
export const LOCAL_RECOVERY_MS = 4_000;
/** The second ask, when the page lost its core again right after the first, or could not reach the one the shell named. */
export const LOCAL_REASK_MS = 250;
/** The longest wait between two asks while the shell's core keeps failing to start. */
const LOCAL_RECOVERY_MAX_MS = 60_000;
const FORCE_RESTART_SILENCE_MS = 30_000;

/**
 * The core this shell started, lost: the shell is asked for it at once. It answers when that core serves again, or
 * starts the next one when the old one exited (a crash, a kill, a restart asked for in Settings), and the store connects
 * there without waiting out its own retries. A start that fails (a full disk, #596) is said, and asked again twice as
 * late each time up to `LOCAL_RECOVERY_MAX_MS`, until a core answers. A client closed on purpose ("Stop this core") is
 * not watched: that stop is meant to hold.
 */
export class LocalCoreRecovery {
  #ask: ReturnType<typeof setTimeout> | null = null;
  /** The wait before the next ask: none after a connection that held. */
  #wait = 0;
  #readyAt = 0;
  #offerTimer: ReturnType<typeof setTimeout> | null = null;
  #offer = $state<number | null>(null);
  #restarting = $state(false);
  /** Moves on every stop, so an ask still out from an earlier loss never reschedules. */
  #generation = 0;
  /** This client was connected before. */
  #known = false;
  #asked = false;
  /** What the first hello failed with, until the shell has answered. */
  #kept: unknown = null;

  constructor(private readonly ctx: StoreContext, private readonly connection: Connection, private readonly move: (endpoint: Endpoint) => Promise<void>) {}

  /**
   * The first hello failed and the shell was not asked for its core yet. A core that dies at the start is mostly back by
   * then; if not, the shell says why, in words that a socket does not have, or this failure is said once it has none.
   */
  keeps(failure: unknown): boolean {
    if (!desktopShell() || this.#ask === null || this.#known || this.#asked) return false;
    this.#kept = failure;
    return true;
  }

  /** `known`: this client has been connected before, so what it lost is a core that ran. */
  watch(client: Client, state: ClientState, known: boolean): void {
    if (state !== 'connecting' || !this.connection.localCore) {
      if (state === 'ready') this.#readyAt = Date.now();
      this.#clearOffer();
      if (this.#ask !== null) clearTimeout(this.#ask);
      this.#ask = null;
      this.#generation += 1;
      this.#asked = false;
      this.#kept = null;
      return;
    }
    if (this.#ask !== null) return;
    this.#known = known;
    if (!known) this.#wait = LOCAL_RECOVERY_MS;
    else if (Date.now() - this.#readyAt >= STEADY_MS) this.#wait = 0;
    this.#recover(client);
  }

  #recover(client: Client): void {
    const generation = this.#generation;
    const lost = () => this.ctx.client === client && client.state === 'connecting';
    this.#ask = setTimeout(() => {
      if (!lost()) { this.#ask = null; return; }
      this.#wait = Math.min(Math.max(this.#wait * 2, LOCAL_REASK_MS), LOCAL_RECOVERY_MAX_MS);
      void this.follow(client, true).then((outcome) => {
        if (generation !== this.#generation) return;
        this.#ask = null;
        this.#asked = true;
        if (outcome === 'refused') this.#wait = Math.max(this.#wait, LOCAL_RECOVERY_MS);
        const kept = this.#kept;
        this.#kept = null;
        if (outcome === 'moved' || !lost() || !this.connection.localCore) return;
        const store = this.ctx.store;
        if (outcome === 'refused' && store.error !== null) store.reportError(`${store.error} ${strings.errors.coreRetrying}`, 'major', 'connection');
        if (outcome === 'same' && kept !== null) this.ctx.fail(kept, 'connection');
        // It serves at the same address: the socket opens now, not at its own next try, and the shell is asked again only if that fails.
        if (outcome !== 'serves' || !(client instanceof WsClient)) { this.#recover(client); return; }
        void client.resume().catch((error: unknown) => {
          if (!this.#known && lost()) this.ctx.fail(error, 'connection');
        }).then(() => {
          if (generation === this.#generation && this.#ask === null && lost()) this.#recover(client);
        });
      });
    }, this.#wait);
  }

  /**
   * Asks the shell where its core is now and moves the store there when the address changed: `moved`. `serves` when it
   * answers at the same address, `same` when there is nothing to follow (not the shell's core, or one that runs and is
   * silent), `refused` when the shell has no core to give, its reason then being the store's error.
   */
  async follow(client: Client, reconnecting = false): Promise<'moved' | 'serves' | 'same' | 'refused'> {
    if (!this.connection.localCore || !desktopShell()) return 'same';
    const local = await fromTauri(reconnecting);
    if (this.ctx.client !== client || client.state === 'ready') return 'same';
    if (!local) {
      const restart = takeShellRestartGeneration();
      if (restart !== null) {
        this.#offerRestart(client, restart);
        return 'same';
      }
      this.#clearOffer();
      const refusal = shellEndpointError();
      this.ctx.store.reportError(refusal ? fill(strings.errors.coreStart, { reason: keptText(refusal) }) : strings.errors.noEndpoint, 'major', 'connection');
      return 'refused';
    }
    this.#clearOffer();
    if (local.url === this.connection.endpointUrl) return 'serves';
    await this.#moveTo(local);
    return 'moved';
  }

  async #moveTo(local: Endpoint): Promise<void> {
    this.connection.rememberShellLocal(local);
    await this.move(local);
  }

  #clearOffer(): void {
    if (this.#offerTimer !== null) clearTimeout(this.#offerTimer);
    this.#offerTimer = null;
    this.#offer = null;
  }

  #offerRestart(client: Client, generation: number): void {
    if (!(client instanceof WsClient) || this.#offer === generation) return;
    this.#clearOffer();
    const offer = () => {
      this.#offerTimer = null;
      if (this.connection.localCore && this.ctx.client === client && client.state === 'connecting') this.#offer = generation;
    };
    const remaining = FORCE_RESTART_SILENCE_MS - (Date.now() - client.lastFrameAt);
    if (remaining > 0) this.#offerTimer = setTimeout(offer, remaining);
    else offer();
  }

  get canForceRestart(): boolean {
    return this.connection.localCore && this.#offer !== null && !this.#restarting;
  }

  async forceRestart(): Promise<void> {
    const client = this.ctx.client;
    const offer = this.#offer;
    const outage = this.#generation;
    if (!client || offer === null || !this.canForceRestart) return;
    const accepted = await confirm.ask({
      title: strings.errors.forceCoreRestart,
      body: strings.errors.forceCoreRestartBody,
      confirmLabel: strings.errors.forceCoreRestart,
      cancelLabel: strings.common.cancel,
      danger: true
    });
    if (!accepted || !this.canForceRestart || this.#offer !== offer
      || this.ctx.client !== client || this.#generation !== outage) return;
    this.#restarting = true;
    try {
      const local = await restartTauriCore(offer);
      if (this.ctx.client === client && this.connection.localCore) await this.#moveTo(local);
    } catch (error) {
      if (this.ctx.client === client) this.ctx.fail(error);
    } finally {
      this.#restarting = false;
    }
  }
}
