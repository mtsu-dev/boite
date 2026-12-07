/*
 * A mochi's mailboxes, and what its Mail triggers read (docs/internals/mochis.md,
 * Mail trigger). A mailbox is a record (`agents.record`, kind `mailbox`) linked
 * to the Gmail connector: an MCP server of MCP Servers whose sign-in
 * (mcp/oauth.ts) holds the user's own OAuth client and its tokens, with the
 * read-only scope alone. No record, card or answer carries either. The core
 * reads the mailbox whatever the connector's switches for conversations.
 *
 * The core polls each connected mailbox that an enabled Mail trigger of an
 * active mochi reads (`MailReader`, reading.ts): Gmail's `search_threads`
 * every `pollMs`, `get_message` once per new mail. New mail ids go to each
 * trigger's durable queue in the journal settings in the same write that marks
 * them seen, so a restart or an outage loses none; the turn that quotes them
 * takes them off the queue in the commit that admits it, and leaves a
 * receipt, so none comes twice.
 *
 * A mochi sets up its own Mail trigger with at most two cards: the plan card,
 * a decision card whose lines the core composes from what it creates, and the
 * access card, whose button starts the owner's sign-in of the connector on
 * Google's page in the user's browser. Nothing here clicks, reads or answers
 * for the user.
 */
import {
  AGENT_MAILBOXES_MAX, AGENT_MAIL_ACCESS_OPTIONS, AGENT_MAIL_ACCESS_TEXT, AGENT_MAIL_FILTERS, AGENT_MAIL_PLAN_TEXT, GMAIL_MCP_SCOPE, GMAIL_MCP_URL, GOOGLE_MAIL_SCOPE, mailPlanLines, mailSample,
  type AgentMailbox, type AgentMailItem, type AgentMailPlan, type AgentMailTriage, type AgentProfile, type AgentTrigger, type AgentTriggerConfig, type AgentTriggerSource,
  type McpAuthStatus, type McpServer, type RpcParams, type RpcResult, type ThreadSummary,
} from '@boite/contracts';
import type { Core } from '../../core.ts';
import { invalidParams, messageOf, refused, unavailable } from '../../errors.ts';
import type { AgentStore } from '../store.ts';
import { mailTriage } from '../trigger-validation.ts';
import { integer, oneOf, text } from '../validation.ts';
import { checkGoogleClient, googleClientFile, type GoogleClient } from './google-client.ts';
import { MailReader } from './reading.ts';
import type { MailSorter } from './triage.ts';

/** Tests point the Gmail connector at a local server and shorten the poll. */
export interface MailOptions { gmailUrl?: string; pollMs?: number }

/** How long a Go on a plan card covers its steps. */
export const MAIL_PLAN_GO_MS = 7 * 86_400_000;
const CLIENT_FILE_MAX = 64 * 1024;
const CONNECTOR_NAME = 'Gmail';

type MailboxChange = Partial<Pick<AgentMailbox, 'serverId' | 'connector' | 'status' | 'hasClient' | 'connectedAt' | 'withheld' | 'setAside'>>;

export class AgentMailboxes {
  readonly #core: Core;
  readonly #store: AgentStore;
  readonly #gmailUrl: string;
  readonly #shutdown = new AbortController();
  /** What the core reads, and the sorts (reading.ts, triage.ts). */
  readonly reader: MailReader;
  #syncing = false;
  /** Mailboxes whose sign-in the owner started with Connect: the next sign-in of their connector connects them. */
  readonly #awaiting = new Set<string>();
  #unsubscribe: (() => void) | null = null;

  constructor(core: Core, store: AgentStore, options: MailOptions = {}) {
    this.#core = core;
    this.#store = store;
    this.#gmailUrl = options.gmailUrl ?? GMAIL_MCP_URL;
    this.reader = new MailReader(core, store, {
      pollMs: options.pollMs,
      update: (mailbox, change) => this.#update(mailbox, change),
      triggersOf: (mailboxId, enabledOnly) => this.#triggersOf(mailboxId, enabledOnly),
      server: mailbox => this.#gmailServer(mailbox.serverId),
    });
  }

