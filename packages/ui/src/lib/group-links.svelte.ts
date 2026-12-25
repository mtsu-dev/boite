import { groupRelayUrl, parseGroupRelayUrl, withoutTrailingSlashes, type Group, type GroupCore } from '@boite/contracts';
import { WsClient, type SocketFactory } from './client';
import { browserSocket } from './ws-client-utils';
import { askGroup, FAST_PROBE_MS, firstReachable, firstRoute, gainsRoute, holdsBack, offlineProbeDelay, readmitted, RETRY_MAX_MS, RETRY_MS, routeKey, spares, type MemberRetry, type Pending, type Wanted } from './group-reach';
import { clearMemberDropped, DROPPED_HOLD_MS, droppedAt, isDropped, isMemberDropped, memberDroppedAt, readEnvironments, relayKeyFor, rememberGroupAddresses, removeBrought, setDropped, signsFor, type Endpoint, type StoredEnvironment } from './endpoint';
import { usableAddresses } from './group-addresses';
import { watchGroupSignals } from './group-signals.svelte';
import type { Machine, Workspace } from './workspace.svelte';

/** At start, how long a machine paired by hand is given to open a socket before a held key is used as it was left. */
const VOUCH_WAIT_MS = 3000;

/** Why a machine of the group is not connected from this client. */
export type GroupLinkState =
  | 'connecting'
  /** None of its addresses answered: it is off, asleep or on another network. */
  | 'unreachable'
  /** It gives no address this client may send a key to: see `usableAddresses`. */
  | 'insecure';

export interface GroupLinkOptions {
  /**
   * The first address that accepts a socket, or null. `signal` calls the probe off once another route won:
   * its sockets close and it answers null. Replaced in tests, which have no network.
   */
  reach?: (addresses: string[], signal?: AbortSignal) => Promise<string | null>;
  /** Whether this page may only open secure sockets. */
  secure?: () => boolean;
  now?: () => number;
  /** What a machine says its group is, undefined when it gave no answer in time. Replaced in tests, which have no network. */
  ask?: (endpoint: Endpoint, patience: number) => Promise<Group | null | undefined>;
  /** Replaces `VOUCH_WAIT_MS` in tests. */
  patience?: number;
  /** The sockets `ask` opens by default. Replaced in tests, which have no network. */
  socket?: SocketFactory;
}

export { holdsBack, usableAddresses };

/**
 * The machines of a group, connected without a pairing link each.
 *
 * A machine this client holds a key for says which group it is in. For every other member, that machine is asked for
 * a ticket, the member exchanges it for a key of its own, and the key is kept like any pairing's: the member is then
 * reached directly, whether or not the machine that vouched is on.
 *
 * Who is in a group is read off the machines this client was paired with by hand, the one it opened on included: they
 * are what it trusts to begin with. A machine the group brought vouches for nothing and lists nothing here, or a
 * removed one, still connected and still listing itself and its friends, would keep them all in place. Such a machine
 * goes when one of those hand-paired machines, in the same group, no longer lists it. One paired by hand, never.
 */
export class GroupLinks {
  /** Per core id, for the machines of the group this client is not connected to. */
  states = $state<Record<string, GroupLinkState>>({});
  #attempts = new Map<string, number>();
  /** Per core id, attempts in a row that reached the member and then failed: they space the next one out (`#due`). */
  #failures = new Map<string, number>();
  /** Per core id, when its current streak of attempts that found no route began. */
  #unreached = new Map<string, number>();
  /** Members a relay already carries whose own address answered nothing: looked for again on the fast pace, outside the offline schedule. */
  #directMiss = new Set<string>();
  /** Members whose attempt to be found still waits for an address to answer, a direct look beside a live relay excepted. */
  #probing = new Set<string>();
  /** Members whose probe was coalesced with a request: if it answers nothing, the fast pace starts again. */
  #fresh = new Set<string>();
  /** Each witness's newest observations, compared using that machine's own clock. */
  #observations = new WeakMap<Machine['store'], { groupId: string; self: string; members: Map<string, number> }>();
  /** Per core id, the pass that tries an unreached member again, while `start` runs. */
  #wakes = new Map<string, ReturnType<typeof setTimeout>>();
  #started = 0;
  /** The attempts running now: their probes are called off once the last watcher stops. */
  #races = new Set<AbortController>();
  /** Per core id, the routes the last pass saw it at (`urls`, kept while nobody answers): a change brings the wait back to a minute. */
  #routes = new Map<string, { key: string; groupId: string; urls: string[] }>();
  /** The admission each member's last attempt was for: its waits are that one's, and end with its drop, or once every machine of its group answering lists a later one (`GroupCore.epoch`). */
  #admitted = new Map<string, { groupId: string; epoch: number }>();
  #movedAt = new Map<string, number>();
  #running = new Set<string>();
  /**
   * Cores whose attempt was under way when the network or the page came back: a failure tries again at once, its wait
   * started over. Asked while its probe waits, only a probe that answers nothing does: the answer is the retry.
   */
  #again = new Set<string>();
  /**
   * The same for a probe waiting when the window was focused again or the routes changed, until it answers: refused tickets
   * stay counted. With the burst of the focus, which that probe repeated is counted in once it does.
   */
  #follow = new Map<string, Set<string> | undefined>();
  /** Attempts invalidated while their admission ended (`#forget`). */
  #gone = new Set<string>();
  #reach: (addresses: string[], signal?: AbortSignal) => Promise<string | null>;
  #secure: () => boolean;
  #now: () => number;
  #patience: number;
  #ask: (endpoint: Endpoint, patience: number) => Promise<Group | null | undefined>;

  constructor(private readonly workspace: Workspace, options: GroupLinkOptions = {}) {
    this.#reach = options.reach ?? firstReachable;
    this.#secure = options.secure ?? (() => window.location.protocol === 'https:');
    this.#now = options.now ?? Date.now;
    this.#patience = options.patience ?? VOUCH_WAIT_MS;
    const socket = options.socket ?? browserSocket;
    this.#ask = options.ask ?? ((endpoint, patience) => askGroup(endpoint, patience, socket));
  }

