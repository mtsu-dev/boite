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
 * waiting for it are offered there (`host-asks.ts`); a contact that cannot
 * move keeps it. With no Mochis role, a copy goes only while another member
 * holds a live one and this core holds no contact and no request.
 */
import type { AgentProfile, CoordinationPeer } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { contactsBot } from './bot.ts';
import { contactsOff, contactsRefusal } from './switch.ts';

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
  #job: Promise<void> | null = null;
  #next = 0;
  #closed = false;
  readonly #resweep: () => void;
  readonly #handAll: HandAll;

  constructor(core: Core, resweep: () => void, handAll: HandAll) {
    this.#core = core;
    this.#resweep = resweep;
    this.#handAll = handAll;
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
    if (this.#spare !== `${host.coreId}:${this.#revision()}` || this.#core.threads.isBusy(bot.threadId)) return;
    const agent = this.#core.workforce.records.find('profile', bot.agentId);
    if (agent === null) return;
    const { id, revision, createdAt: _createdAt, updatedAt: _updatedAt, ...value } = agent;
    void this.#core.workforce.builtins.archive({ id, expectedRevision: revision, value: { ...value, status: 'archived' } })
      .then(() => this.#core.log('info', `contacts: ${host.name} runs the group's Contacts mochi; ${agent.name} here was archived`, { source: 'contacts' }))
      .catch(error => { if (!this.#closed) this.#core.log('info', `contacts: ${agent.name} stays here for now (${messageOf(error)})`, { source: 'contacts' }); });
  }

  /**
   * Before `agent`, this core's live Contacts bot, is archived: refuses while
   * it is the group's live one, else hands its contacts to the Mochis host
   * and refuses while one stays here. The asks waiting for it go to the host
   * once it is archived (`retired`).
   */
  async retire(agent: AgentProfile): Promise<void> {
    if (this.#retiring !== null) stays(`${agent.name} is being put away already; wait for it`);
    const job = this.#retire(agent);
    this.#retiring = job.catch(() => {}).finally(() => { this.#retiring = null; });
    return job;
  }

  async #retire(agent: AgentProfile): Promise<void> {
    const self = this.#core.coordination.card().coreId;
    const home = this.#core.group.roleOf('botsHome');
    const only = `${agent.name} is the group's Contacts mochi`;
    if (home === self) stays(`${only} on its Mochis machine; pause or reset it`);
    if (home === null) return this.#alone(agent, only);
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
    const left = this.#core.contacts.list();
    if (left.length > 0) {
      const why = left.map(contact => { const stuck = this.#core.contacts.groupLink.stuck(contact.coreId); return stuck ? `${contact.name} (${stuck})` : contact.name; });
      stays(`${agent.name} still serves ${why.join(', ')}, which did not move to ${host!.name} yet; it stays until they do`);
    }
  }

  /** With no Mochis role: a copy goes only while another member runs one, and nothing here needs this one. */
  async #alone(agent: AgentProfile, only: string): Promise<void> {
    const contacts = this.#core.contacts.list();
    if (contacts.length > 0) stays(`${agent.name} serves ${contacts.map(contact => contact.name).join(', ')} here, and with no Mochis machine they stay on this machine; pause or reset it`);
    if (this.#core.contacts.requests.list().some(request => request.status === 'pending')) stays(`requests still wait on ${agent.name}; let them end first`);
    const answers = await Promise.all(this.#core.group.peers().map(peer => this.#core.coordination.request(peer, 'contact.hand', { action: 'holds' })
      .then(answer => (answer as { bot?: unknown } | null)?.bot === true, () => false)));
    if (!answers.some(Boolean)) stays(`${only}: no other machine of the group that answers runs one; pause or reset it`);
  }

  /** Once the spare is archived: the asks of this core's threads that waited for it go to the host's bot. */
  retired(): void {
    const home = this.#core.group.roleOf('botsHome');
    if (home === null || contactsBot(this.#core) !== null) return;
    const requests = this.#core.contacts.requests.list();
    let moved = 0;
    for (const request of requests) {
      if (request.direction !== 'out' || request.status !== 'pending' || request.stage !== 'bot' || request.coreId !== '' || request.pendingHost !== undefined) continue;
      Object.assign(request, { stage: 'host', pendingHost: {} });
      moved += 1;
    }
    if (moved === 0) return;
    this.#core.contacts.requests.save(requests);
    this.#core.contacts.changed();
    this.#core.contacts.arm();
    this.#core.contacts.hostAsks.retry();
  }

  /** `contact.hand` `holds`: whether this core runs a live Contacts bot, with nothing kept. */
  holds(): { bot: boolean } { return { bot: contactsBot(this.#core) !== null }; }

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