  /** The sorts of the Mail triggers that have one (triage.ts). */
  get sorter(): MailSorter { return this.reader.sorter; }

  get #records() { return this.#store.records; }

  list(agentId?: string): AgentMailbox[] {
    const all = this.#records.list('mailbox');
    return agentId === undefined ? all : all.filter(mailbox => mailbox.agentId === agentId);
  }

  #mailbox(id: unknown): AgentMailbox { return this.#records.get('mailbox', text(id, 'mailboxId', 160)); }

  /** The mochi whose own conversation `threadId` is: not a subagent's, a plain thread's or another mochi's. */
  #ownMochi(threadId: unknown, method: string): { agent: AgentProfile; thread: ThreadSummary } {
    const thread = this.#core.threads.require(text(threadId, 'threadId', 160));
    const agent = thread.parentThreadId ? null : this.#store.agentOfThread(thread.id);
    if (agent === null) throw refused(`${method}: only a mochi sets up its own Mail trigger, from its own conversation`, { field: 'threadId', threadId: thread.id });
    return { agent, thread };
  }

  #ownMailbox(agent: AgentProfile, id: unknown): AgentMailbox {
    const mailbox = this.#mailbox(id);
    if (mailbox.agentId !== agent.id) throw refused(`mailboxId: ${mailbox.id} is not one of ${agent.name}'s mailboxes; boite mochi mail lists them`, { field: 'mailboxId' });
    return mailbox;
  }

  #create(agent: AgentProfile): AgentMailbox {
    if (this.list(agent.id).length >= AGENT_MAILBOXES_MAX) throw refused(`mailbox: a mochi holds at most ${AGENT_MAILBOXES_MAX} mailboxes; disconnect one it no longer reads`, { field: 'mailboxId' });
    return this.#records.create('mailbox', { agentId: agent.id, provider: 'google', serverId: null, connector: null, status: 'waiting', hasClient: false, connectedAt: null });
  }

  #update(mailbox: AgentMailbox, change: MailboxChange): AgentMailbox {
    const current = this.#records.get('mailbox', mailbox.id);
    const { id: _id, revision, createdAt: _created, updatedAt: _updated, ...draft } = current;
    const next: Record<string, unknown> = { ...draft, ...change };
    for (const key of Object.keys(next)) if (next[key] === undefined) delete next[key];
    return this.#records.update('mailbox', current.id, revision, next as typeof draft);
  }

  #triggersOf(mailboxId: string, enabledOnly = true): AgentTrigger[] {
    return this.#records.list('trigger').filter(trigger => trigger.source.kind === 'mail' && trigger.source.mailboxId === mailboxId && (!enabledOnly || trigger.enabled));
  }

  // -- the Gmail connector ---------------------------------------------------------

  /** An installed Gmail connector by id: an HTTP server at Gmail's MCP address that signs in. */
  #gmailServer(id: string | null): McpServer | null {
    if (id === null) return null;
    const server = this.#core.mcp.list().servers.find(entry => entry.id === id);
    return server !== undefined && server.transport === 'http' && server.url === this.#gmailUrl && server.oauth !== undefined ? server : null;
  }

  /** The mailbox's connector, else the one signed in, else the first installed; null when there is none. */
  #connectorFor(mailbox?: AgentMailbox): McpServer | null {
    const linked = this.#gmailServer(mailbox?.serverId ?? null);
    if (linked !== null) return linked;
    const all = this.#core.mcp.list().servers.filter(server => this.#gmailServer(server.id) !== null);
    return all.find(server => this.#core.mcp.oauth.connected(server)) ?? all[0] ?? null;
  }

  /** Installs the Gmail connector, off for conversations: Mail triggers read it whatever its switches. */
  #install(): McpServer {
    if (this.#core.policy.values.mcp === false) throw this.#core.policy.refusal('mcp');
    const taken = new Set(this.#core.mcp.list().servers.map(server => server.name.toLowerCase()));
    let name = CONNECTOR_NAME;
    for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${CONNECTOR_NAME} ${n}`;
    const server = this.#core.mcp.save({ name, transport: 'http', url: this.#gmailUrl, enabled: false, scope: 'global', projectIds: [], oauth: { scope: GMAIL_MCP_SCOPE } });
    this.#core.logs.info('Gmail connector installed for a Mail trigger', { source: 'agents', event: 'mail.connector', data: { serverId: server.id } });
    return server;
  }

  #link(mailbox: AgentMailbox, server: McpServer): AgentMailbox {
    const hasClient = this.#core.mcp.oauth.hasOwnClient(server);
    if (mailbox.serverId === server.id && mailbox.connector === server.name && mailbox.hasClient === hasClient) return mailbox;
    const linked = this.#update(mailbox, { serverId: server.id, connector: server.name, hasClient });
    this.#core.workforce.changed();
    return linked;
  }

  #pasted(client: unknown): GoogleClient {
    const given = client as { clientId?: unknown; clientSecret?: unknown } | null;
    try { return checkGoogleClient(given?.clientId, given?.clientSecret); }
    catch (error) { throw invalidParams(messageOf(error), { field: 'client' }); }
  }

  /** Keeps the owner's client on the connector; the connector's former tokens go if they were another client's. */
  async #keepClient(server: McpServer, client: GoogleClient): Promise<void> {
    await this.#core.mcp.oauth.keepClient(server.id, { id: client.clientId, secret: client.clientSecret });
  }

  // -- the plan card, the client, the access card --------------------------------

  /** `agents.mail.plan`: the plan card, composed here from what it creates; the Go covers exactly that, once. */
  plan(params: RpcParams<'agents.mail.plan'>): RpcResult<'agents.mail.plan'> {
    const { agent, thread } = this.#ownMochi(params.threadId, 'agents.mail.plan');
    const trigger = {
      name: text(params.name, 'name', 80),
      prompt: text(params.prompt, 'prompt', 4000),
      filter: oneOf(params.filter, 'filter', AGENT_MAIL_FILTERS),
      cooldownSeconds: params.cooldownSeconds === undefined ? 60 : integer(params.cooldownSeconds, 'cooldownSeconds', 1, 86_400),
    };
    const sorter = params.triage === undefined ? null : this.sorter.check(agent, mailTriage(params.triage, 'triage'), 'triage');
    const triage = sorter === null ? undefined : { providerId: sorter.providerId, accountId: sorter.accountId, model: sorter.model };
    const mine = this.list(agent.id);
    const mailbox = mine.find(entry => entry.status === 'connected') ?? mine.find(entry => entry.status !== 'connected') ?? this.#create(agent);
    const server = this.#connectorFor(mailbox);
    const connected = server !== null && this.#core.mcp.oauth.connected(server);
    const client: AgentMailPlan['client'] = server !== null && (connected || this.#core.mcp.oauth.hasOwnClient(server)) ? 'existing' : 'create';
    const plan: AgentMailPlan = {
      provider: 'google', client, mailboxId: mailbox.id, scope: GOOGLE_MAIL_SCOPE,
      trigger: triage === undefined ? trigger : { ...trigger, triage },
      ...(sorter === null ? {} : { triageName: sorter.name }),
      ...(server === null ? {} : { connector: { name: server.name, connected } }),
    };
    const asked = this.#store.decisions.ask(thread, { text: AGENT_MAIL_PLAN_TEXT, decision: mailPlanLines(plan) }, plan);
    return { questionId: asked.questionId, mailbox: this.#records.get('mailbox', mailbox.id), client };
  }

  /**
   * `agents.mail.client`. A mochi, after a Go on a plan that creates the
   * client: without a download, the redirect address to register on it (the
   * connector installed first if there is none); with one, the client file its
   * browser downloaded, read here, kept in the connector's sign-in and
   * deleted. The owner pastes a client instead.
   */
  async client(params: RpcParams<'agents.mail.client'>): Promise<RpcResult<'agents.mail.client'>> {
    let mailbox = this.#mailbox(params.mailboxId);
    if (params.threadId === undefined) {
      if (params.client === undefined) throw invalidParams('client: expected { clientId, clientSecret }', { field: 'client' });
      const pasted = this.#pasted(params.client);
      const server = this.#connectorFor(mailbox) ?? this.#install();
      mailbox = this.#link(mailbox, server);
      await this.#keepClient(server, pasted);
      return { mailbox: this.#link(this.#records.get('mailbox', mailbox.id), server) };
    }
    const { agent, thread } = this.#ownMochi(params.threadId, 'agents.mail.client');
    mailbox = this.#ownMailbox(agent, mailbox.id);
    if (params.client !== undefined) throw refused('client: a mochi never handles a client secret; name the file its browser downloaded with downloadId', { field: 'client' });
    const covering = () => {
      const go = this.#store.decisions.mailGo(agent.id, mailbox.id, MAIL_PLAN_GO_MS);
      if (go === null || go.mail?.client !== 'create' || go.mailSpent?.includes('client')) {
        throw refused('agents.mail.client: a mochi hands over a client file once, after the user answered Go on a plan card that creates the client (boite mochi mail plan)', { field: 'mailboxId' });
      }
      return go;
    };
    covering();
    const server = this.#connectorFor(mailbox) ?? this.#install();
    mailbox = this.#link(mailbox, server);
    const holds = `the Gmail connector "${server.name}" already holds a client; ask for access with boite mochi mail connect ${mailbox.id}`;
    if (params.downloadId === undefined) {
      if (this.#core.mcp.oauth.hasOwnClient(server)) throw refused(holds, { field: 'mailboxId' });
      const status = await this.#core.mcp.oauth.start(server.id);
      if (status.needsClient !== true || status.redirectUri === undefined) {
        // A sign-in page opened after all: opening it is the owner's, never the mochi's.
        if (status.state === 'pending') await this.#core.mcp.oauth.disconnect(server.id);
        throw unavailable(`the Gmail connector "${server.name}" did not ask for a client of its own${status.error ? `: ${status.error}` : ''}`, { mailboxId: mailbox.id });
      }
      return { mailbox, redirectUri: status.redirectUri };
    }
    const downloadId = text(params.downloadId, 'downloadId', 200);
    // Taken, the file is deleted, whatever comes next: it holds a client secret.
    const bytes = this.#core.browser.takeDownload(thread.id, downloadId, CLIENT_FILE_MAX);
    // The client the connector holds stays, with the access it signed in, which other mailboxes may read through.
    const held = refused(`${holds}; the download was deleted`, { field: 'mailboxId' });
    let client: GoogleClient;
    try {
      if (this.#core.mcp.oauth.hasOwnClient(server)) throw held;
      client = googleClientFile(bytes);
    } catch (error) {
      if (error === held) throw held;
      throw refused(`downloadId: ${messageOf(error)}; the download was deleted`, { field: 'downloadId' });
    } finally { bytes.fill(0); }
    // A client the owner pastes while the connector's sign-in is looked up stays too.
    await this.#core.mcp.oauth.keepClient(server.id, { id: client.clientId, secret: client.clientSecret }, held);
    this.#store.decisions.spendMail(agent.id, covering().id, 'client');
    return { mailbox: this.#link(this.#records.get('mailbox', mailbox.id), server) };
  }

  /**
   * `agents.mail.access`: the access card, after a Go on the plan, or to
   * connect again a mailbox that was connected. A Go whose plan showed the
   * connector signed in connects the mailbox at once instead, once.
   */
  access(params: RpcParams<'agents.mail.access'>): RpcResult<'agents.mail.access'> {
    const { agent, thread } = this.#ownMochi(params.threadId, 'agents.mail.access');
    let mailbox = this.#ownMailbox(agent, params.mailboxId);
    if (mailbox.status === 'connected') throw refused(`mailbox ${mailbox.id} is connected through ${mailbox.connector ?? 'its Gmail connector'}; there is nothing to ask`, { field: 'mailboxId' });
    const go = this.#store.decisions.mailGo(agent.id, mailbox.id, MAIL_PLAN_GO_MS);
    const known = mailbox.connectedAt !== null || this.#triggersOf(mailbox.id, false).length > 0;
    if (go === null && !known) {
      throw refused('agents.mail.access: ask for access after the user answered Go on your plan card (boite mochi mail plan), or to connect again a mailbox that was connected', { field: 'mailboxId' });
    }
    const server = this.#connectorFor(mailbox);
    if (server === null || (!this.#core.mcp.oauth.connected(server) && !this.#core.mcp.oauth.hasOwnClient(server))) {
      throw refused(`mailbox ${mailbox.id}: the Gmail connector holds no OAuth client yet: create it in Google's console and hand the downloaded file over with boite mochi mail client ${mailbox.id} <download-id>`, { field: 'mailboxId' });
    }
    mailbox = this.#link(mailbox, server);
    if (go !== null && go.mail?.connector?.connected === true && !go.mailSpent?.includes('access') && this.#core.mcp.oauth.connected(server)) {
      this.#records.transaction(() => this.#store.decisions.spendMail(agent.id, go.id, 'access'));
      this.#connected(mailbox, server);
      return { mailbox: this.#records.get('mailbox', mailbox.id) };
    }
    const open = this.#core.threads.listQuestions(thread.id).find(question => question.mailAccess?.mailboxId === mailbox.id);
    if (open !== undefined) throw refused(`the access card for this mailbox is still open (${open.id}); wait for the user`, { field: 'mailboxId', questionId: open.id });
    const asked = this.#core.threads.cards.drawAsync(thread, {
      text: AGENT_MAIL_ACCESS_TEXT,
      options: AGENT_MAIL_ACCESS_OPTIONS.map(option => ({ ...option })),
      allowText: false,
      multiple: false,
      async: true,
      mailAccess: { agentId: agent.id, mailboxId: mailbox.id, provider: mailbox.provider },
    });
    this.#core.workforce.changed();
    return { questionId: asked.questionId, mailbox };
  }

  // -- the owner's sign-in --------------------------------------------------------

  /**
   * `agents.mail.connect`, the owner's: links the mailbox to the Gmail
   * connector and starts the connector's sign-in, Google's page opened by the
   * app in the user's browser. The callback reaches the connector's sign-in;
   * the mailbox follows it (`#sync`).
   */
  async connect(params: RpcParams<'agents.mail.connect'>): Promise<RpcResult<'agents.mail.connect'>> {
    if (this.#shutdown.signal.aborted) throw refused('the core is shutting down');
    const given = params.client === undefined ? null : this.#pasted(params.client);
    let mailbox: AgentMailbox;
    if (params.mailboxId !== undefined) mailbox = this.#mailbox(params.mailboxId);
    else {
      const agent = this.#records.get('profile', text(params.agentId, 'agentId', 160));
      mailbox = this.list(agent.id).find(entry => entry.status !== 'connected') ?? this.#create(agent);
    }
    const server = this.#connectorFor(mailbox) ?? this.#install();
    mailbox = this.#link(mailbox, server);
    if (given !== null) await this.#keepClient(server, given);
    if (this.#core.mcp.oauth.connected(server)) {
      this.#connected(this.#records.get('mailbox', mailbox.id), server);
      return { mailbox: this.#records.get('mailbox', mailbox.id) };
    }
    let status: McpAuthStatus;
    try { status = await this.#core.mcp.oauth.start(server.id); }
    catch (error) {
      // The user reads why on the card; the mochi hears it once, so it neither waits on a sign-in nor offers the card again for nothing.
      const why = messageOf(error);
      this.#core.agentRuntime.fact(mailbox.agentId, {
        key: `mail-sign-in:${mailbox.id}:${why}`,
        quiet: true,
        urgent: false,
        threadIds: [],
        text: `The sign-in for your mailbox ${mailbox.id} failed: ${why}. The user saw this on the card. Only they can fix it: do not offer the card again before they say it is done.`,
      });
      throw error;
    }
    mailbox = this.#link(this.#records.get('mailbox', mailbox.id), server);
    if (status.needsClient === true) {
      throw refused(`client: the Gmail connector holds no Google OAuth client yet; paste the client ID and secret of your Web application client, with ${status.redirectUri ?? 'the redirect address MCP Servers shows'} among its authorized redirect URIs`, { field: 'client', mailboxId: mailbox.id, ...(status.redirectUri !== undefined ? { redirectUri: status.redirectUri } : {}) });
    }
    if (status.url === undefined) throw unavailable(`Could not start the sign-in of ${server.name}${status.error ? `: ${status.error}` : ''}`, { mailboxId: mailbox.id });
    this.#awaiting.add(mailbox.id);
    return { mailbox, url: status.url };
  }

  /**
   * The mailbox reads its connector from now: mails that came before are not
   * delivered. One whose access broke reads on from where it stopped instead
   * (`MailReader.resume`).
   */
  #connected(mailbox: AgentMailbox, server: McpServer): void {
    const now = Date.now();
    this.#awaiting.delete(mailbox.id);
    this.#records.transaction(() => {
      const lost = this.#records.get('mailbox', mailbox.id).status === 'lost';
      this.#update(mailbox, { status: 'connected', serverId: server.id, connector: server.name, hasClient: this.#core.mcp.oauth.hasOwnClient(server), connectedAt: now });
      if (lost) this.reader.resume(mailbox.id);
      else this.reader.restart(mailbox.id, now);
    });
    this.#core.threads.cards.settle(request => request.mailAccess?.mailboxId === mailbox.id ? { optionIds: ['connected'], value: server.name } : null, 'the sign-in');
    this.#core.workforce.changed();
    this.#core.logs.info('Mailbox connected', { source: 'agents', event: 'mail.connected', data: { mailboxId: mailbox.id, serverId: server.id } });
    this.reader.wake();
  }

  /**
   * Each linked mailbox follows its connector's sign-in: signed in, the one
   * the owner is connecting, or one that was lost, is connected (any other
   * waits for Connect, so no sign-in connects a mailbox without the user);
   * refused for good, it is lost and its mochi hears it once; signed out, it
   * waits; removed or moved off Gmail, it is unlinked.
   */
  #sync(): void {
    if (this.#shutdown.signal.aborted || this.#syncing) return;
    this.#syncing = true;
    try {
      for (const mailbox of this.#records.list('mailbox')) {
        if (mailbox.serverId === null) continue;
        const server = this.#gmailServer(mailbox.serverId);
        if (server === null) {
          this.#update(mailbox, { serverId: null, connector: null, hasClient: false, status: 'waiting' });
          this.reader.forget(mailbox.id, false);
          this.#core.workforce.changed();
          continue;
        }
        const state = this.#core.mcp.oauth.status(server.id).state;
        // Signed in: a mailbox the owner is connecting, or one whose connection broke, reads again; another waits for Connect.
        if (state === 'connected' && (mailbox.status === 'lost' || (mailbox.status === 'waiting' && this.#awaiting.has(mailbox.id)))) this.#connected(mailbox, server);
        else if (state === 'reconnect' && mailbox.status === 'connected') this.reader.lost(mailbox, 'Google refused the Gmail connector\'s saved access: it was revoked or it expired, or its OAuth client was deleted');
        else if (state === 'disconnected' && mailbox.status !== 'waiting') {
          this.#update(mailbox, { status: 'waiting' });
          this.reader.forget(mailbox.id, false);
          this.#core.workforce.changed();
        } else {
          const hasClient = this.#core.mcp.oauth.hasOwnClient(server);
          if (hasClient !== mailbox.hasClient || server.name !== mailbox.connector) {
            this.#update(mailbox, { hasClient, connector: server.name });
            this.#core.workforce.changed();
          }
        }
      }
    } catch (error) {
      this.#core.log('warn', `mail: could not follow the Gmail connector: ${messageOf(error)}`);
    } finally {
      this.#syncing = false;
    }
  }

  /** `agents.mail.disconnect`: the mochi stops reading the mailbox; the connector stays signed in. */
  disconnect(params: RpcParams<'agents.mail.disconnect'>): RpcResult<'agents.mail.disconnect'> {
    let mailbox = this.#mailbox(params.mailboxId);
    if (params.threadId !== undefined) mailbox = this.#ownMailbox(this.#ownMochi(params.threadId, 'agents.mail.disconnect').agent, mailbox.id);
    this.#awaiting.delete(mailbox.id);
    const kept = this.#records.transaction(() => {
      this.reader.forget(mailbox.id, true);
      return this.#update(mailbox, { status: 'waiting', serverId: null, connector: null, hasClient: false, withheld: undefined });
    });
    this.#core.workforce.changed();
    return { mailbox: kept };
  }

  /** A mochi that leaves this machine or is reset: its mailboxes go; the Gmail connector stays. */
  removeForAgent(agentId: string): void {
    for (const mailbox of this.list(agentId)) {
      this.#records.remove('mailbox', mailbox.id);
      this.#awaiting.delete(mailbox.id);
      this.reader.forget(mailbox.id, true);
    }
  }

  // -- floors on a mochi's own triggers (triggers.ts) ------------------------------

  /**
   * A mochi creates a Mail trigger, or points one at another mailbox, only as
   * the Go on its plan card names it: same mailbox, name, prompt, filter and
   * cooldown. Answers what to spend in the save's transaction.
   */
  checkMochiTrigger(agent: AgentProfile, value: AgentTriggerConfig): () => void {
    if (value.source.kind !== 'mail') return () => undefined;
    const { mailboxId, filter } = value.source;
    const go = this.#store.decisions.mailGo(agent.id, mailboxId, MAIL_PLAN_GO_MS);
    const planned = go?.mail?.trigger;
    if (go === null || planned === undefined || go.mailSpent?.includes('trigger')) {
      throw refused('source.kind: a mochi creates a Mail trigger only after the user answered Go on its plan card (boite mochi mail plan), once per Go, whatever its Alone list says', { field: 'source', floor: 'mail-trigger' });
    }
    if (planned.name !== value.name || planned.prompt !== value.prompt || planned.filter !== filter || planned.cooldownSeconds !== value.cooldownSeconds || !sameTriage(planned.triage, value.source.triage)) {
      throw refused(`trigger: the Go on ${go.id} covers the trigger "${planned.name}" with exactly the prompt, filter, sort and cooldown its card showed; create that one, or ask with a new plan card`, { field: 'value', floor: 'mail-trigger', questionId: go.id });
    }
    return () => this.#store.decisions.spendMail(agent.id, go.id, 'trigger');
  }

  /** The trigger's mailbox is the mochi's, and its sort a model the mochi may run a pass on. */
  checkMailSource(agent: AgentProfile, source: Extract<AgentTriggerSource, { kind: 'mail' }>): void {
    const mailbox = this.#records.find('mailbox', source.mailboxId);
    if (mailbox === null || mailbox.agentId !== agent.id) throw refused(`source.mailboxId: expected a mailbox of ${agent.name}; connect one first`, { field: 'source.mailboxId' });
    if (source.triage !== undefined) this.sorter.check(agent, source.triage);
  }

  /** `agents.mail.models`: what the mochi may sort its mail with, small models first. */
  models(params: RpcParams<'agents.mail.models'>): RpcResult<'agents.mail.models'> {
    const agent = params.threadId !== undefined ? this.#ownMochi(params.threadId, 'agents.mail.models').agent : this.#records.get('profile', text(params.agentId, 'agentId', 160));
    return { models: this.sorter.models(agent) };
  }

  // -- what the triggers and the runtime ask of the reader --------------------------

  triggerChanged(triggerId: string, trigger: AgentTrigger | null, previous: AgentTrigger | null): void { this.reader.triggerChanged(triggerId, trigger, previous); }

  queued(triggerId: string, mailboxId: string): ReadonlySet<string> { return this.reader.queued(triggerId, mailboxId); }

  delivered(triggerId: string, mailboxId: string, ids: readonly string[]): () => void { return this.reader.delivered(triggerId, mailboxId, ids); }

  /** What Tester sends: a sample, nothing read from the mailbox. */
  sample(): AgentMailItem { return mailSample(new Date().toISOString()); }

  pollNow(): Promise<void> { return this.reader.pollNow(); }

  start(): void {
    this.#unsubscribe = this.#core.bus.onCommitted(name => {
      if (name === 'mcp.changed') queueMicrotask(() => this.#sync());
    });
    this.#sync();
    this.reader.start();
  }

  close(): void {
    this.#shutdown.abort();
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    this.reader.close();
  }
}

function sameTriage(a: AgentMailTriage | undefined, b: AgentMailTriage | undefined): boolean {
  return a === undefined || b === undefined ? a === b : a.providerId === b.providerId && a.accountId === b.accountId && a.model === b.model;
}
