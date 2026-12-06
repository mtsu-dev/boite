/*
 * A mochi's mailboxes, and what its Mail triggers read (docs/internals/mochis.md,
 * Mail trigger). A mailbox is a record (`agents.record`, kind `mailbox`); its
 * OAuth client and tokens live in `mochi-mail.json` (secrets.ts) and in the
 * process's masks, never in the journal.
 *
 * The core polls each connected mailbox that an enabled Mail trigger of an
 * active mochi reads: Gmail's profile every `pollMs`, its history when the
 * history id moved. New mail ids go to each trigger's durable queue in the
 * journal settings in the same write that moves the history id, so a restart
 * or an outage loses none; the turn that quotes them takes them off the queue
 * in the commit that admits it, and leaves a receipt, so none comes twice.
 *
 * A mochi sets up its own Mail trigger with two cards: the plan card, a
 * decision card whose lines the core composes from what it creates, and the
 * access card, whose button starts the owner's sign-in on Google's page in the
 * user's browser. Nothing here clicks, reads or answers for the user.
 */
import { createHash } from 'node:crypto';
import {
  AGENT_MAILBOXES_MAX, AGENT_MAIL_ACCESS_OPTIONS, AGENT_MAIL_ACCESS_TEXT, AGENT_MAIL_FILTERS, AGENT_MAIL_PER_WAKE, AGENT_MAIL_PLAN_TEXT, AGENT_MAIL_SET_ASIDE_KEPT, GOOGLE_MAIL_SCOPE, mailPlanLines, mailSample,
  type AgentMailbox, type AgentMailItem, type AgentMailPlan, type AgentMailSetAside, type AgentMailTriage, type AgentProfile, type AgentTrigger, type AgentTriggerConfig, type AgentTriggerSource,
  type RpcParams, type RpcResult, type ThreadSummary,
} from '@boite/contracts';
import type { Core } from '../../core.ts';
import { invalidParams, messageOf, refused } from '../../errors.ts';
import type { CallbackListener, CallbackOutcome } from '../../mcp/oauth-callback.ts';
import { archivePass } from '../pass-child.ts';
import type { AgentStore } from '../store.ts';
import { mailTriage } from '../trigger-validation.ts';
import { integer, oneOf, text } from '../validation.ts';
import { GOOGLE_ENDPOINTS, type GoogleEndpoints } from './endpoints.ts';
import type { GmailMail, GoogleClient, GoogleSignIn } from './google.ts';
import { MailSecrets, type MailSecret } from './secrets.ts';
import { MailSorter, type MailVerdict, type SortRun } from './triage.ts';

type Google = typeof import('./google.ts');

/** Tests point Google at a local server and shorten the poll. */
export interface MailOptions { google?: Partial<GoogleEndpoints>; pollMs?: number }

const STATE_KEY = 'agents:mail-state:';
const DELIVERED = 'trigger-mail';
const POLL_MS = 15_000;
const RETRY_MAX_MS = 5 * 60_000;
const SIGN_IN_TIMEOUT_MS = 10 * 60_000;
const RENEW_BEFORE_MS = 60_000;
/** Mail ids a trigger's queue keeps; past it, the oldest go. */
const QUEUE_MAX = 200;
/** Sorts of one trigger that run at once; the mails past them wait for the next check. */
const SORTS_AT_ONCE = 3;
/** A mail's sort mark once it may wake the mochi; a running sort's mark is its child thread's id. */
const WAKE = 'wake';
/** How long a Go on a plan card covers its steps. */
export const MAIL_PLAN_GO_MS = 7 * 86_400_000;
const CACHE_MAX = 500;
const CLIENT_FILE_MAX = 64 * 1024;
const MASK_SCOPE = 'mochi-mail:';
const MASK_NAME = 'Mail sign-in';
const encoder = new TextEncoder();

/**
 * A mailbox's reading, in the journal settings: where Gmail's history stands,
 * each trigger's mails not delivered yet, and since when no enabled trigger
 * reads it. sorted: per trigger with a sort, the mark of each queued mail
 * sorted or being sorted; a mail without one is sorted on the next check.
 */
interface MailState { historyId: string | null; checkedAt: number | null; idleSince: number | null; queues: Record<string, string[]>; sorted: Record<string, Record<string, string>> }

interface SignIn { listener: CallbackListener; sign: GoogleSignIn; timer: ReturnType<typeof setTimeout>; abort: AbortController }

class MailboxLost extends Error {}

export class AgentMailboxes {
  readonly #core: Core;
  readonly #store: AgentStore;
  readonly #secrets: MailSecrets;
  readonly #endpoints: GoogleEndpoints;
  readonly #pollMs: number;
  readonly #signIns = new Map<string, SignIn>();
  readonly #cache = new Map<string, GmailMail | null>();
  readonly #retry = new Map<string, { at: number; delayMs: number }>();
  readonly #shutdown = new AbortController();
  /** The sorts of the Mail triggers that have one (triage.ts). */
  readonly sorter: MailSorter;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #polling: Promise<void> | null = null;
  #started = false;