  /**
   * At start, before a key the group brought over plain HTTP is sent anywhere: the machines paired by hand are asked, each on a socket made for the
   * question, what their group lists. A key for an address its machine no longer gives, or for a machine the group dropped, is forgotten unsent, and
   * `reconcile` reaches that machine anew. With nobody of that group answering, the machine that vouched being off, the key is used as it was left.
   */
  async vet(held: StoredEnvironment[], anchors: Endpoint[]): Promise<StoredEnvironment[]> {
    if (held.length === 0) return [];
    const answers = await Promise.all(anchors.map((anchor) => this.#ask(anchor, this.#patience).catch(() => undefined)));
    return held.filter((entry) => {
      const through = parseGroupRelayUrl(entry.url);
      // One reached through a member and saved before entries kept their group is of the group its carrier answers for.
      const voices = answers.filter((answer, at): answer is Group => answer != null
        && (entry.groupId === undefined && through !== null ? withoutTrailingSlashes(anchors[at]!.url) === through.member : answer.id === entry.groupId));
      // A machine reached through a member stands while the group lists it: the member, not the address, is what the key went through.
      const relayed = through !== null;
      // With nobody of the group answering, a mark this device already holds for that member at that admission still holds the key back.
      // Through a member, the admission the key was for must not be marked at an address of its own: the member may dial that one.
      // A key saved with no admission may be for any: every mark holds it back.
      const stands = voices.length === 0 ? !this.#memberMarked(entry.groupId, entry.coreId, entry.epoch ?? 0) : voices.every((voice) => {
        const core = voice.cores.find((listed) => listed.coreId === entry.coreId);
        return core !== undefined && (relayed
          ? core.addresses.every((address) => this.#open(address, entry.epoch ?? 0, voice.id))
            && !this.#memberMarked(voice.id, core.coreId, entry.epoch ?? 0)
          : usableAddresses(core.addresses, this.#secure()).includes(entry.url));
      });
      // Forgotten only while it is still the group's entry: the owner may have paired that machine by hand meanwhile.
      // No longer listed, the machine was dropped and its address is marked; listed elsewhere, it only moved.
      const delisted = voices.some((voice) => !voice.cores.some((listed) => listed.coreId === entry.coreId));
      if (!stands && entry.coreId !== undefined) {
        removeBrought(entry.url, {
          coreId: entry.coreId,
          ...(entry.groupId === undefined ? {} : { groupId: entry.groupId }),
          ...(entry.epoch === undefined ? {} : { epoch: entry.epoch })
        }, delisted ? entry.epoch ?? Number.MAX_SAFE_INTEGER : undefined);
      }
      return stands;
    });
  }

  /**
   * Without a member, the network or the page came back: every member is tried now, the wait after a refused ticket included, and an attempt under
   * way tries again as soon as it fails. With one, the owner opened that member or one of its threads: if no route of it answered, it is probed now
   * on the fast pace, and its saved route wakes. A member that answered keeps its wait, and a probe already waiting stands for the request.
   */
  retry(coreId?: string): void {
    if (coreId === undefined) this.#wakeAll();
    else this.#wakeOffline(coreId, 'coalesce');
    void this.reconcile(coreId === undefined ? undefined : { coreId });
  }

  /** A relayed notice is evidence of life for a member no route of which answers, or whose saved route reconnects (`#waking`). */
  memberSeen(coreId: string): void {
    if (!this.#waking(coreId)) return;
    this.#wakeOffline(coreId, 'coalesce');
    void this.reconcile({ coreId });
  }

  /**
   * Reconnect on a member being looked for, or whose key another route that answered is fetching: true once handled here. Discovery reconnects one
   * looked for when it can run, the remembered machines added and a hand-paired machine of its group answering. Otherwise the saved client reconnects
   * as usual (false), unless a drop mark or a roster known now refuses that route: one the group brought is left to the pass, one paired by hand gets nothing while looked for.
   */
  reconnectProbing(store: Machine['store']): boolean {
    const machine = this.workspace.machines.find((entry) => entry.store === store);
    // A key the group brought whose admission ended, or whose route a mark or a roster refuses: never woken, the pass reaches the member as it stands.
    if (machine?.coreId !== undefined && !this.mayWake(machine)) { this.retry(machine.coreId); return true; }
    const coreId = machine === undefined ? undefined : GroupLinks.coreOf(machine);
    const looking = coreId !== undefined && (this.#unreached.has(coreId) || this.#probing.has(coreId));
    if (machine === undefined || coreId === undefined || !looking && !this.#running.has(coreId)) return false;
    const { groups, refused } = this.#savedRoute(machine, coreId);
    if (!looking) return refused && (machine.coreId !== undefined || signsFor(machine.id) === coreId);
    if (!this.workspace.settled || !groups.some((groupId) => this.#listedBy(coreId, groupId))) return refused;
    this.#wakeOffline(coreId, 'coalesce');
    void this.reconcile({ coreId, reconnect: store });
    return true;
  }

  /** A saved key for an admission that the current rosters have superseded. */
  #superseded(machine: Machine): boolean {
    return machine.coreId !== undefined && machine.groupId !== undefined && machine.epoch !== undefined
      && readmitted(this.#anchors(machine.groupId), machine.coreId, machine.epoch);
  }

  /** A page return can open a fresh socket even for a ready machine, so check the saved key in either state. */
  mayWake(machine: Machine): boolean {
    return machine.coreId === undefined || !this.#superseded(machine) && !this.#savedRoute(machine, machine.coreId).refused;
  }

  /** The groups that speak for a saved route to a member, and whether a drop mark or one of their rosters refuses it. */
  #savedRoute(machine: Machine, coreId: string): { groups: string[]; refused: boolean } {
    const relay = parseGroupRelayUrl(machine.id);
    const groups = new Set<string>(machine.groupId === undefined ? [] : [machine.groupId]);
    for (const { store } of this.workspace.machines) {
      const group = store.group;
      if (group === null) continue;
      if ((relay !== null && store.endpointUrl === relay.member) || group.cores.some((listed) => listed.coreId === coreId && coreId !== group.self)) groups.add(group.id);
    }
    const refused = isDropped(machine.id, machine.epoch, machine.groupId) || [...groups].some((groupId) => {
      if (isMemberDropped(groupId, coreId, machine.epoch)) return true;
      const anchors = this.#anchors(groupId);
      if (anchors.length === 0) return false;
      // Through a member, as in `reconcile`: an admission marked at an address of the member's own, as a roster lists it, is refused.
      if (relay !== null && anchors.some((anchor) => anchor.store.group!.cores.some((listed) => listed.coreId === coreId && this.#marked(listed, groupId, machine.epoch ?? 0)))) return true;
      const routes = relay === null ? this.#allowed(coreId, groupId) : this.#relays(coreId, groupId, anchors);
      return !routes.includes(machine.id);
    });
    return { groups: [...groups], refused };
  }

  /** Whether a hand-paired machine of that group answers now and lists the member. */
  #listedBy(coreId: string, groupId: string): boolean {
    return this.#anchors(groupId).some((anchor) => anchor.store.group!.cores.some((listed) => listed.coreId === coreId && listed.coreId !== anchor.store.group!.self));
  }

  /**
   * A member with no live connection that is looked for, none of its routes answering, or whose saved route is still
   * reconnecting: what evidence of life may wake. Whether that route may be woken is `#resumeSavedRoute`'s to say.
   */
  #waking(coreId: string): boolean {
    const held = this.workspace.machines.filter((machine) => GroupLinks.coreOf(machine) === coreId);
    return !held.some((machine) => machine.store.connection === 'ready') && (this.#unreached.has(coreId) || this.#probing.has(coreId)
      || held.some((machine) => machine.store.connection === 'connecting'));
  }

  /**
   * The network or the page came back: every member is tried now, the wait after a refused ticket included.
   * `woken`: the members this burst of signals already woke, left alone but for that wait, which its focus kept.
   */
  #wakeAll(woken?: Set<string>): void {
    for (const coreId of [...this.#attempts.keys()]) {
      this.#failures.delete(coreId);
      if (woken?.has(coreId)) continue;
      woken?.add(coreId);
      this.#unreached.delete(coreId);
      this.#directMiss.delete(coreId);
      this.#cancelWake(coreId);
      if (this.#running.has(coreId)) this.#again.add(coreId);
      else this.#attempts.delete(coreId);
    }
  }

  /**
   * A member none of whose routes answered is probed now, on a fresh fast pace. One that answered, refusing a
   * ticket say, or that a relay carries, keeps its wait. A probe still waiting follows the request as `pending` says.
   * `woken` records only a wake that probes anew: a probe followed once it repeats, one passed by never (`#wakeAll`).
   */
  #wakeOffline(coreId: string, pending: Pending, woken?: Set<string>): void {
    if (woken?.has(coreId)) return;
    if (this.#probing.has(coreId)) {
      // Asked again without a burst (the routes changed), the repeat still counts for the return that asked first.
      if (pending === 'follow') this.#follow.set(coreId, woken ?? this.#follow.get(coreId));
      else this.#fresh.add(coreId);
      return;
    }
    if (this.#running.has(coreId) || !this.#unreached.has(coreId)) return;
    woken?.add(coreId);
    this.#unreached.delete(coreId);
    this.#attempts.delete(coreId);
    this.#cancelWake(coreId);
  }

  /** Runs for the whole window, looking again on every signal of `watchGroupSignals`. */
  start(): () => void {
    this.#started++;
    const stop = watchGroupSignals({
      workspace: this.workspace,
      now: () => this.#now(),
      reconcile: () => void this.reconcile(),
      retry: () => this.retry(),
      wakeAll: (woken) => this.#wakeAll(woken),
      wakeLooking: (woken) => { for (const coreId of [...this.#unreached.keys(), ...this.#probing]) this.#wakeOffline(coreId, 'follow', woken); }
    }, RETRY_MS);
    return () => {
      stop();
      if (--this.#started === 0) {
        for (const wake of this.#wakes.values()) clearTimeout(wake);
        this.#wakes.clear();
        for (const attempt of this.#races) attempt.abort();
      }
    };
  }

  /** The machine of this window that carries `machine` to its member, when it is reached through one (`groupRelayUrl`). */
  static carrier(machine: Machine, machines: readonly Machine[]): Machine | undefined {
    const relay = parseGroupRelayUrl(machine.id);
    return relay === null ? undefined : machines.find((candidate) => candidate.store.endpointUrl === relay.member);
  }

  /** The member of the group this machine is: what it says itself, or what the group said when it brought it. */
  static coreOf(machine: Machine): string | undefined {
    // Before its group is known: the id its hellos are signed for, else the one it said of itself.
    return machine.store.group?.self ?? machine.coreId ?? signsFor(machine.id) ?? machine.store.core?.coreId;
  }

  /** Use the newest observation already available from this group's cores. */
  lastSeen(groupId: string, member: GroupCore): number | undefined {
    let lastSeen = member.lastSeenAt;
    for (const { store } of this.workspace.machines) {
      if (store.group?.id !== groupId) continue;
      const at = store.group.cores.find(core => core.coreId === member.coreId)?.lastSeenAt;
      if (at !== undefined && (lastSeen === undefined || at > lastSeen)) lastSeen = at;
    }
    return lastSeen;
  }

  async reconcile(request?: MemberRetry): Promise<void> {
    for (const coreId of this.#admitted.keys()) this.#forgetIfAdmissionEnded(coreId);
    // Told by another window that the group dropped a machine: it goes at once, whoever answers here and whatever this window still loads.
    // By its address or by what it is: the machine may be held here under another address than the one that was marked.
    for (const machine of [...this.workspace.machines]) {
      if (machine.coreId === undefined) continue;
      if (!isDropped(machine.id, machine.epoch, machine.groupId) && !isMemberDropped(machine.groupId, machine.coreId, machine.epoch)) continue;
      // Under a mark that outlived its hold it goes all the same, but marks no address anew: that would hide the machine, should the group list it, for one more hold.
      await this.#drop(machine, machine.groupId === undefined || !this.#outlived(memberDroppedAt(machine.groupId, machine.coreId)));
    }
    // Remembered machines are still being added: one of them may be the member that looks missing.
    if (!this.workspace.settled) return;
    // Only a machine that has answered about its group speaks here; one still loading neither vouches nor denies.
    const informed = this.workspace.machines.filter((machine) => machine.store.connection === 'ready' && machine.store.client !== null && machine.store.groupKnown);
    if (informed.length === 0) return;

    // What the group brought vouches for nothing: only what was paired by hand says who is in a group.
    // A machine this device's key opens is one of those: every member of its group lets the same key in.
    const anchors = informed.filter((machine) => machine.coreId === undefined);
    await this.#prune(informed, anchors);
    await this.#pruneSigned(anchors);
    await this.#pruneRoutes(informed);
    // A link to one of these later asks nothing: they are this device's own group.
    // Only addresses a key could go to, and that every machine this device's key opens in that group lists:
    // one of them holding an older or a forged roster vouches for nothing on its own.
    const signedAnchors = anchors.filter((machine) => signsFor(machine.id) !== undefined && machine.store.group != null);
    const listed = signedAnchors.flatMap((machine) => machine.store.group!.cores.flatMap((core) => usableAddresses(core.addresses, this.#secure())
      .filter((address) => signedAnchors.every((other) => other.store.group!.id !== machine.store.group!.id
        || other.store.group!.cores.some((listedCore) => listedCore.coreId === core.coreId && usableAddresses(listedCore.addresses, this.#secure()).includes(address))))));
    // Written even empty: a device out of every group follows no link on the word of an old roster.
    rememberGroupAddresses(listed);

    const wanted = new Map<string, Wanted>();
    for (const via of anchors) {
      const group = via.store.group;
      // The fake core has no address to dial and stands for itself.
      if (group === null || via.store.endpointUrl === null) continue;
      for (const core of group.cores) {
        if (core.coreId === group.self || wanted.has(core.coreId)) continue;
        // Two hand-paired machines of one group that disagree: the one that no longer lists it wins.
        if (anchors.some((other) => other.store.group?.id === group.id && !other.store.group.cores.some((listed) => listed.coreId === core.coreId))) continue;
        // The group dropped this admission of the machine: a member still listing it has not caught up.
        // All of them still do once the mark outlived its hold: the machine came back, whatever admission was written.
        if (isMemberDropped(group.id, core.coreId, core.epoch)) {
          if (!this.#outlived(memberDroppedAt(group.id, core.coreId))) continue;
          clearMemberDropped(group.id, core.coreId);
        }
        // An address the group dropped that machine at is not dialled on the word of a member still listing
        // the admission that was dropped: a later admission, the machine having come back, opens it again, as does that hold.
        const addresses = this.#agreed(core.coreId, group.id, anchors).filter((address) => this.#open(address, core.epoch, group.id));
        // Held through a member, or anywhere else but an address still open, for an admission dropped at one of the addresses
        // any roster of the group lists it at: it goes, its key was for that admission. One a later admission let in stays.
        const listing = anchors.filter((machine) => machine.store.group?.id === group.id);
        const views = listing.flatMap((machine) => machine.store.group!.cores.filter((listed) => listed.coreId === core.coreId));
        for (const held of [...this.workspace.machines]) {
          // One saved before entries kept their group is of its carrier's.
          const heldGroup = held.groupId ?? GroupLinks.carrier(held, this.workspace.machines)?.store.group?.id;
          if (held.coreId !== core.coreId || heldGroup !== group.id || addresses.includes(held.id)) continue;
          if (views.some((view) => this.#marked(view, group.id, held.epoch ?? 0))) await this.#drop(held, false);
        }
        // A member whose roster lists an admission dropped at one of its addresses carries nothing new: the address it
        // dials may be that very one. A route where an entry still sits stands, its admission having passed the line above.
        const relays = this.#relays(core.coreId, group.id, anchors).filter((url) => {
          const carrier = listing.find((machine) => groupRelayUrl(machine.store.endpointUrl ?? '', core.coreId) === url);
          return (carrier !== undefined && !this.#stale(carrier, core.coreId))
            || this.workspace.machines.some((held) => held.id === url && held.coreId === core.coreId);
        });
        // Nothing left to try for an admission dropped that way: it is let go as a dropped machine is, with nothing shown, its probes still running or not.
        if (addresses.length === 0 && relays.length === 0 && listing.some((machine) => this.#stale(machine, core.coreId))) {
          delete this.states[core.coreId];
          continue;
        }
        wanted.set(core.coreId, { core, via, groupId: group.id, addresses, relays });
      }
    }

    const starting: (Wanted & { upgrade?: Machine })[] = [];
    for (const coreId of Object.keys(this.states)) if (!wanted.has(coreId) && !this.#running.has(coreId)) delete this.states[coreId];
    for (const [coreId, { groupId }] of this.#routes) {
      const witnesses = anchors.filter((anchor) => anchor.store.group?.id === groupId);
      if (wanted.has(coreId)) continue;
      // Nobody of its group answers: out of sight, not gone. Its group and its waits stand, asleep, until one speaks for it.
      if (witnesses.length === 0) { this.#cancelWake(coreId); continue; }
      for (const state of [this.#routes, this.#unreached, this.#directMiss]) state.delete(coreId);
      this.#cancelWake(coreId);
      // A machine of its group that answers no longer lists it: it left, and its waits go with it.
      if (witnesses.some((anchor) => !anchor.store.group!.cores.some((listed) => listed.coreId === coreId))) this.#forget(coreId);
    }
    const heard = this.#hearMembers(informed, wanted);
    for (const [coreId, want] of wanted) {
      const { addresses, relays } = want;
      // Other routes: a refused ticket waits a minute again. A route not there before, or another admission, has a member nothing answered for
      // probed now, or as soon as a probe still waiting answers nothing; routes only lost keep its offline pace. A probe that answers is checked against them (`moved`).
      const routes = routeKey(want), before = this.#routes.get(coreId)?.key;
      if (before !== undefined && before !== routes) {
        this.#failures.delete(coreId);
        if (gainsRoute(before, routes)) this.#wakeOffline(coreId, 'follow');
      }
      this.#routes.set(coreId, { key: routes, groupId: want.groupId, urls: [...addresses, ...relays] });
      // Back in sight before its turn: the wake put to sleep while nobody spoke for it is set again, from the same attempt.
      const at = this.#attempts.get(coreId), since = this.#unreached.get(coreId);
      if (at !== undefined && (since !== undefined || this.#directMiss.has(coreId)) && !this.#wakes.has(coreId) && !this.#running.has(coreId) && !this.#due(coreId)) this.#wake(coreId, at, since ?? at);
      const all = this.workspace.machines.filter((machine) => GroupLinks.coreOf(machine) === coreId), open = [...addresses, ...relays];
      const spare = this.#running.has(coreId) ? [] : spares(all, this.workspace), held = all.filter((machine) => !spare.includes(machine));
      for (const machine of spare) await this.#drop(machine, false);
      let existing = held.find((machine) => machine.store.connection === 'ready') ?? held[0];
      // Already reached one way: a second entry that strayed has nothing left to find.
      if (existing?.store.connection === 'ready') {
        for (const other of held) if (other !== existing && this.#strayed(other, coreId, open)) await this.#drop(other, false);
      }
      // A key the group handed out for an address the machine no longer gives, or no longer allows now that it has HTTPS, is not sent there again:
      // the machine is reached anew. Through a member, the route stands while that member is one this client was paired with and lists the machine.
      if (existing?.coreId !== undefined && !addresses.includes(existing.id) && !relays.includes(existing.id)) {
        await this.#drop(existing, false);
        existing = undefined;
      }
      // Lost, or still trying a way nobody gives any more: looked for where the roster says, and let go only once found.
      if (existing !== undefined && this.#strayed(existing, coreId, open)) {
        if (!this.#running.has(coreId) && this.#due(coreId)) starting.push({ ...want, upgrade: existing });
        continue;
      }
      if (existing !== undefined && (existing.store.connection !== 'closed' || this.#holdsKey(existing))) {
        if ((request?.coreId === coreId || heard.has(coreId)) && existing.store.connection !== 'ready' && open.includes(existing.id)) {
          this.#resumeSavedRoute(existing, want, request?.coreId === coreId && request.reconnect === existing.store);
        }
        if (!this.#running.has(coreId)) delete this.states[coreId];
        // Reached on its own, by a key it kept: should it need a ticket again, it starts from a minute's wait.
        if (existing.store.connection === 'ready' && !relays.includes(existing.id)) {
          this.#failures.delete(coreId);
          this.#unreached.delete(coreId);
          this.#directMiss.delete(coreId);
          this.#cancelWake(coreId);
        }
        // Saved behind a member while the machine gives an address this client may use: tried there too, 30 seconds after a
        // look nothing answered while the member carries it (`#directMiss`), else on the offline schedule; a minute after one
        // that answered and failed, doubled by each in a row, 15 at most. The member's route goes once the direct one is in.
        const relayed = relays.includes(existing.id);
        if (relayed && existing.store.connection === 'ready' && this.#unreached.has(coreId) && !this.#running.has(coreId)) {
          // Carried now, after a look that missed: the next one comes 30 seconds after it, however long nothing answered.
          const at = this.#attempts.get(coreId) ?? this.#now();
          this.#unreached.delete(coreId);
          this.#directMiss.add(coreId);
          this.#wake(coreId, at, at);
        }
        if (relayed && addresses.length > 0 && !this.#running.has(coreId) && this.#due(coreId)) {
          starting.push({ ...want, relays: [], upgrade: existing });
        }
        continue;
      }
      if (this.#running.has(coreId) || !this.#due(coreId)) continue;
      starting.push(want);
    }
    for (const want of starting) {
      // Reconciliation can yield while it drops other routes. Another pass may have tried this member since.
      if (!this.#running.has(want.core.coreId) && this.#due(want.core.coreId)) void this.#connect(want);
    }
  }

  #resumeSavedRoute(machine: Machine, { core, via }: Wanted, reconnect: boolean): void {
    const admit = (): boolean => {
      const groupId = via.store.group?.id;
      // Check both the roster's admission and the saved key's admission before sending. A group key with no epoch is refused by any mark.
      const marked = (epoch?: number): boolean => isDropped(machine.id, epoch, groupId) || isMemberDropped(groupId, core.coreId, epoch);
      if (groupId === undefined || !this.workspace.machines.includes(machine) || machine.id !== machine.store.endpointUrl
        || marked(core.epoch) || machine.coreId !== undefined && marked(machine.epoch) || this.#superseded(machine)) return false;
      // Nobody of that group answering for now: the routes its last pass heard (`#routes`) hold until one answers again.
      const anchors = this.#anchors(groupId), last = this.#routes.get(core.coreId);
      if (anchors.length === 0) return last?.groupId === groupId && last.urls.includes(machine.id);
      return (parseGroupRelayUrl(machine.id) === null ? this.#allowed(core.coreId, groupId) : this.#relays(core.coreId, groupId, anchors)).includes(machine.id);
    };
    if (!admit()) return;
    // Asked again before each hello only for a key the group handed out or one signed for that member: one paired by hand keeps its own.
    const { client, connection } = machine.store, asked = machine.coreId !== undefined || signsFor(machine.id) === core.coreId ? admit : undefined;
    if (reconnect && (connection === 'closed' || !(client instanceof WsClient))) void machine.store.connect(asked).catch(() => undefined);
    else if (client instanceof WsClient) void client.wake(asked).catch(() => undefined);
  }

  /** Wake the members `#waking` holds for that a connected witness heard from since its previous roster. */
  #hearMembers(informed: Machine[], wanted: ReadonlyMap<string, Wanted>): Set<string> {
    const heard = new Set<string>();
    for (const { store } of informed) {
      const group = store.group;
      if (group === null) continue;
      const previous = this.#observations.get(store);
      const known = previous?.groupId === group.id && previous.self === group.self;
      const members = known ? previous.members : new Map<string, number>();
      for (const { coreId, lastSeenAt } of group.cores) {
        if (lastSeenAt === undefined || lastSeenAt <= (members.get(coreId) ?? -Infinity)) continue;
        members.set(coreId, lastSeenAt);
        if (known && this.#waking(coreId) && wanted.get(coreId)?.via.store.group?.id === group.id) heard.add(coreId);
      }
      this.#observations.set(store, { groupId: group.id, self: group.self, members });
    }
    for (const coreId of heard) this.#wakeOffline(coreId, 'coalesce');
    return heard;
  }

  /** Whether a mark made `at` has stood its hold. */
  #outlived(at: number | undefined): boolean {
    return at !== undefined && this.#now() - at >= DROPPED_HOLD_MS;
  }

  /** Whether this address may be dialled for that admission, of `groupId` if given: unmarked, or its mark ended now for having stood its hold. */
  #open(address: string, epoch: number, groupId?: string): boolean {
    if (!isDropped(address, epoch, groupId)) return true;
    if (!this.#outlived(droppedAt(address))) return false;
    setDropped(address, null);
    return true;
  }

  /**
   * Whether an entry this device's key opens, saved for a member the group lists, leads nowhere. At an address the roster no longer gives, or none
   * this page may open, or a route through a machine long gone, its client retries that one way for good, and nothing else looks for the machine. At
   * one still given, once closed: its client tries no more (no key left for the machine that carried it, say), and the way may have opened since. A
   * machine that refused this device is `#pruneSigned`'s. One that answers and the window's own stay; a machine the group brought is dropped above
   * when it moves, and a machine paired by hand is not touched.
   */
  #strayed(existing: Machine, coreId: string, routes: readonly string[]): boolean {
    const { connection, pairingRequired } = existing.store;
    if (existing.store === this.workspace.primary || connection === 'ready' || signsFor(existing.id) !== coreId) return false;
    return !routes.includes(existing.id) || (connection === 'closed' && !pairingRequired);
  }

  /** Whether a member may be tried now: on the offline schedule if no route answered; else a minute after its last attempt, doubled by each failure in a row, 15 at most. */
  #due(coreId: string): boolean {
    const at = this.#attempts.get(coreId);
    if (at === undefined) return true;
    const since = this.#unreached.get(coreId);
    if (since !== undefined) return this.#now() - at >= offlineProbeDelay(at - since);
    if (this.#directMiss.has(coreId)) return this.#now() - at >= FAST_PROBE_MS;
    const failures = this.#failures.get(coreId) ?? 0;
    return this.#now() - at >= Math.min(RETRY_MS * 2 ** Math.max(0, failures - 1), RETRY_MAX_MS);
  }

  /**
   * Where a member that gives no address this client may use, or none that answers, is reached instead: through a machine this client was paired with
   * by hand that lists it. They are tried all at once and the first that answers carries it. None once one of those machines no longer lists it.
   */
  #relays(coreId: string, groupId: string, anchors: readonly Machine[]): string[] {
    const listing = anchors.filter((machine) => machine.store.group?.id === groupId);
    // One that no longer lists it has the last word, as for a direct ticket (`#allowed`): the member may have just been removed.
    if (listing.some((machine) => !machine.store.group!.cores.some((listed) => listed.coreId === coreId))) return [];
    // The member dials the addresses its own roster gives, with this client's key. Two that disagree on them:
    // one holds an older roster and may dial an address the machine gave up, so nobody carries the key until they agree.
    // Compared on what a member dials for a client (HTTPS, else numbers; never a name), which is all a carrier may use, in any order.
    const views = new Set(listing.map((machine) => usableAddresses(machine.store.group!.cores.find((listed) => listed.coreId === coreId)!.addresses, false).sort().join(' ')));
    // A member that gives none of those is out of a carrier's reach too: nobody is asked to try.
    if (views.size !== 1 || views.has('')) return [];
    const through = listing.filter((machine) => machine.store.endpointUrl !== null && parseGroupRelayUrl(machine.store.endpointUrl) === null);
    return through.map((machine) => groupRelayUrl(machine.store.endpointUrl!, coreId));
  }

  /**
   * Whether another window recorded the group dropping admission `epoch` of the member listed as `listed` at one of the addresses listed with
   * it by this group, or by one not known: another group's admissions are not this one's. A route's own mark holds that route alone.
   */
  #marked(listed: GroupCore, groupId: string, epoch = listed.epoch): boolean {
    return listed.addresses.some((address) => !this.#open(address, epoch, groupId));
  }

  /** Whether this machine lists the member at an admission dropped at one of its addresses, or for the member itself: a carrier that has not caught up. */
  #stale(machine: Machine, coreId: string): boolean {
    const group = machine.store.group, listed = group?.cores.find((core) => core.coreId === coreId);
    return listed !== undefined && (this.#marked(listed, group!.id) || this.#memberMarked(group!.id, coreId, listed.epoch));
  }

  /** Whether the group dropped this admission of the member, in a mark that has not stood its hold. */
  #memberMarked(groupId: string | undefined, coreId: string | undefined, epoch: number): boolean {
    return isMemberDropped(groupId, coreId, epoch) && !this.#outlived(memberDroppedAt(groupId!, coreId!));
  }

  /**
   * Where a key for this member may be sent: the addresses every hand-paired machine of that group that lists it allows. One of them holding an older
   * roster must not have a ticket sent to an address the member gave up; until they agree, the member waits. The member itself is the last word: a
   * ticket names its address, and a machine refuses one made for an address it no longer gives.
   */
  #agreed(coreId: string, groupId: string, anchors: readonly Machine[]): string[] {
    const lists = anchors.flatMap((machine) => {
      const group = machine.store.group;
      const core = group?.id === groupId ? group.cores.find((listed) => listed.coreId === coreId) : undefined;
      return core === undefined ? [] : [usableAddresses(core.addresses, this.#secure())];
    });
    return (lists[0] ?? []).filter((address) => lists.every((list) => list.includes(address)));
  }

  /**
   * Drops what the group brought and no longer lists. The voice that counts is a hand-paired machine of the group that
   * brought it, and one is enough: the machine's own roster still lists it after its removal, another machine the group
   * brought may be its accomplice, and a machine of another group knows nothing of this one.
   */
  async #prune(informed: readonly Machine[], anchors: readonly Machine[]): Promise<void> {
    for (const machine of [...this.workspace.machines]) {
      if (machine.coreId === undefined || machine.groupId === undefined) continue;
      const witnesses = anchors.filter((other) => other !== machine && other.store.group?.id === machine.groupId);
      const delisted = witnesses.some((other) => !other.store.group!.cores.some((core) => core.coreId === machine.coreId));
      // Its key was taken away and nobody it could be vouched by is in that group any more: nothing left to reconnect with.
      const orphaned = machine.store.connection === 'closed' && !this.#holdsKey(machine)
        && !informed.some((other) => other !== machine && other.coreId === undefined && other.store.group?.id === machine.groupId);
      // Also one out of reach with a key of an admission that ended since: it opens nothing now, and goes unmarked.
      if (!delisted && !orphaned && (machine.store.connection === 'ready' || !this.#superseded(machine))) continue;
      await this.#drop(machine, delisted);
    }
  }

  /**
   * A machine this device's key opens that its group no longer lists: another machine the key opens, in that group,
   * has the last word, as for a machine the group brought. Nothing is marked: the key itself opens nothing there once
   * that machine heard of its own removal, and a machine let back in is listed again.
   */
  async #pruneSigned(anchors: readonly Machine[]): Promise<void> {
    const signed = anchors.filter((other) => signsFor(other.id) !== undefined && other.store.group != null);
    for (const machine of [...this.workspace.machines]) {
      const signs = signsFor(machine.id);
      if (signs === undefined) continue;
      const groupId = machine.store.group?.id;
      const listedBy = (other: Machine): boolean => other.store.group!.cores.some((core) => core.coreId === signs);
      // Its own group, as another machine of it says; or, refused there or out of every group by its own word, none of the device's groups lists it.
      // Removed, a machine says it is in no group, to `group.get` or by refusing this device's hello, maybe before the others drop it from their roster.
      // That word is of itself only: a machine that says nothing, offline or not answered yet, is no word of anything.
      const delisted = groupId !== undefined
        ? signed.some((other) => other !== machine && other.store.group!.id === groupId && !listedBy(other))
        : (machine.store.pairingRequired || machine.store.ungrouped) && signed.length > 0 && !signed.some((other) => other !== machine && listedBy(other));
      if (delisted) await this.#drop(machine, false);
    }
  }

  /**
   * A route through a member to a machine that member no longer lists: it refuses or keeps failing for good, and
   * the client behind it retries with no end. A machine that answers on it keeps it, and the window's own stays.
   * With that member away, the route only goes once no key opens the way on it and nobody here lists the machine:
   * listed, `#strayed` replaces it once the machine is found. Nothing is marked: a machine let back in is listed again.
   */
  async #pruneRoutes(informed: readonly Machine[]): Promise<void> {
    for (const machine of [...this.workspace.machines]) {
      if (machine.store.connection === 'ready' || machine.store === this.workspace.primary) continue;
      const relay = parseGroupRelayUrl(machine.id);
      if (relay === null) continue;
      const lists = (other: Machine): boolean => other.store.group?.cores.some((core) => core.coreId === relay.coreId) === true;
      const carrier = informed.find((other) => other.store.endpointUrl === relay.member);
      if (carrier !== undefined ? !lists(carrier) : relayKeyFor(machine.id) === null && !informed.some(lists)) await this.#drop(machine, false);
    }
  }

  /** The machine this window opened on cannot leave the list: its key goes and the window falls back to its own core. */
  /** `gone`: the group dropped it, and its address is marked for every window. Otherwise it only moved, or its key died. */
  async #drop(machine: Machine, gone: boolean): Promise<void> {
    if (machine.store === this.workspace.primary) await this.workspace.dropPrimary(machine.id, gone);
    else await this.workspace.remove(machine.id, gone);
  }

  /** A remembered key reconnects by itself; a machine without one needs a ticket again. */
  #holdsKey(machine: Machine): boolean {
    return readEnvironments().some((env) => env.url === machine.id && (env.token !== '' || env.signs !== undefined));
  }

  /** The hand-paired machines of a group that are connected and have said what their group lists. */
  #anchors(groupId: string): Machine[] {
    return this.workspace.machines.filter((machine) => machine.coreId === undefined && machine.store.connection === 'ready'
      && machine.store.client !== null && machine.store.groupKnown && machine.store.group?.id === groupId);
  }

  /** The agreed addresses of a member as the rosters stand now: none once a hand-paired machine of that group no longer lists it. */
  #allowed(coreId: string, groupId: string): string[] {
    const anchors = this.#anchors(groupId);
    if (anchors.some((machine) => !machine.store.group!.cores.some((listed) => listed.coreId === coreId))) return [];
    return this.#agreed(coreId, groupId, anchors);
  }

  /** Whether an attempt may still use `url`: its admission stands, the rosters allow it now, and no mark of this admission or a later one, still in its hold, refuses the address. `spent`: its ticket already sent, members merely gone quiet since say nothing against its key; one heard to refuse the route still does, before or since (`#routes`). */
  #stillOpen(url: string, relayed: boolean, { coreId, epoch }: GroupCore, groupId: string, spent = false): boolean {
    this.#forgetIfAdmissionEnded(coreId);
    if (this.#gone.has(coreId)) return false;
    const anchors = this.#anchors(groupId), last = this.#routes.get(coreId);
    const routes = spent && anchors.length === 0 && last?.groupId === groupId ? last.urls : relayed ? this.#relays(coreId, groupId, anchors) : this.#allowed(coreId, groupId);
    if (!routes.includes(url)) return false;
    if (isDropped(url, epoch, groupId) && !this.#outlived(droppedAt(url))) return false;
    return !isMemberDropped(groupId, coreId, epoch) || this.#outlived(memberDroppedAt(groupId, coreId));
  }

  /** A member that left its group: nothing of that admission is kept, and an attempt still out for it ends on nothing (`#gone`). */
  #forget(coreId: string): void {
    for (const state of [this.#attempts, this.#failures, this.#movedAt, this.#follow, this.#again, this.#fresh, this.#unreached, this.#directMiss, this.#admitted]) state.delete(coreId);
    this.#cancelWake(coreId);
    if (this.#running.has(coreId)) this.#gone.add(coreId);
  }

  #forgetIfAdmissionEnded(coreId: string): void {
    const { groupId, epoch } = this.#admitted.get(coreId) ?? {};
    if (groupId === undefined || epoch === undefined) return;
    if (readmitted(this.#anchors(groupId), coreId, epoch) || (isMemberDropped(groupId, coreId, epoch) && !this.#outlived(memberDroppedAt(groupId, coreId)))) this.#forget(coreId);
  }

  #cancelWake(coreId: string): void {
    clearTimeout(this.#wakes.get(coreId));
    this.#wakes.delete(coreId);
  }

  /** Try again at the offline deadline, without waiting for the periodic pass. */
  #wake(coreId: string, at: number, since: number): void {
    if (this.#started === 0) return;
    this.#cancelWake(coreId);
    this.#wakes.set(coreId, setTimeout(() => {
      this.#wakes.delete(coreId);
      if (!document.hidden) void this.reconcile();
    }, Math.max(0, at + offlineProbeDelay(at - since) - this.#now())));
  }

  async #connect({ core, via: anchor, groupId: wantedIn, addresses, relays, upgrade }: Wanted & { upgrade?: Machine }): Promise<void> {
    const coreId = core.coreId;
    this.#running.add(coreId);
    const at = this.#now();
    this.#attempts.set(coreId, at);
    if (anchor.store.group) this.#admitted.set(coreId, { groupId: anchor.store.group.id, epoch: core.epoch });
    // A machine a member carries is reached, whatever a better route does. One that strayed is not.
    const carried = upgrade?.store.connection === 'ready';
    if (!carried) this.states[coreId] = 'connecting';
    let state: GroupLinkState | null = carried ? null : 'unreachable';
    let moved = false;
    // No route answered: the next round follows the offline schedule without spending a ticket.
    let unreached = false;
    // Whether the member is now reached, or is another machine's to reach: the next attempt then waits only the minute.
    let settled = false;
    // Called off once the attempt ends: the probe of its own addresses that kept running behind a relay route.
    const held = new AbortController();
    this.#races.add(held);
    // Looked for, unless a relay already carries it: what an offline wake may follow while no route answered yet.
    if (!carried) this.#probing.add(coreId);
    /**
     * Takes the member at `url`, through the member at `relay` when that is set. False when this route failed and
     * another one may not: the member that carried the probe could not reach the machine, say, or the key or the ticket was refused.
     */
    // Who issues a ticket for its own address: the member that vouched while it answers for the group and lists the machine, else another that does.
    const issuerOf = (ready = this.#anchors(wantedIn).filter((machine) => machine.store.group!.cores.some((listed) => listed.coreId === coreId))): Machine => (ready.includes(anchor) ? anchor : ready[0] ?? anchor);
    const take = async (url: string, relay: string | null): Promise<boolean> => {
      try {
        // The ticket comes from the member that carries the client; for its own address, from the one that vouched or, quiet since, another of the group that lists it.
        const via = relay === null ? issuerOf() : this.workspace.machines.find((machine) => groupRelayUrl(machine.store.endpointUrl ?? '', coreId) === relay) ?? anchor;
        const client = via.store.client;
        const groupId = via.store.group?.id;
        if (client === null || groupId === undefined) return false;
        // The admission is the one the member that issues the ticket lists when the route is taken, a fallback after a relay included:
        // its ticket is for that one, and the entry keeps it.
        const listed = (): GroupCore | undefined => via.store.group?.cores.find((entry) => entry.coreId === coreId);
        const admitted = listed() ?? core;
        // Its waits and its end are that admission's now: another roster catching up to it ends nothing.
        this.#admitted.set(coreId, { groupId, epoch: admitted.epoch });
        // The rosters may have changed while the address was tried, or another window heard the group drop this admission. Through a member,
        // that member must still list it at the same admission, and not at one dropped at the member's own addresses (`#marked`).
        const stillOpen = (spent = false): boolean => {
          const now = listed();
          return this.#stillOpen(url, relay !== null, admitted, groupId, spent)
            && (relay === null || (now === undefined ? spent && !this.#marked(admitted, groupId) : now.epoch === admitted.epoch && !this.#marked(now, groupId)));
        };
        if (!stillOpen()) {
          moved = true;
          return true;
        }
        const sitting = this.workspace.machines.find((machine) => machine.id === withoutTrailingSlashes(url));
        // Once the machine is in at `url`, the way it was held by goes, unless that was this very address.
        const letGo = async (): Promise<void> => {
          if (upgrade !== undefined && upgrade.id !== withoutTrailingSlashes(url) && this.workspace.machines.includes(upgrade)) await this.#drop(upgrade, false);
        };
        const signedVia = signsFor(via.id) !== undefined;
        // A device of the group signs its own way in: no ticket, nothing a member hands over. The machine
        // already at that address is taken over when it holds no key of its own there, the page's own core
        // waiting to be paired included; one this device holds a key for stays as it is.
        // So does a device that saved this very machine under its key at a route that led nowhere, whatever opened the machine that vouches.
        if (signedVia || (upgrade !== undefined && signsFor(upgrade.id) === coreId)) {
          if (sitting !== undefined && sitting.coreId !== coreId && this.#holdsKey(sitting) && signsFor(sitting.id) !== coreId) {
            state = null;
            settled = true;
            return true;
          }
          // Written where the key is read back: an older admission's mark on that address would hide it.
          setDropped(url, null);
          if (await this.workspace.add({ url, token: '', signs: coreId }, core.name, true)) {
            state = null;
            settled = true;
            await letGo();
            return true;
          }
          // Its key opens nothing now and the one that vouches was paired another way: it can still ask for a ticket, if still allowed.
          if (signedVia) return false;
          if (!stillOpen()) {
            moved = true;
            return true;
          }
        }
        // A machine paired by hand already sits at that address: it is that machine's to reach, with the key it has.
        if (sitting !== undefined && sitting.coreId !== coreId) {
          state = null;
          settled = true;
          return true;
        }
        // Asked for last: a ticket is good for a minute and for one socket. It names this address, and the member refuses one
        // made for an address it no longer gives. Through a member, it names an address the member chooses to reach the machine at.
        const { ticket } = await client.call('group.ticket', relay === null ? { coreId, url } : { coreId });
        // Asked again now that the ticket is here, then just before its hello and as the key comes back (`open`): refused there, it is reached where it stands now.
        if (!stillOpen()) {
          moved = true;
          return true;
        }
        let open = true;
        if (await this.workspace.add({ url, token: '', ticket, coreId, groupId, epoch: admitted.epoch }, core.name, true, (spent) => (open = stillOpen(spent)))) {
          state = null;
          settled = true;
          // A direct route found for a machine a member carried: the carried one goes once the direct one is in, never before.
          await letGo();
          return true;
        }
        if (open) return false;
        moved = true;
        return true;
      } catch {
        // The machine that vouches went away, or the member refused: the next pass asks again.
        return false;
      }
    };
    try {
      // Directly when an address answers in time, else through the first member that does, whichever answers first.
      const route = await firstRoute(this.#reach, addresses, relays, held.signal);
      this.#probing.delete(coreId);
      // It answered: that was the retry asked for while it waited. What follows is a ticket, with its own wait.
      if (route !== null) {
        this.#again.delete(coreId);
        this.#follow.delete(coreId);
        this.#fresh.delete(coreId);
      }
      if (route === null) {
        if (addresses.length === 0 && relays.length === 0) {
          if (!carried) state = 'insecure';
        } else unreached = true;
        return;
      }
      // Refused there on a second look (`moved`), a relay leaves its own addresses running while the group lists the member at an admission still open there.
      const took = await take(route.url, route.relayed ? route.url : null), group = issuerOf().store.group, listed = group?.cores.find((entry) => entry.coreId === coreId);
      const stands = group != null && listed !== undefined && !this.#memberMarked(group.id, coreId, listed.epoch)
        && this.#allowed(coreId, group.id).some((address) => addresses.includes(address) && this.#open(address, listed.epoch, group.id));
      if (took && (settled || route.direct === undefined || !stands)) return;
      // The member that carried the probe could not take the client there: its own addresses, should one answer, get their turn.
      const direct = route.direct === undefined ? null : await route.direct;
      if (direct !== null) { moved = false; await take(direct, null); }
    } finally {
      held.abort();
      this.#races.delete(held);
      this.#forgetIfAdmissionEnded(coreId);
      this.#running.delete(coreId);
      this.#probing.delete(coreId);
      // The member left the rosters while this ran: what it found is of an admission gone. One let in since is tried now.
      const gone = this.#gone.delete(coreId);
      if (gone) [unreached, settled, moved, state] = [false, true, false, null];
      const again = this.#again.delete(coreId) && !settled;
      const burst = this.#follow.get(coreId), follow = this.#follow.delete(coreId), retry = again || follow;
      const fresh = this.#fresh.delete(coreId);
      this.#directMiss.delete(coreId);
      // Carried as it ends, a relay having come back meanwhile included.
      if (unreached && !retry && upgrade?.store.connection === 'ready') {
        // A direct look for a machine a relay carries keeps its own pace: the member is not offline.
        this.#unreached.delete(coreId);
        this.#directMiss.add(coreId);
        this.#wake(coreId, at, at);
      } else if (unreached && !retry) {
        const since = fresh ? at : this.#unreached.get(coreId) ?? at;
        this.#unreached.set(coreId, since);
        this.#wake(coreId, at, since);
      } else {
        this.#unreached.delete(coreId);
        this.#cancelWake(coreId);
      }
      if (settled) this.#failures.delete(coreId);
      else if (!moved && !unreached) this.#failures.set(coreId, Math.min((this.#failures.get(coreId) ?? 0) + 1, 16));
      // A member left with no route while this ran, a mark another window wrote say, is shown as nothing, as a dropped one is.
      if (state === null || !this.#routes.has(coreId)) delete this.states[coreId];
      else this.states[coreId] = state;
      // The addresses changed under the attempt: the member is reached where they stand now, without
      // the minute's wait. Once a minute at most, or rosters made to flip would have tickets asked for without end.
      if (moved && this.#now() - (this.#movedAt.get(coreId) ?? -RETRY_MS) >= RETRY_MS) {
        this.#movedAt.set(coreId, this.#now());
        this.#attempts.delete(coreId);
        void this.reconcile();
      } else if ((retry || gone) && !moved) {
        // A retry was requested while this ran: the reconcile then passed this machine by.
        if (again) this.#failures.delete(coreId);
        burst?.add(coreId);
        this.#attempts.delete(coreId);
        void this.reconcile();
      }
    }
  }
}
