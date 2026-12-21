/*
 * The Contacts bot goes with the Bots role (`Group.botsHome`). When the group
 * names another member Bots host and this core runs the live built-in
 * contacts bot, this core moves the bot there (`agents.move`) before it hands
 * any contact link (`group-link.ts`). The move's request id comes from the
 * role's roster revision, so a restart sends the same move again and the host
 * takes it once. The links go only once the host answered that it holds a
 * bot and this core finished its half of the move (`BotMoves.unfinished`):
 * after a lost answer the host holds the bot while this core still does, so
 * the next sweep sends the same move until it ends here; until then this core
 * keeps both.
 *
 * The host hears first that a bot is coming. If the member that announced it
 * leaves the group before the bot arrived, the host makes a fresh one
 * (`agents.builtin.ensure`), so the group's contacts are not left without one.
 *
 * A host that runs its own bot already makes this core's copy a spare. A
 * spare is archived (`retire`): by the owner from its menu, or by this core
 * once its last contact link went to the host and its thread is idle. Before
 * it goes, every contact it serves is handed to the host and the asks still
 * waiting for it are offered there (`host-asks.ts`), its own threads' from
 * here and other members' by their member (`reoffer`); a contact or an ask
 * that cannot move keeps it. With no Mochis role, a copy goes only while
 * another member holds a live one and this core holds no contact and no
 * request. Once archived, it stays away while the member that runs the
 * group's stays in the group (`away`).
 */
import type { AgentProfile, CoordinationPeer } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { contactsBot } from './bot.ts';
import { contactsOff, contactsRefusal } from './switch.ts';

/** `<group id> <member core id>`: this core's copy was put away while that member runs the group's Contacts bot. */
const AWAY = 'contacts:bot-away';
/** The member whose Contacts bot is on its way to this Bots host. */
const COMING = 'contacts:bot-coming';
/** A move that failed is sent again this long after, or at the next forced sweep. */
const RETRY_MS = 30_000;
/** How long putting a spare away waits for its contacts' hands to the host to end. */
const HAND_MS = 15_000;

/** What the group link lends the bot's home: a forced sweep, then every hand it started ended or timed out. */
export type HandAll = (ms: number) => Promise<void>;

/** Why a spare stays, as `agents.profile.save` refuses it. */
const stays = (message: string): never => { throw refused(`agents.profile.save: ${message}`, { field: 'status', expected: ['active', 'paused'] }); };

/** The request id of the move to `host` for this revision of the Bots role: the same after a restart. */
export function botMoveId(revision: number, host: string): string { return `contacts-bot-${revision}-${host.slice(0, 16)}`; }

export class ContactBotHome {
  readonly #core: Core;
  /** The host and role revision that answered it holds a bot. */
  #ready: string | null = null;
  /** The host and role revision that runs its own bot beside this core's: this one is a spare. */
  #spare: string | null = null;
  /** A spare being put away, by the owner or by `tidy`. */
  #retiring: Promise<unknown> | null = null;
  /** The thread of a spare `tidy` found at work: its end sweeps again. */
  #idleWait: string | null = null;
  #job: Promise<void> | null = null;
  #next = 0;
  #closed = false;
  readonly #resweep: () => void;
  readonly #handAll: HandAll;