  constructor(core: Core, store: AgentStore, options: MailOptions = {}) {
    this.#core = core;
    this.#store = store;
    this.#secrets = new MailSecrets(core.dataDir);
    this.#endpoints = { ...GOOGLE_ENDPOINTS, ...options.google };
    this.#pollMs = options.pollMs ?? POLL_MS;
    this.sorter = new MailSorter(core, store, (run, verdict) => this.#sorted(run, verdict));
  }

  get #records() { return this.#store.records; }

  #google(): Promise<Google> { return import('./google.ts'); }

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
    return this.#records.create('mailbox', { agentId: agent.id, provider: 'google', address: null, status: 'waiting', hasClient: false, connectedAt: null });
  }

  #update(mailbox: AgentMailbox, change: Partial<Pick<AgentMailbox, 'address' | 'status' | 'hasClient' | 'connectedAt' | 'setAside'>>): AgentMailbox {
    const current = this.#records.get('mailbox', mailbox.id);
    const { id: _id, revision, createdAt: _created, updatedAt: _updated, ...draft } = current;
    return this.#records.update('mailbox', current.id, revision, { ...draft, ...change });
  }

  #triggersOf(mailboxId: string, enabledOnly = true): AgentTrigger[] {
    return this.#records.list('trigger').filter(trigger => trigger.source.kind === 'mail' && trigger.source.mailboxId === mailboxId && (!enabledOnly || trigger.enabled));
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
    const client: AgentMailPlan['client'] = mailbox.hasClient || this.#clientToAdopt(mailbox.id) !== null ? 'existing' : 'create';
    const plan: AgentMailPlan = { provider: 'google', client, mailboxId: mailbox.id, scope: GOOGLE_MAIL_SCOPE, trigger: triage === undefined ? trigger : { ...trigger, triage }, ...(sorter === null ? {} : { triageName: sorter.name }), ...(mailbox.status === 'connected' && mailbox.address !== null ? { address: mailbox.address } : {}) };
    const asked = this.#store.decisions.ask(thread, {
      text: AGENT_MAIL_PLAN_TEXT,
      decision: mailPlanLines(plan),
    }, plan);
    return { questionId: asked.questionId, mailbox: this.#records.get('mailbox', mailbox.id), client };
  }

  /** Another mailbox's client the owner already gave Boite: Google's Personal mode client serves its creator's accounts. */
  #clientToAdopt(except: string): MailSecret | null {
    for (const [id, secret] of [...this.#secrets.entries()].reverse()) if (id !== except) return { clientId: secret.clientId, clientSecret: secret.clientSecret };
    return null;
  }

  /** `agents.mail.client`: a mochi's downloaded client file, read here and deleted; or the owner's pasted client. */
  async client(params: RpcParams<'agents.mail.client'>): Promise<RpcResult<'agents.mail.client'>> {
    const google = await this.#google();
    let mailbox = this.#mailbox(params.mailboxId);
    let client: GoogleClient;
    if (params.threadId !== undefined) {
      const { agent, thread } = this.#ownMochi(params.threadId, 'agents.mail.client');
      mailbox = this.#ownMailbox(agent, mailbox.id);
      if (params.client !== undefined) throw refused('client: a mochi never handles a client secret; name the file its browser downloaded with downloadId', { field: 'client' });
      const go = this.#store.decisions.mailGo(agent.id, mailbox.id, MAIL_PLAN_GO_MS);
      if (go === null || go.mail?.client !== 'create' || go.mailSpent?.includes('client')) {
        throw refused('agents.mail.client: a mochi hands over a client file once, after the user answered Go on a plan card that creates the client (boite mochi mail plan)', { field: 'mailboxId' });
      }
      const downloadId = text(params.downloadId, 'downloadId', 200);
      const bytes = this.#core.browser.takeDownload(thread.id, downloadId, CLIENT_FILE_MAX);
      try { client = google.googleClientFile(bytes); }
      catch (error) { throw refused(`downloadId: ${messageOf(error)}; the download was deleted`, { field: 'downloadId' }); }
      finally { bytes.fill(0); }
      return { mailbox: this.#keepClient(mailbox, client, google, () => this.#store.decisions.spendMail(agent.id, go.id, 'client')) };
    }
    if (params.client === undefined) throw invalidParams('client: expected { clientId, clientSecret }');
    try { client = google.checkGoogleClient(params.client.clientId, params.client.clientSecret); }
    catch (error) { throw invalidParams(messageOf(error)); }
    return { mailbox: this.#keepClient(mailbox, client, google) };
  }

  /** A client kept for the mailbox: a connection made with another client ends, as Google ties its tokens to the client. */
  #keepClient(mailbox: AgentMailbox, client: GoogleClient, google: Google, spend?: () => void): AgentMailbox {
    const previous = this.#secrets.get(mailbox.id);
    const same = previous?.clientId === client.clientId && previous.clientSecret === client.clientSecret;
    const kept = this.#records.transaction(() => {
      spend?.();
      return this.#update(mailbox, same ? { hasClient: true } : { hasClient: true, status: mailbox.status === 'connected' ? 'waiting' : mailbox.status });
    });
    if (!same) {
      this.#secrets.set(mailbox.id, same ? previous : { clientId: client.clientId, clientSecret: client.clientSecret });
      if (previous?.refreshToken) void google.googleRevoke(this.#endpoints, previous, previous.refreshToken);
    }
    this.#mask(mailbox.id);
    this.#core.workforce.changed();
    return kept;
  }

  /** `agents.mail.access`: the access card, after a Go on the plan, or to connect again a mailbox that was connected. */
  access(params: RpcParams<'agents.mail.access'>): RpcResult<'agents.mail.access'> {
    const { agent, thread } = this.#ownMochi(params.threadId, 'agents.mail.access');
    const mailbox = this.#ownMailbox(agent, params.mailboxId);
    if (mailbox.status === 'connected') throw refused(`mailbox ${mailbox.id} is connected (${mailbox.address ?? 'no address'}); there is nothing to ask`, { field: 'mailboxId' });
    const go = this.#store.decisions.mailGo(agent.id, mailbox.id, MAIL_PLAN_GO_MS);
    const known = mailbox.connectedAt !== null || this.#triggersOf(mailbox.id, false).length > 0;
    if (go === null && !known) {
      throw refused('agents.mail.access: ask for access after the user answered Go on your plan card (boite mochi mail plan), or to connect again a mailbox that was connected', { field: 'mailboxId' });
    }
    if (this.#secrets.get(mailbox.id) === undefined) {
      const adopted = go?.mail?.client === 'existing' ? this.#clientToAdopt(mailbox.id) : null;
      if (adopted === null) throw refused(`mailbox ${mailbox.id} has no OAuth client yet: create it in Google's console and hand the downloaded file over with boite mochi mail client ${mailbox.id} <download-id>`, { field: 'mailboxId' });
      this.#secrets.set(mailbox.id, adopted);
      this.#mask(mailbox.id);
      this.#update(mailbox, { hasClient: true });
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
    return asked;
  }

  // -- the owner's sign-in --------------------------------------------------------

  /** `agents.mail.connect`, the owner's: a sign-in on Google's page, opened by the app in the user's browser. */
  async connect(params: RpcParams<'agents.mail.connect'>): Promise<RpcResult<'agents.mail.connect'>> {
    if (this.#shutdown.signal.aborted) throw refused('the core is shutting down');
    const google = await this.#google();
    let given: GoogleClient | null = null;
    if (params.client !== undefined) {
      try { given = google.checkGoogleClient(params.client.clientId, params.client.clientSecret); }
      catch (error) { throw invalidParams(messageOf(error)); }
    }
    let mailbox: AgentMailbox;
    if (params.mailboxId !== undefined) mailbox = this.#mailbox(params.mailboxId);
    else {
      const agent = this.#records.get('profile', text(params.agentId, 'agentId', 160));
      const existing = this.list(agent.id).find(entry => entry.status !== 'connected');
      if (existing === undefined && given === null && this.#clientToAdopt('') === null) {
        throw refused('client: Boite holds no Google client yet; paste the client ID and secret of your Desktop client', { field: 'client' });
      }
      mailbox = existing ?? this.#create(agent);
    }
    if (given !== null) mailbox = this.#keepClient(mailbox, given, google);
    let secret = this.#secrets.get(mailbox.id);
    if (secret === undefined) {
      const adopted = this.#clientToAdopt(mailbox.id);
      if (adopted === null) throw refused('client: this mailbox has no Google client yet; paste the client ID and secret of your Desktop client', { field: 'client', mailboxId: mailbox.id });
      this.#secrets.set(mailbox.id, secret = adopted);
      this.#mask(mailbox.id);
      mailbox = this.#update(mailbox, { hasClient: true });
    }
    this.#endSignIn(mailbox.id);
    const { listenForCallback } = await import('../../mcp/oauth-callback.ts');
    const id = mailbox.id;
    const listener = listenForCallback(undefined, url => this.#complete(id, url));
    const sign = google.googleSignIn(this.#endpoints, secret, listener.redirectUri);
    const timer = setTimeout(() => this.#endSignIn(id), SIGN_IN_TIMEOUT_MS);
    timer.unref?.();
    this.#signIns.set(id, { listener, sign, timer, abort: new AbortController() });
    return { mailbox, url: sign.url };
  }

  async #complete(id: string, url: URL): Promise<CallbackOutcome> {
    const pending = this.#signIns.get(id);
    if (pending === undefined) return 'stray';
    try {
      // A sign-in opened before the policy turned Mail triggers off exchanges no code.
      if (this.#core.policy.mailTriggersOff()) throw new MailboxLost('the machine policy turns Mail triggers off (key mailTriggers)');
      const google = await this.#google();
      const secret = this.#secrets.get(id);
      if (secret === undefined) throw new Error('the mailbox lost its client');
      const signal = AbortSignal.any([pending.abort.signal, this.#shutdown.signal]);
      const tokens = await google.googleTokens(this.#endpoints, secret, pending.sign, url, pending.listener.redirectUri, signal);
      const profile = await google.gmailProfile(this.#endpoints, tokens.accessToken, signal);
      const current = this.#records.find('mailbox', id);
      if (current === null) {
        void google.googleRevoke(this.#endpoints, secret, tokens.refreshToken);
        return 'failed';
      }
      if (secret.refreshToken !== undefined && secret.refreshToken !== tokens.refreshToken) void google.googleRevoke(this.#endpoints, secret, secret.refreshToken);
      this.#secrets.set(id, { clientId: secret.clientId, clientSecret: secret.clientSecret, refreshToken: tokens.refreshToken, accessToken: tokens.accessToken, expiresAt: tokens.expiresAt ?? Date.now() + 3_600_000 });
      this.#mask(id);
      const now = Date.now();
      this.#records.transaction(() => {
        this.#update(current, { status: 'connected', address: profile.address, connectedAt: now, hasClient: true });
        // Mails that came before the connection are not delivered: reading starts here.
        const state = this.#state(id);
        this.#saveState(id, { ...state, historyId: profile.historyId, checkedAt: now, idleSince: null });
      });
      this.#retry.delete(id);
      this.#core.threads.cards.settle(request => request.mailAccess?.mailboxId === id ? { optionIds: ['connected'], value: profile.address } : null, 'the sign-in');
      this.#core.workforce.changed();
      this.#core.logs.info('Mailbox connected', { source: 'agents', event: 'mail.connected', data: { mailboxId: id, provider: current.provider } });
      return 'connected';
    } catch (error) {
      this.#core.log('warn', `mailbox ${id}: the sign-in did not complete: ${this.#safe(error)}`);
      return 'failed';
    } finally {
      this.#endSignIn(id);
    }
  }

  /** An error's message when it is one of ours, which quote no value; its name otherwise. */
  #safe(error: unknown): string {
    if (error instanceof Error && (error.constructor.name === 'OAuthError' || error.constructor.name === 'GmailError' || error instanceof MailboxLost)) return error.message;
    return error instanceof Error ? error.name : 'error';
  }

  #endSignIn(id: string): void {
    const pending = this.#signIns.get(id);
    if (pending === undefined) return;
    this.#signIns.delete(id);
    clearTimeout(pending.timer);
    pending.abort.abort();
    pending.listener.close();
  }

  /** `agents.mail.disconnect`: Google revokes the access, Boite forgets the tokens and keeps the client. */
  async disconnect(params: RpcParams<'agents.mail.disconnect'>): Promise<RpcResult<'agents.mail.disconnect'>> {
    let mailbox = this.#mailbox(params.mailboxId);
    if (params.threadId !== undefined) mailbox = this.#ownMailbox(this.#ownMochi(params.threadId, 'agents.mail.disconnect').agent, mailbox.id);
    this.#endSignIn(mailbox.id);
    const secret = this.#secrets.get(mailbox.id);
    if (secret !== undefined) this.#secrets.set(mailbox.id, { clientId: secret.clientId, clientSecret: secret.clientSecret });
    const kept = this.#records.transaction(() => {
      this.#core.journal.deleteSetting(STATE_KEY + mailbox.id);
      return this.#update(mailbox, { status: 'waiting' });
    });
    this.#forgetCache(mailbox.id);
    this.#core.workforce.changed();
    if (secret?.refreshToken !== undefined && !this.#core.policy.mailTriggersOff()) {
      const google = await this.#google();
      await google.googleRevoke(this.#endpoints, secret, secret.refreshToken);
    }
    return { mailbox: kept };
  }

  /** A mochi that leaves this machine or is reset: its mailboxes go, their access revoked. */
  removeForAgent(agentId: string): void {
    for (const mailbox of this.list(agentId)) {
      this.#endSignIn(mailbox.id);
      const secret = this.#secrets.get(mailbox.id);
      this.#records.remove('mailbox', mailbox.id);
      this.#core.journal.deleteSetting(STATE_KEY + mailbox.id);
      this.#forgetCache(mailbox.id);
      this.#core.bus.whenCommitted(() => {
        try { this.#secrets.set(mailbox.id, undefined); }
        catch (error) { this.#core.log('warn', messageOf(error)); }
        this.#core.secrets.masks.removeScope(MASK_SCOPE + mailbox.id);
        if (secret?.refreshToken !== undefined && !this.#core.policy.mailTriggersOff()) {
          const token = secret.refreshToken;
          void this.#google().then(google => google.googleRevoke(this.#endpoints, secret, token)).catch(() => undefined);
        }
      });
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

  /**
   * A trigger saved or removed, in its transaction: a queue it no longer reads
   * goes, and a mailbox no enabled trigger read starts again from now.
   */
  triggerChanged(triggerId: string, trigger: AgentTrigger | null, previous: AgentTrigger | null): void {
    const reads = (entry: AgentTrigger | null): string | null => entry?.enabled && entry.source.kind === 'mail' ? entry.source.mailboxId : null;
    const now = reads(trigger), before = reads(previous);
    for (const mailbox of this.#records.list('mailbox')) {
      const state = this.#state(mailbox.id);
      const others = this.#triggersOf(mailbox.id).some(other => other.id !== triggerId);
      let changed = false;
      if (now !== mailbox.id && state.queues[triggerId] !== undefined) { delete state.queues[triggerId]; changed = true; }
      // Marks of a sort the trigger no longer runs here go; a sort still running ends unheard (`#sorted`).
      const sorts = now === mailbox.id && trigger?.source.kind === 'mail' && trigger.source.triage !== undefined;
      if (!sorts && state.sorted[triggerId] !== undefined) { delete state.sorted[triggerId]; changed = true; }
      const aside = mailbox.setAside ?? [];
      if (now !== mailbox.id && aside.some(entry => entry.triggerId === triggerId)) this.#update(mailbox, { setAside: aside.filter(entry => entry.triggerId !== triggerId) });
      if (before === mailbox.id && now !== mailbox.id && !others) { state.idleSince = Date.now(); changed = true; }
      // Mails that came while no trigger read the mailbox are not delivered: reading starts again here.
      if (now === mailbox.id && before !== mailbox.id && !others && state.idleSince !== null) {
        state.historyId = null;
        state.idleSince = null;
        changed = true;
      }
      if (changed) this.#saveState(mailbox.id, state);
    }
    if (now !== null) this.#core.bus.whenCommitted(() => this.#schedule(0));
  }

  /** The mails of a trigger's queue a wake may quote now: with a sort, those it let through. */
  queued(triggerId: string, mailboxId: string): ReadonlySet<string> {
    const state = this.#state(mailboxId);
    const queue = state.queues[triggerId] ?? [];
    const trigger = this.#records.find('trigger', triggerId);
    if (trigger?.source.kind !== 'mail' || trigger.source.triage === undefined) return new Set(queue);
    const marks = state.sorted[triggerId] ?? {};
    return new Set(queue.filter(id => marks[id] === WAKE));
  }

  /** What Tester sends: a sample, nothing read from the mailbox. */
  sample(): AgentMailItem { return mailSample(new Date().toISOString()); }

  /**
   * The turn that quotes these mails was admitted: they leave the trigger's
   * queue and leave a receipt, in the same commit. Runs inside it.
   */
  delivered(triggerId: string, mailboxId: string, ids: readonly string[]): () => void {
    const state = this.#state(mailboxId);
    const queue = state.queues[triggerId];
    const marks = state.sorted[triggerId];
    if (queue !== undefined || marks !== undefined) {
      if (queue !== undefined) state.queues[triggerId] = queue.filter(id => !ids.includes(id));
      if (state.queues[triggerId]?.length === 0) delete state.queues[triggerId];
      if (marks !== undefined) for (const id of ids) delete marks[id];
      this.#saveState(mailboxId, state);
    }
    const now = Date.now();
    const insert = this.#core.journal.db.query('INSERT OR IGNORE INTO agent_requests (actor, request_id, fingerprint, result, created_at) VALUES (?, ?, ?, ?, ?)');
    for (const id of ids) insert.run(DELIVERED, receipt(triggerId, id), '', 'null', now);
    return () => undefined;
  }

  #wasDelivered(triggerId: string, id: string): boolean {
    return this.#core.journal.db.query('SELECT 1 FROM agent_requests WHERE actor = ? AND request_id = ?').get(DELIVERED, receipt(triggerId, id)) !== null;
  }

  // -- reading ---------------------------------------------------------------------

  start(): void {
    this.#started = true;
    const ids = new Set(this.#records.list('mailbox').map(mailbox => mailbox.id));
    try {
      this.#secrets.prune(ids);
      for (const id of this.#secrets.entries().keys()) this.#mask(id);
    } catch (error) { this.#core.log('warn', messageOf(error)); }
    // A sort the core was running when it stopped cannot finish: its child is archived and, in doubt, the mail wakes the mochi.
    for (const mailbox of this.#records.list('mailbox')) {
      const state = this.#state(mailbox.id);
      let changed = false;
      for (const marks of Object.values(state.sorted)) {
        for (const [id, mark] of Object.entries(marks)) {
          if (mark === WAKE) continue;
          archivePass(this.#core, mark);
          marks[id] = WAKE;
          changed = true;
        }
      }
      if (changed) this.#saveState(mailbox.id, state);
    }
    this.#schedule(0);
  }

  close(): void {
    this.#shutdown.abort();
    this.sorter.close();
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    for (const id of [...this.#signIns.keys()]) this.#endSignIn(id);
    this.#cache.clear();
  }

  #schedule(delayMs = this.#pollMs): void {
    if (!this.#started || this.#shutdown.signal.aborted || this.#polling !== null) return;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = setTimeout(() => { this.#timer = null; void this.pollNow(); }, delayMs);
    this.#timer.unref?.();
  }

  /** One pass over every mailbox an enabled Mail trigger of an active mochi reads; tests await it. */
  pollNow(): Promise<void> {
    if (this.#polling !== null) return this.#polling;
    this.#polling = this.#poll().catch(error => this.#core.log('warn', `mail check failed: ${this.#safe(error)}`)).finally(() => {
      this.#polling = null;
      this.#schedule();
    });
    return this.#polling;
  }

  async #poll(): Promise<void> {
    // The admin policy's `mailTriggers: false`: nothing goes to the provider; the mails wait in the mailbox for the policy to lift.
    this.sorter.sweep();
    if (this.#core.policy.mailTriggersOff()) return;
    for (const mailbox of this.#records.list('mailbox')) {
      if (this.#shutdown.signal.aborted || this.#core.stopping) return;
      if (mailbox.status !== 'connected') continue;
      const triggers = this.#triggersOf(mailbox.id).filter(trigger => this.#records.find('profile', trigger.agentId)?.status === 'active');
      if (triggers.length === 0) continue;
      const retry = this.#retry.get(mailbox.id);
      if (retry !== undefined && retry.at > Date.now()) continue;
      try {
        await this.#check(mailbox, triggers);
        this.#retry.delete(mailbox.id);
      } catch (error) {
        if (error instanceof MailboxLost || this.#shutdown.signal.aborted) continue;
        const delayMs = Math.min(RETRY_MAX_MS, retry ? retry.delayMs * 2 : this.#pollMs * 2);
        this.#retry.set(mailbox.id, { at: Date.now() + delayMs, delayMs });
        if (retry === undefined) this.#core.log('warn', `mailbox ${mailbox.id}: could not read it, trying again: ${this.#safe(error)}`);
      }
    }
  }

  async #check(mailbox: AgentMailbox, triggers: AgentTrigger[]): Promise<void> {
    const google = await this.#google();
    const signal = this.#shutdown.signal;
    let token = await this.#accessToken(mailbox, google);
    // An access token Google refuses is renewed once; refused again, the access is lost.
    const call = async <T>(run: (token: string) => Promise<T>): Promise<T> => {
      try { return await run(token); }
      catch (error) {
        if (!(error instanceof google.GmailError)) throw error;
        if (error.kind === 'refused') throw this.#lost(mailbox, 'Google refused to read it (HTTP 403): the Gmail API may be off in the Google Cloud project, or the access lacks the read scope');
        if (error.kind !== 'auth') throw error;
        token = await this.#accessToken(mailbox, google, true);
        try { return await run(token); }
        catch (again) {
          if (again instanceof google.GmailError && (again.kind === 'auth' || again.kind === 'refused')) throw this.#lost(mailbox, 'Google refused the saved access');
          throw again;
        }
      }
    };
    const profile = await call(access => google.gmailProfile(this.#endpoints, access, signal));
    const state = this.#state(mailbox.id);
    if (state.historyId === null) {
      this.#saveState(mailbox.id, { ...state, historyId: profile.historyId, checkedAt: Date.now() });
      return;
    }
    if (profile.historyId !== state.historyId) {
      const read = await call(access => google.gmailHistory(this.#endpoints, access, state.historyId!, signal));
      // Google keeps a mailbox's history about a week: past it, the mails since the last check are listed instead.
      const added = read?.added ?? await call(access => google.gmailSince(this.#endpoints, access, state.checkedAt ?? mailbox.connectedAt ?? Date.now(), signal));
      const ids = [...new Set(added.filter(entry => !google.neverDelivered(entry.labelIds)).map(entry => entry.id))];
      const historyId = read?.historyId ?? profile.historyId;
      this.#records.transaction(() => {
        const fresh = this.#state(mailbox.id);
        for (const trigger of this.#triggersOf(mailbox.id)) {
          const queue = fresh.queues[trigger.id] ?? [];
          for (const id of ids) if (!queue.includes(id) && !this.#wasDelivered(trigger.id, id)) queue.push(id);
          if (queue.length > 0) fresh.queues[trigger.id] = queue.slice(-QUEUE_MAX);
        }
        this.#saveState(mailbox.id, { ...fresh, historyId, checkedAt: Date.now() });
      });
    }
    await this.#offer(mailbox, triggers, google, call);
  }

  /**
   * Each trigger's queue, read and filtered, handed to the trigger: it fires,
   * groups or waits as any trigger does. With a sort, a mail goes only once
   * its sort let it through; what holds the mochi's wakes (a pause, its
   * budget, a move) holds its sorts, and its mails wait unsorted.
   */
  async #offer(mailbox: AgentMailbox, triggers: AgentTrigger[], google: Google, call: <T>(run: (token: string) => Promise<T>) => Promise<T>): Promise<void> {
    const address = this.#records.find('mailbox', mailbox.id)?.address ?? mailbox.address ?? '';
    for (const trigger of triggers) {
      if (trigger.source.kind !== 'mail') continue;
      const { filter, triage } = trigger.source;
      const agent = this.#records.find('profile', trigger.agentId);
      if (agent === null) continue;
      const held = triage === undefined ? null : this.#core.agentRuntime.passHeld(agent, `the mail sort of "${trigger.name}"`);
      let room = SORTS_AT_ONCE - this.sorter.running(trigger.id);
      const queue = this.#state(mailbox.id).queues[trigger.id] ?? [];
      const items: AgentMailItem[] = [];
      const dropped: string[] = [];
      let read = 0;
      for (const id of queue) {
        if (items.length >= AGENT_MAIL_PER_WAKE) break;
        read += 1;
        const mail = await this.#mail(mailbox.id, id, address, google, call);
        if (mail === null || google.neverDelivered(mail.labelIds) || (filter === 'no-bulk' && mail.bulk)) { dropped.push(id); continue; }
        if (triage === undefined) { items.push(mail.item); continue; }
        const mark = this.#state(mailbox.id).sorted[trigger.id]?.[id];
        if (mark === WAKE) items.push(mail.item);
        else if (mark === undefined && held === null && room > 0) {
          room -= 1;
          if (this.#sort(agent, trigger, mailbox.id, mail.item, triage) === WAKE) items.push(mail.item);
        }
      }
      if (dropped.length > 0) {
        const state = this.#state(mailbox.id);
        const kept = (state.queues[trigger.id] ?? []).filter(id => !dropped.includes(id));
        if (kept.length) state.queues[trigger.id] = kept;
        else delete state.queues[trigger.id];
        const marks = state.sorted[trigger.id];
        if (marks !== undefined) for (const id of dropped) delete marks[id];
        this.#saveState(mailbox.id, state);
      }
      if (items.length === 0) continue;
      const current = this.#records.find('trigger', trigger.id);
      if (current?.enabled && current.source.kind === 'mail' && current.source.mailboxId === mailbox.id) {
        this.#store.triggers.mailArrived(current, items, queue.length - read);
      }
    }
  }

  /** Starts a mail's sort and marks it; one that cannot start marks the mail to wake the mochi, as in doubt. */
  #sort(agent: AgentProfile, trigger: AgentTrigger, mailboxId: string, mail: AgentMailItem, triage: AgentMailTriage): string {
    const mark = (value: string) => {
      const state = this.#state(mailboxId);
      (state.sorted[trigger.id] ??= {})[mail.id] = value;
      this.#saveState(mailboxId, state);
    };
    try {
      return this.sorter.start(agent, trigger, mailboxId, mail, triage, mark);
    } catch (error) {
      this.#core.log('warn', `mail sort for trigger ${trigger.id} could not start, the mail wakes the mochi: ${messageOf(error)}`);
      mark(WAKE);
      return WAKE;
    }
  }

  /**
   * A sort ended. A mail it lets through, or that it could not judge, waits
   * for the trigger's next wake; one it sets aside leaves the queue with a
   * receipt, shows on the trigger, and the mochi hears of it at its next wake
   * without being woken for it.
   */
  #sorted(run: SortRun, verdict: MailVerdict): void {
    const state = this.#state(run.mailboxId);
    const marks = state.sorted[run.triggerId];
    const trigger = this.#records.find('trigger', run.triggerId);
    // Delivered, gone from the queue, or the trigger no longer sorts: nothing to decide.
    if (marks?.[run.mailId] === undefined || marks[run.mailId] === WAKE || trigger?.source.kind !== 'mail' || trigger.source.triage === undefined) return;
    if (verdict.wake) {
      marks[run.mailId] = WAKE;
      this.#saveState(run.mailboxId, state);
      this.#schedule(0);
      return;
    }
    const entry: AgentMailSetAside = { triggerId: run.triggerId, id: run.mailId, ...run.mail, reason: verdict.reason, at: Date.now() };
    this.#records.transaction(() => {
      delete marks[run.mailId];
      const queue = (state.queues[run.triggerId] ?? []).filter(id => id !== run.mailId);
      if (queue.length) state.queues[run.triggerId] = queue;
      else delete state.queues[run.triggerId];
      this.#saveState(run.mailboxId, state);
      this.#core.journal.db.query('INSERT OR IGNORE INTO agent_requests (actor, request_id, fingerprint, result, created_at) VALUES (?, ?, ?, ?, ?)').run(DELIVERED, receipt(run.triggerId, run.mailId), '', 'null', entry.at);
      const mailbox = this.#records.find('mailbox', run.mailboxId);
      if (mailbox !== null) {
        const aside = [...(mailbox.setAside ?? []), entry];
        const mine = aside.filter(item => item.triggerId === run.triggerId);
        const over = new Set(mine.slice(0, Math.max(0, mine.length - AGENT_MAIL_SET_ASIDE_KEPT)));
        this.#update(mailbox, { setAside: aside.filter(item => !over.has(item)) });
      }
    });
    this.#core.workforce.changed();
    this.#core.agentRuntime.fact(run.agentId, {
      key: `mail-set-aside:${run.triggerId}:${run.mailId}`,
      quiet: true,
      urgent: false,
      threadIds: [],
      text: `Your Mail trigger "${trigger.name}" (${trigger.id}) set a mail aside: its sort judged it gave you nothing to do, so it did not wake you. The mail, as data: ${JSON.stringify({ from: entry.from, subject: entry.subject, date: entry.date, sort: entry.reason })}. It stays in the mailbox and on the trigger's card.`,
    });
  }

  async #mail(mailboxId: string, id: string, address: string, google: Google, call: <T>(run: (token: string) => Promise<T>) => Promise<T>): Promise<GmailMail | null> {
    const key = `${mailboxId}:${id}`;
    if (this.#cache.has(key)) return this.#cache.get(key)!;
    let mail: GmailMail | null;
    try { mail = await call(access => google.gmailMessage(this.#endpoints, access, id, address, this.#shutdown.signal)); }
    catch (error) {
      if (error instanceof google.GmailError && error.kind === 'gone') mail = null;
      else throw error;
    }
    if (this.#cache.size >= CACHE_MAX) this.#cache.delete(this.#cache.keys().next().value!);
    this.#cache.set(key, mail);
    return mail;
  }

  #forgetCache(mailboxId: string): void {
    for (const key of [...this.#cache.keys()]) if (key.startsWith(`${mailboxId}:`)) this.#cache.delete(key);
  }

  async #accessToken(mailbox: AgentMailbox, google: Google, force = false): Promise<string> {
    const secret = this.#secrets.get(mailbox.id);
    if (secret?.refreshToken === undefined) throw this.#lost(mailbox, 'Boite holds no access for it');
    if (!force && secret.accessToken !== undefined && (secret.expiresAt ?? 0) - RENEW_BEFORE_MS > Date.now()) return secret.accessToken;
    let tokens;
    try { tokens = await google.googleRefresh(this.#endpoints, secret, secret.refreshToken, this.#shutdown.signal); }
    catch (error) {
      if (error instanceof google.OAuthError && ['invalid_grant', 'invalid_client', 'unauthorized_client'].includes(error.code ?? '')) {
        throw this.#lost(mailbox, error.code === 'invalid_grant' ? 'Google refused the saved access: it was revoked or it expired' : 'Google no longer knows its OAuth client');
      }
      throw error;
    }
    const fresh = this.#secrets.get(mailbox.id);
    if (fresh?.refreshToken !== secret.refreshToken) throw new MailboxLost('the mailbox changed while it was read');
    this.#secrets.set(mailbox.id, { ...fresh, accessToken: tokens.accessToken, expiresAt: tokens.expiresAt ?? Date.now() + 3_600_000, ...(tokens.refreshToken ? { refreshToken: tokens.refreshToken } : {}) });
    this.#mask(mailbox.id);
    return tokens.accessToken;
  }

  /** The access is gone: the mailbox says so on its triggers' cards, and its mochi hears it once. */
  #lost(mailbox: AgentMailbox, why: string): MailboxLost {
    const current = this.#records.find('mailbox', mailbox.id);
    if (current !== null && current.status === 'connected') {
      const secret = this.#secrets.get(current.id);
      if (secret !== undefined) this.#secrets.set(current.id, { clientId: secret.clientId, clientSecret: secret.clientSecret });
      this.#update(current, { status: 'lost' });
      this.#core.workforce.changed();
      this.#core.log('warn', `mailbox ${current.id}: connection lost: ${why}`);
      this.#core.agentRuntime.fact(current.agentId, {
        key: `mail-lost:${current.id}:${current.connectedAt ?? 0}`,
        // Its Mail triggers stop: it hears it at once, once, rather than with a routine it may not have.
        urgent: true,
        threadIds: [],
        text: `Your mailbox ${current.address ?? current.id} (${current.id}) lost its connection: ${why}. Its Mail triggers wait. The user connects it again with Reconnect on the trigger in your settings; you may offer the card with boite mochi mail connect ${current.id}.`,
      });
    }
    return new MailboxLost(why);
  }

  #state(id: string): MailState {
    const raw = this.#core.journal.getSetting(STATE_KEY + id) as Partial<MailState> | undefined;
    const sorted: Record<string, Record<string, string>> = {};
    if (raw?.sorted && typeof raw.sorted === 'object') {
      for (const [trigger, marks] of Object.entries(raw.sorted)) {
        if (!marks || typeof marks !== 'object') continue;
        sorted[trigger] = Object.fromEntries(Object.entries(marks).filter((entry): entry is [string, string] => typeof entry[1] === 'string'));
      }
    }
    const queues: Record<string, string[]> = {};
    if (raw?.queues && typeof raw.queues === 'object') {
      for (const [trigger, ids] of Object.entries(raw.queues)) if (Array.isArray(ids)) queues[trigger] = ids.filter((entry): entry is string => typeof entry === 'string');
    }
    return {
      historyId: typeof raw?.historyId === 'string' ? raw.historyId : null,
      checkedAt: typeof raw?.checkedAt === 'number' ? raw.checkedAt : null,
      idleSince: typeof raw?.idleSince === 'number' ? raw.idleSince : null,
      queues,
      sorted,
    };
  }

  #saveState(id: string, state: MailState): void { this.#core.journal.setSetting(STATE_KEY + id, state); }

  /** Logs, terminals and transcripts mask this mailbox's client and tokens, until the process exits. */
  #mask(id: string): void {
    const secret = this.#secrets.get(id);
    if (secret === undefined) return;
    for (const value of [secret.clientId, secret.clientSecret, secret.refreshToken, secret.accessToken]) {
      if (value === undefined) continue;
      const bytes = encoder.encode(value);
      this.#core.secrets.masks.add(MASK_SCOPE + id, createHash('sha256').update(bytes).digest('hex'), MASK_NAME, bytes);
      bytes.fill(0);
    }
  }
}

function sameTriage(a: AgentMailTriage | undefined, b: AgentMailTriage | undefined): boolean {
  return a === undefined || b === undefined ? a === b : a.providerId === b.providerId && a.accountId === b.accountId && a.model === b.model;
}

function receipt(triggerId: string, id: string): string {
  return createHash('sha256').update(`${triggerId}:${id}`).digest('hex');
}