  constructor(core: Core, resweep: () => void, handAll: HandAll) {
    this.#core = core;
    this.#resweep = resweep;
    this.#handAll = handAll;
    // A spare left at work by `tidy`: its thread's end sweeps again.
    core.bus.onAny((name, payload) => {
      if (name !== 'thread.updated' || this.#idleWait === null || this.#closed) return;
      const thread = payload as { id?: string };
      if (thread.id !== this.#idleWait || core.threads.isBusy(thread.id)) return;
      this.#idleWait = null;
      this.#resweep();
    });
  }

  #revision(): number { return this.#core.group.roster?.botsHomeRev ?? 0; }

  // -- The member that holds the bot.

  /** The links may go to `host`: this core has no live contacts bot, or the host holds one now. `force` ignores the retry wait. */
  ready(host: CoordinationPeer, force = false): boolean {
    if (contactsBot(this.#core) === null) return true;
    const key = `${host.coreId}:${this.#revision()}`;
    if (this.#ready === key) return true;
    if (this.#job === null && (force || Date.now() >= this.#next)) {
      this.#job = this.#send(host, key)
        .catch(error => { if (!this.#closed) this.#core.log('info', `contacts: the Contacts mochi stays here for now (${messageOf(error)})`, { source: 'contacts' }); })
        .finally(() => { this.#job = null; });
    }
    return false;
  }

  async #send(host: CoordinationPeer, key: string): Promise<void> {
    this.#next = Date.now() + RETRY_MS;
    const holds = async (): Promise<boolean> => ((await this.#core.coordination.request(host, 'contact.hand', { action: 'bot' })) as { bot?: unknown } | null)?.bot === true;
    const moves = this.#core.workforce.moves;
    const requestId = botMoveId(this.#revision(), host.coreId);
    // A move sent before and not finished here goes again as it was: the host may hold the bot from it.
    // Otherwise the host learns a bot is coming, or already runs its own: then this one stays here and the links may go.
    if (moves.unfinished(requestId) || !await holds()) {
      const bot = contactsBot(this.#core);
      if (bot !== null) {
        // The Operator moves first. Its new machine cannot read this inbox's sequence numbers.
        for (const contact of this.#core.contacts.list()) this.#core.contacts.messages.deferQueued(contact);
        try { await moves.move({ agentId: bot.agentId, machine: host.coreId, requestId }); }
        catch (error) { if (moves.unfinished(requestId) || !await holds().catch(() => false)) throw error; }
      }
    }
    // Still here: the host answered that it runs its own. This copy is a spare, put away once its links went (`tidy`).
    if (contactsBot(this.#core) !== null) {
      this.#spare = key;
      this.#core.log('info', `contacts: ${host.name} runs its own Contacts mochi; the one here goes once its contacts moved there`, { source: 'contacts' });
    }
    this.#ready = key;
    if (!this.#closed) this.#resweep();
  }

  // -- A spare: a copy the group does not use.

  /**
   * After a sweep handed what it could: a spare whose links all went to the
   * host and whose thread is idle is archived, so the group keeps one bot
   * without the owner. `holding` is whether this core still holds a contact or
   * hands one now.
   */
  tidy(host: CoordinationPeer, holding: boolean): void {
    const bot = contactsBot(this.#core);
    if (bot === null || holding || this.#retiring !== null || this.#closed) return;
    if (this.#spare !== `${host.coreId}:${this.#revision()}`) return;
    // At work now: the sweep comes again once its thread is idle, since no timer runs without a contact.
    if (this.#core.threads.isBusy(bot.threadId)) { this.#idleWait = bot.threadId; return; }
    const agent = this.#core.workforce.records.find('profile', bot.agentId);
    if (agent === null) return;
    const { id, revision, createdAt: _createdAt, updatedAt: _updatedAt, ...value } = agent;
    void this.#core.workforce.builtins.archive({ id, expectedRevision: revision, value: { ...value, status: 'archived' } }, true)
      .then(() => this.#core.log('info', `contacts: ${host.name} runs the group's Contacts mochi; ${agent.name} here was archived`, { source: 'contacts' }))
      .catch(error => { if (!this.#closed) this.#core.log('info', `contacts: ${agent.name} stays here for now (${messageOf(error)})`, { source: 'contacts' }); });
  }

  /**
   * Archives `agent`, this core's live Contacts bot, with `save`: refuses
   * while it is the group's live one, else hands its contacts to the Mochis
   * host and refuses while one stays here. Every check runs again right
   * before the write, since the role, the contacts and the asks may change
   * while it waits. The asks waiting for it go to the host after (`retired`).
   * `auto` is `tidy`, which never cuts a turn.
   */
  retire(agent: AgentProfile, auto: boolean, save: () => AgentProfile): Promise<AgentProfile> {
    if (this.#retiring !== null) stays(`${agent.name} is being put away already; wait for it`);
    const job = this.#retire(agent, auto, save);
    // Until the write, this core answers `holds` with no bot: two members never put away each other's last one.
    this.#retiring = job.catch(() => {}).finally(() => { this.#retiring = null; });
    return job;
  }

  async #retire(agent: AgentProfile, auto: boolean, save: () => AgentProfile): Promise<AgentProfile> {
    const self = this.#core.coordination.card().coreId;
    const group = this.#core.group.roster?.id ?? null;
    const home = this.#core.group.roleOf('botsHome');
    const revision = this.#revision();
    const only = `${agent.name} is the group's Contacts mochi`;
    if (group === null) stays(`${only}: this machine is in no group`);
    if (home === self) stays(`${only} on its Mochis machine; pause or reset it`);
    let runners: string[];
    if (home === null) runners = await this.#alone(agent, only);
    else {
      await this.#handOff(agent, home);
      await this.#reoffer();
      runners = [home];
    }
    // Nothing changed while it waited: the same group and role, a member that runs one still in it, the same bot, nothing new held or asked here.
    if (this.#core.group.roster?.id !== group || this.#core.group.roleOf('botsHome') !== home || this.#revision() !== revision) stays(`the group or its Mochis machine changed while ${agent.name} was being put away; try again`);
    const runner = runners.find(coreId => this.#core.group.peers().some(peer => peer.coreId === coreId));
    if (runner === undefined) stays(`the machine that runs the group's Contacts mochi left the group while ${agent.name} was being put away; it stays`);
    const bot = contactsBot(this.#core);
    if (bot?.agentId !== agent.id) stays(`${agent.name} is no longer this machine's Contacts mochi`);
    if (auto && this.#core.threads.isBusy(bot!.threadId)) { this.#idleWait = bot!.threadId; stays(`${agent.name} is at work; it goes once its turn ended`); }
    this.#othersWait(agent);
    if (home === null) this.#idle(agent);
    else this.#left(agent, home);
    return this.#commit(save, `${group} ${runner}`);
  }

  /**
   * The archive and what follows it, at once: the mark that keeps the copy
   * away (`away`), the asks of this core's threads that waited for it, set to
   * go to the host, the profile and its thread. All or none is written.
   */
  #commit(save: () => AgentProfile, away: string): AgentProfile {
    const self = this.#core.coordination.card().coreId;
    let moved = 0;
    // One SQLite transaction: a stop or a failed write anywhere in it, the thread's archive included, leaves none of it.
    const saved = this.#core.bus.afterCommit(() => this.#core.journal.db.transaction(() => {
      this.#core.journal.setSetting(AWAY, away);
      const requests = this.#core.contacts.requests.list();
      if (this.#core.group.roleOf('botsHome') !== null) {
        for (const request of requests) {
          if (request.direction !== 'out' || request.status !== 'pending' || request.stage !== 'bot' || request.coreId !== '' || request.pendingHost !== undefined || request.from.coreId !== self) continue;
          Object.assign(request, { stage: 'host', pendingHost: {} });
          moved += 1;
        }
      }
      if (moved > 0) this.#core.contacts.requests.save(requests);
      return save();
    })());
    if (moved > 0) {
      this.#core.contacts.changed();
      this.#core.contacts.arm();
      this.#core.contacts.hostAsks.retry();
    }
    return saved;
  }

  /**
   * `agents.builtin.ensure` with this core's copy archived: the name of the
   * member that runs the group's Contacts bot instead, so the copy stays away.
   * The mark `commit` left holds while that member stays in the same group,
   * reachable or not; without one, a member that answers it runs one counts.
   */
  async away(): Promise<string | null> {
    const roster = this.#core.group.roster;
    const self = this.#core.coordination.card().coreId;
    const home = this.#core.group.roleOf('botsHome');
    const peers = this.#core.group.peers();
    const mark = (this.#core.journal.getSetting(AWAY) as string | undefined)?.split(' ');
    if (roster !== null && home !== self && mark?.[0] === roster.id) {
      const runner = peers.find(peer => peer.coreId === (home ?? mark[1]));
      if (runner) return runner.name;
    }
    if (roster !== null && home !== self) {
      const asked = peers.filter(peer => home === null || peer.coreId === home);
      const answers = await Promise.all(asked.map(peer => this.#core.coordination.request(peer, 'contact.hand', { action: 'holds' })
        .then(answer => (answer as { bot?: unknown } | null)?.bot === true ? peer.name : null, () => null)));
      const runner = answers.find(name => name !== null);
      if (runner) return runner;
    }
    // Brought back: the mark is over.
    if (mark !== undefined) this.#core.journal.deleteSetting(AWAY);
    return null;
  }

  /** With a Mochis role: the host must run its own, then every contact here is handed to it. */
  async #handOff(agent: AgentProfile, home: string): Promise<void> {
    const host = this.#core.group.peers().find(peer => peer.coreId === home);
    if (!host) stays(`the group's Mochis machine is not listed here yet; try again in a moment`);
    let holds: boolean;
    try { holds = ((await this.#core.coordination.request(host!, 'contact.hand', { action: 'bot' })) as { bot?: unknown } | null)?.bot === true; }
    catch (error) { return stays(`${host!.name} did not answer (${messageOf(error)}); ${agent.name} stays until it says it holds a Contacts mochi`); }
    // A host without one takes this copy instead: the move runs by itself (`ready`).
    if (!holds) stays(`${host!.name} holds no Contacts mochi yet; ${agent.name} moves there by itself`);
    const key = `${host!.coreId}:${this.#revision()}`;
    this.#ready = key;
    this.#spare = key;
    await this.#handAll(HAND_MS);
  }

  /** A contact still here keeps the copy, with the reason its hand failed. */
  #left(agent: AgentProfile, home: string): void {
    const left = this.#core.contacts.list();
    if (left.length === 0) return;
    const host = this.#core.group.peers().find(peer => peer.coreId === home)?.name ?? home;
    const why = left.map(contact => { const stuck = this.#core.contacts.groupLink.stuck(contact.coreId); return stuck ? `${contact.name} (${stuck})` : contact.name; });
    stays(`${agent.name} still serves ${why.join(', ')}, which did not move to ${host} yet; it stays until they do`);
  }

  /** With no Mochis role: a copy goes only while another member runs one, and nothing here needs this one. */
  async #alone(agent: AgentProfile, only: string): Promise<string[]> {
    this.#othersWait(agent);
    this.#idle(agent);
    // A member putting its own away answers no (`holds`), so two copies never both go.
    const answers = await Promise.all(this.#core.group.peers().map(peer => this.#core.coordination.request(peer, 'contact.hand', { action: 'holds' })
      .then(answer => (answer as { bot?: unknown } | null)?.bot === true ? peer.coreId : null, () => null)));
    const runners = answers.filter(coreId => coreId !== null);
    if (runners.length === 0) stays(`${only}: no other machine of the group that answers runs one; pause or reset it`);
    return runners;
  }

  /**
   * Asks another member filed here while this machine was the Mochis machine,
   * still waiting for this bot to pick a contact: their member offers each
   * again to the host under the same id (`contact.hand` `reoffer`), then it
   * leaves here. One whose member does not take it back keeps the copy.
   */
  async #reoffer(): Promise<void> {
    const self = this.#core.coordination.card().coreId;
    const home = this.#core.group.roleOf('botsHome');
    const revision = this.#revision();
    const peers = this.#core.group.peers();
    const asks = this.#core.contacts.requests.list().filter(request => request.direction === 'out' && request.status === 'pending' && request.stage === 'bot' && request.coreId === '' && request.from.coreId !== self);
    const taken = await Promise.all(asks.map(async request => {
      const member = peers.find(peer => peer.coreId === request.from.coreId);
      if (!member) return null;
      try {
        const answer = await this.#core.coordination.request(member, 'contact.hand', { action: 'reoffer', id: request.id });
        return (answer as { ok?: unknown } | null)?.ok === true ? request.id : null;
      } catch (error) {
        this.#core.log('info', `contacts: ${member.name} did not take back ask ${request.id} (${messageOf(error)})`, { source: 'contacts' });
        return null;
      }
    }));
    const gone = new Set(taken.filter(id => id !== null));
    // The role moved meanwhile, back here maybe: the member may offer its ask here again, so the copy stays until the next try.
    if (gone.size === 0 || this.#core.group.roleOf('botsHome') !== home || this.#revision() !== revision) return;
    const requests = this.#core.contacts.requests.list();
    this.#core.contacts.requests.save(requests.filter(request => !(gone.has(request.id) && request.direction === 'out' && request.from.coreId !== self && request.stage === 'bot' && request.status === 'pending')));
    this.#core.contacts.changed();
  }

  /** `contact.hand` `reoffer` from a member: an ask of a thread here it filed for its bot, which is being put away, goes again to the group's Mochis host. */
  reoffered(peer: CoordinationPeer, id: string): { ok: true } {
    const self = this.#core.coordination.card().coreId;
    const home = this.#core.group.roleOf('botsHome');
    // Here, the asker is still the Mochis machine, or none is: the ask stays with it.
    if (home === null || home === self || home === peer.coreId) throw refused(`contact.hand: ${peer.name} is ${home === peer.coreId ? 'still' : 'not'} the group's Mochis machine here; the ask stays there`);
    const requests = this.#core.contacts.requests.list();
    const request = requests.find(entry => entry.id === id && entry.direction === 'out' && entry.from.coreId === self);
    // Answered meanwhile, or never asked here: nothing waits on that member.
    if (!request || request.status !== 'pending' || request.pendingHost !== undefined || request.coreId !== '') return { ok: true };
    Object.assign(request, { stage: 'host', pendingHost: {}, contact: '' });
    this.#core.contacts.requests.save(requests);
    this.#core.contacts.changed();
    this.#core.contacts.arm();
    this.#core.contacts.hostAsks.retry();
    this.#core.log('info', `contacts: ${peer.name} put its Contacts mochi away; ask ${id} goes to the group's Mochis machine`, { source: 'contacts' });
    return { ok: true };
  }

  /** With no Mochis role, contacts and asks stay on this machine: the copy stays while one is here. */
  #idle(agent: AgentProfile): void {
    const contacts = this.#core.contacts.list();
    if (contacts.length > 0) stays(`${agent.name} serves ${contacts.map(contact => contact.name).join(', ')} here, and with no Mochis machine they stay on this machine; pause or reset it`);
    if (this.#core.contacts.requests.list().some(request => request.status === 'pending')) stays(`requests still wait on ${agent.name}; let them end first`);
  }

  /** Asks another member filed here, from when this machine was the Mochis machine: their member cannot take them back, so the copy stays until they end. */
  #othersWait(agent: AgentProfile): void {
    const self = this.#core.coordination.card().coreId;
    const members = new Set(this.#core.group.peers().map(peer => peer.coreId));
    const waiting = this.#core.contacts.requests.list().filter(request => request.direction === 'out' && request.status === 'pending' && members.has(request.from.coreId) && request.from.coreId !== self);
    if (waiting.length > 0) stays(`${waiting.length} ask${waiting.length === 1 ? '' : 's'} another machine of the group filed here still wait${waiting.length === 1 ? 's' : ''} on ${agent.name}; let them end first`);
  }

  /** `contact.hand` `holds`: whether this core runs a live Contacts bot it keeps, with nothing kept. */
  holds(): { bot: boolean } { return { bot: contactsBot(this.#core) !== null && this.#retiring === null }; }

  // -- The Bots host.

  /** `contact.hand` `bot`: a member says its bot is coming; the answer says whether this host holds one already. */
  coming(peer: CoordinationPeer): { bot: boolean } {
    const bot = contactsBot(this.#core) !== null;
    if (!bot) this.#core.journal.setSetting(COMING, peer.coreId);
    return { bot };
  }

  /** On the Bots host, at each sweep: the member that announced the bot left the group without sending it, so a fresh one starts here. */
  hosting(): void {
    if (contactsOff(this.#core)) return;
    const coming = this.#core.journal.getSetting(COMING) as string | undefined;
    if (coming === undefined) return;
    if (contactsBot(this.#core) === null && this.#core.group.peers().some(peer => peer.coreId === coming)) return;
    const forget = () => {
      if (this.#core.journal.getSetting(COMING) === coming) this.#core.journal.deleteSetting(COMING);
    };
    if (contactsBot(this.#core) !== null) { forget(); return; }
    if (this.#job !== null) return;
    this.#job = this.#core.workforce.builtins.ensure({ kind: 'contacts' })
      .then(forget, error => {
        if (contactsRefusal(error)) return;
        forget();
        this.#core.log('warn', `contacts: no Contacts mochi could start here (${messageOf(error)})`, { source: 'contacts' });
      })
      .finally(() => { this.#job = null; });
  }

  close(): Promise<unknown> { this.#closed = true; return Promise.all([this.#job, this.#retiring]); }
}
