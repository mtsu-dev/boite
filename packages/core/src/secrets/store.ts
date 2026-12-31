/**
 * Secrets an agent asks for on a card and then uses by ref. The value goes
 * from the card to temporary process memory and from there to the file or the
 * command the agent names; it never enters the journal, an event, a log or
 * an error. See docs/internals/secrets.md for what is and is not promised.
 */
import {
  parseSecretRef, SECRET_ASK_MAX_TIMEOUT_MINUTES, SECRET_ASK_TIMEOUT_MINUTES, SECRET_HOUR_TTL_MS, SECRET_LIFETIMES, SECRET_MAX_BYTES,
  SECRET_PASTE_BATCH_LIMIT, SECRET_PASTE_PENDING_LIMIT, PASTE_UNAVAILABLE, trackQueuedPastes,
  SECRET_NAME_PATTERN, SECRET_TRANSIT_TTL_MS, pasteBelongsTo, pastedRefs, type StagedPaste,
} from '@boite/contracts';
import type {
  ComposerRecord, Message, MessagePart, ProjectId, RequestId, RpcEvents, RpcMethods, SecretAskOutcome, SecretHeld, SecretKeyInfo, SecretLifetime, SecretRequest,
  SecretUseResult, ThreadId, TurnId,
} from '@boite/contracts';
import { join } from 'node:path';
import type { Core } from '../core.ts';
import { notFound, refused } from '../errors.ts';
import { newId } from '../ids.ts';
import type { SecretVault } from '../platform/types.ts';
import type { Connection } from '../router.ts';
import { markRunning } from '../threads/lifecycle.ts';
import { SecretIndex, type TransitEntry } from './index-file.ts';
import { maskDeep, SecretMasks } from './mask.ts';
import { checkSecretRecipient, execSecret, prepareSecretExec, SecretLauncherVersionRefusal, writeSecret, type SecretDelivery } from './use.ts';
import { assertContactTool } from '../contacts/letter-scopes.ts';

type AskParams = RpcMethods['secrets.ask']['params'];
type AskResult = RpcMethods['secrets.ask']['result'];
type AnswerParams = RpcMethods['secrets.answer']['params'];
type UseParams = RpcMethods['secrets.use']['params'];
type SecretPart = Extract<MessagePart, { type: 'secret_request' }>;

interface Pending {
  request: SecretRequest;
  messageId: string;
  partIndex: number;
  part: SecretPart;
  timer: ReturnType<typeof setTimeout>;
  /** The `ask` calls waiting on the card; when the last one's socket closes, nobody would get the ref, so the card closes. */
  waiters: number;
  done: Promise<AskResult>;
  resolve: (result: AskResult) => void;
}

const REQUEST_ID = /^[A-Za-z0-9_-]{8,64}$/;
const SETTLED_KEPT = 200;
const SWEEP_EVERY_MS = 60_000;
const encoder = new TextEncoder();

const threadScope = (threadId: string): string => `thread:${threadId}`;
/**
 * A value in memory and what the user allowed for it. `expiresAt` is Infinity
 * for `turn` and `conversation`, which end with their turn or conversation.
 * `inUse` counts the uses under way: the buffer is wiped after the last one.
 */
interface Transit extends TransitEntry {
  turnId: TurnId;
  requestId: RequestId;
  lifetime: SecretLifetime;
  uses: number;
  lastUsedAt: number | null;
  value: Uint8Array;
  inUse: number;
  /** A once ref refused by an old launcher retries only the same recipient. */
  recipient?: string;
}

/** Ends with the turn that asked: the single-use ref, and the one kept for that turn. */
const turnBound = (entry: Transit): boolean => entry.lifetime === 'once' || entry.lifetime === 'turn';

function deadline(lifetime: SecretLifetime, from: number): number {
  if (lifetime === 'once') return from + SECRET_TRANSIT_TTL_MS;
  if (lifetime === 'hour') return from + SECRET_HOUR_TTL_MS;
  return Infinity;
}

export class SecretStore {
  readonly masks = new SecretMasks();
  readonly index: SecretIndex;
  /** The clock of every expiry; tests cross the deadline without waiting. */
  now: () => number = () => Date.now();
  #vault: Promise<SecretVault> | null = null;
  readonly #transit = new Map<string, Transit>();
  readonly #pastes = new Map<string, StagedPaste & { value: Uint8Array }>();
  readonly #pending = new Map<string, Pending>();
  /** Answers already given, so a retried `ask` with the same request id gets the same card's outcome. */
  readonly #settled = new Map<string, { threadId: ThreadId; result: AskResult }>();
  #sweeper: ReturnType<typeof setTimeout> | null = null;
  #stopBus: (() => void) | null = null;

  constructor(private readonly core: Core, private readonly openVault: (dir: string) => Promise<SecretVault>) {
    this.index = new SecretIndex(join(core.dataDir, 'secrets'));
  }

  /** Legacy vault, opened only to erase entries from older releases. Never used for new values. */
  vault(): Promise<SecretVault> {
    this.#vault ??= this.openVault(this.index.dir).catch((error: unknown) => {
      this.#vault = null;
      throw error;
    });
    return this.#vault;
  }

  start(): void {
    // Cards and refs go only with a committed end: a rolled-back archive or removal keeps them.
    this.#stopBus = this.core.bus.onCommitted((name, payload) => this.#onEvent(name, payload));
    if (!this.index.exists()) return;
    setTimeout(() => {
      if (this.#stopBus === null) return;
      void this.sweep(true).catch(error => this.#warn('startup sweep failed', error)).finally(() => this.#arm());
    }, 0);
  }

  stop(): void {
    this.#stopBus?.();
    this.#stopBus = null;
    if (this.#sweeper !== null) clearTimeout(this.#sweeper);
    this.#sweeper = null;
    for (const entry of this.#transit.values()) if (entry.inUse === 0) entry.value.fill(0);
    this.#transit.clear();
    this.#discardPastes(() => true);
    if (this.core.journal.isClosed()) return;
    for (const pending of [...this.#pending.values()]) this.#settle(pending, 'cancelled', null, false);
  }

  /** Expire memory copies at their deadline; retry unavailable legacy cleanup once a minute. */
  #arm(): void {
    if (this.#sweeper !== null) clearTimeout(this.#sweeper);
    this.#sweeper = null;
    if (this.#stopBus === null) return;
    const legacy = this.index.exists() && this.index.data.version === 1;
    const deadlines = [...this.#transit.values()].map(entry => entry.expiresAt).filter(Number.isFinite);
    for (const paste of this.#pastes.values()) if (!paste.queuedIn) deadlines.push(paste.expiresAt);
    if (deadlines.length === 0 && !legacy) return;
    const next = deadlines.reduce((soonest, time) => Math.min(soonest, time), this.now() + SWEEP_EVERY_MS);
    this.#sweeper = setTimeout(() => {
      this.#sweeper = null;
      void this.sweep(false).catch(error => this.#warn('sweep failed', error)).finally(() => this.#arm());
    }, Math.max(next - this.now(), 1));
    this.#sweeper.unref?.();
  }

  /** Does a secret card hold this thread's turn? The thread then shows as waiting on the user. */
  waiting(threadId: ThreadId): boolean {
    for (const pending of this.#pending.values()) if (pending.request.threadId === threadId) return true;
    return false;
  }

  /** Open request metadata only: no vault access and no history page dependency. */
  pending(threadId?: ThreadId): SecretRequest[] {
    const now = this.now();
    const requests: SecretRequest[] = [];
    for (const pending of [...this.#pending.values()]) {
      const request = pending.request;
      if (threadId !== undefined && request.threadId !== threadId) continue;
      if (request.expiresAt <= now) this.#settle(pending, 'timed_out', null);
      else requests.push({ ...request });
    }
    return requests;
  }

  /**
   * A thread's text with every known secret's value replaced by `•••• (<NAME>)`,
   * whichever thread asked for it: a subagent, a fork or another thread of the
   * project that reads the file a `write` produced shows the value as plainly
   * as the asking thread would. The patterns are a few HMACs, so all of them run.
   */
  mask(_threadId: ThreadId, text: string): string {
    return this.masks.maskAll(text);
  }

  maskPart<T extends MessagePart>(_threadId: ThreadId, part: T): T {
    if (this.masks.empty || part.type === 'secret_request') return part;
    return maskDeep(part, text => this.masks.maskAll(text));
  }

  maskAll(text: string): string {
    return this.masks.maskAll(text);
  }

  // ---- Cards ----

  async ask(params: AskParams, connection?: Connection): Promise<AskResult> {
    const thread = this.core.threads.require(params.threadId);
    if (thread.archived) throw refused('cannot ask for a secret on an archived conversation', { threadId: thread.id, field: 'archived', expected: false });
    if (typeof params.name !== 'string' || !SECRET_NAME_PATTERN.test(params.name)) {
      throw refused('name: expected capitals, digits and _, starting with a letter, at most 64 characters', { field: 'name', expected: SECRET_NAME_PATTERN.source });
    }
    const reason = typeof params.reason === 'string' ? params.reason.trim() : '';
    if (reason.length === 0 || reason.length > 500) throw refused('reason: expected 1 to 500 characters', { field: 'reason', expected: '1..500 characters' });
    const placeholder = params.placeholder === undefined ? null : typeof params.placeholder === 'string' ? params.placeholder.trim().slice(0, 200) || null : null;
    const minutes = params.timeoutMinutes ?? SECRET_ASK_TIMEOUT_MINUTES;
    if (!Number.isInteger(minutes) || minutes < 1 || minutes > SECRET_ASK_MAX_TIMEOUT_MINUTES) {
      throw refused(`timeoutMinutes: expected 1 to ${SECRET_ASK_MAX_TIMEOUT_MINUTES}`, { field: 'timeoutMinutes', expected: `1..${SECRET_ASK_MAX_TIMEOUT_MINUTES}` });
    }
    if (params.requestId !== undefined && (typeof params.requestId !== 'string' || !REQUEST_ID.test(params.requestId))) {
      throw refused('requestId: expected 8 to 64 letters, digits, _ or -', { field: 'requestId', expected: REQUEST_ID.source });
    }
    if (params.replace !== undefined && params.replace !== false) throw refused('replace: project secrets are no longer supported', { field: 'replace', expected: false });
    const known = (): Promise<AskResult> | AskResult | undefined => {
      if (params.requestId === undefined) return undefined;
      const live = this.#pending.get(params.requestId);
      const settled = this.#settled.get(params.requestId);
      const owner = live?.request.threadId ?? settled?.threadId;
      if (owner !== undefined && owner !== thread.id) throw refused('requestId: already used by another conversation', { field: 'requestId', expected: 'a fresh id' });
      return live ? this.#wait(live, connection) : settled?.result;
    };
    const before = known();
    if (before !== undefined) return before;
    const storage = 'memory' as const;
    const turn = this.core.journal.runningTurn(thread.id);
    if (turn === null) throw refused('a secret card opens only while a turn runs', { threadId: thread.id });
    const createdAt = this.now();
    const request: SecretRequest = {
      id: params.requestId ?? newId('sreq_'), threadId: thread.id, turnId: turn.id, name: params.name, reason, placeholder,
      status: 'pending', ref: null, expiresAt: createdAt + minutes * 60_000, createdAt,
    };
    const part: SecretPart = { type: 'secret_request', requestId: request.id, name: request.name, reason, placeholder, status: 'pending', ref: null, expiresAt: request.expiresAt };
    const message: Message = { id: newId('msg_'), threadId: thread.id, turnId: turn.id, role: 'assistant', parts: [part], state: 'complete', createdAt: Date.now() };
    this.index.update(data => { data.cards.push({ requestId: request.id, threadId: thread.id, messageId: message.id, partIndex: 0 }); });
    this.core.journal.append({ type: 'message.started', threadId: thread.id, version: 1, payload: message }, () => this.core.journal.putMessage(message));
    this.core.bus.emit('message.started', message);
    this.core.bus.emit('message.completed', { threadId: thread.id, messageId: message.id, state: 'complete' });
    let resolve: (result: AskResult) => void = () => undefined;
    const done = new Promise<AskResult>(settle => { resolve = settle; });
    const timer = setTimeout(() => this.core.journal.unattended.run('secret card', () => { const live = this.#pending.get(request.id); if (live) this.#settle(live, 'timed_out', null); }), minutes * 60_000);
    const pending: Pending = { request, messageId: message.id, partIndex: 0, part, timer, waiters: 0, done, resolve };
    this.#pending.set(request.id, pending);
    markRunning(this.core, thread.id);
    this.core.bus.emit('secret.requested', request);
    this.core.logs.info(`Secret ${request.name} asked on a card`, {
      source: 'secrets', event: 'secret.requested', threadId: thread.id, turnId: turn.id, requestId: request.id, data: { name: request.name, timeoutMinutes: minutes, storage },
    });
    return this.#wait(pending, connection);
  }

  #wait(pending: Pending, connection: Connection | undefined): Promise<AskResult> {
    pending.waiters += 1;
    return new Promise<AskResult>((resolve, reject) => {
      const off = connection?.onClose?.(() => {
        pending.waiters -= 1;
        reject(refused('secrets.ask: the connection closed before the card was answered'));
        this.core.journal.unattended.run('secret card', () => { if (pending.waiters === 0 && !this.core.journal.isClosed()) this.#settle(pending, 'cancelled', null); });
      });
      void pending.done.then((result) => { off?.(); resolve(result); });
    });
  }

  /** Writes the card's outcome where it is drawn, tells every client and wakes the waiting `ask`. */
  #settle(pending: Pending, status: SecretAskOutcome, ref: string | null, touchStatus = true, kept?: { lifetime: SecretLifetime; expiresAt: number }): void {
    const { request } = pending;
    if (this.#pending.get(request.id) !== pending) return;
    const threadId = request.threadId;
    const part: SecretPart = { ...pending.part, status, ref, ...(kept ? { lifetime: kept.lifetime } : {}) };
    this.core.journal.append(
      { type: 'message.part', threadId, version: 1, payload: { messageId: pending.messageId, partIndex: pending.partIndex, part } },
      () => this.core.journal.setMessagePart(pending.messageId, pending.partIndex, part),
    );
    // Only once written: a write that fails leaves a card that can still be answered or expire.
    this.#pending.delete(request.id);
    clearTimeout(pending.timer);
    this.core.bus.emit('message.part', { threadId, messageId: pending.messageId, partIndex: pending.partIndex, part });
    this.index.update(data => { data.cards = data.cards.filter(card => card.requestId !== request.id); });
    this.core.bus.emit('secret.resolved', { requestId: request.id, threadId, status, ref, ...(kept ? { lifetime: kept.lifetime } : {}) });
    this.core.logs.info(`Secret ${request.name} card closed: ${status}`, { source: 'secrets', event: 'secret.resolved', threadId, turnId: request.turnId, requestId: request.id, data: { name: request.name, status } });
    if (touchStatus && this.core.journal.runningTurn(threadId)?.id === request.turnId) {
      markRunning(this.core, threadId);
    }
    const result: AskResult = {
      requestId: request.id, outcome: status, ref, storage: 'memory',
      ...(kept ? { lifetime: kept.lifetime, expiresAt: Number.isFinite(kept.expiresAt) ? kept.expiresAt : null } : {}),
    };
    this.#settled.set(request.id, { threadId, result });
    if (this.#settled.size > SETTLED_KEPT) this.#settled.delete(this.#settled.keys().next().value!);
    pending.resolve(result);
  }

  /**
   * The user's answer. The value is stored before the card says saved; a
   * decline stores nothing. A `plain` link carries no value (`carries`).
   */
  async answer(params: AnswerParams, carries: boolean): Promise<{ ok: true }> {
    const pending = this.#pending.get(params.requestId);
    if (pending === undefined || pending.request.threadId !== params.threadId) {
      throw notFound('this secret card was already answered or closed', { requestId: params.requestId, field: 'requestId', expected: 'an open card' });
    }
    if ('declined' in params && params.declined === true) {
      this.#settle(pending, 'declined', null);
      return { ok: true };
    }
    if (!carries) throw refused('secrets.answer: a value does not travel in plain outside a private network; answer from the PC or over HTTPS', { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' });
    const { request } = pending;
    if (this.core.journal.runningTurn(request.threadId)?.id !== request.turnId) {
      this.#settle(pending, 'cancelled', null, false);
      throw refused('the turn that asked for this secret has ended', { requestId: request.id });
    }
    if ('keep' in params && params.keep !== undefined && params.keep !== false) throw refused('keep: Secret Drop is temporary and cannot keep project secrets', { field: 'keep', expected: false });
    // A client older than lifetimes promised one use on its card.
    const lifetime = ('lifetime' in params ? params.lifetime : undefined) ?? 'once';
    if (!SECRET_LIFETIMES.includes(lifetime)) throw refused(`lifetime: expected ${SECRET_LIFETIMES.join(', ')}`, { field: 'lifetime', expected: SECRET_LIFETIMES.join(' | ') });
    if (request.expiresAt <= this.now()) {
      this.#settle(pending, 'timed_out', null);
      throw refused('requestId: this secret card expired', { field: 'requestId', expected: 'an open card' });
    }
    const raw = 'value' in params ? params.value : undefined;
    if (typeof raw !== 'string') throw refused('value: expected text', { field: 'value', expected: 'a string' });
    // The JS string the socket decoded cannot be wiped; the bytes made from it are, once stored.
    const value = encoder.encode(raw);
    try {
      if (value.length === 0 || value.length > SECRET_MAX_BYTES) throw refused(`value: expected 1 to ${SECRET_MAX_BYTES} bytes`, { field: 'value', expected: `1..${SECRET_MAX_BYTES} bytes` });
      const thread = this.core.threads.require(request.threadId);
      const createdAt = this.now();
      const entry: Transit = {
        id: newId('sec_'), threadId: thread.id, turnId: request.turnId, requestId: request.id, projectId: thread.projectId, name: request.name,
        lifetime, createdAt, expiresAt: deadline(lifetime, createdAt), uses: 0, lastUsedAt: null, inUse: 0, value: value.slice(),
      };
      this.#transit.set(entry.id, entry);
      this.masks.add(threadScope(thread.id), `transit:${entry.id}`, entry.name, value);
      this.#arm();
      this.#settle(pending, 'saved', `secret:${entry.id}`, true, { lifetime, expiresAt: entry.expiresAt });
      this.#emitHeld(thread.id);
      return { ok: true };
    } finally {
      value.fill(0);
    }
  }

  protect(params: RpcMethods['secrets.protect']['params'], carries: boolean): { refs: string[] } {
    if (!carries) throw refused('secrets.protect: a value does not travel in plain outside a private network', { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' });
    const thread = 'threadId' in params ? this.core.threads.require(params.threadId) : null;
    if (thread?.archived) throw refused('cannot protect a key in an archived conversation', { field: 'archived', expected: false });
    const projectId = 'threadId' in params ? thread!.projectId : this.core.projects.require(params.projectId).id;
    const { values, lifetime } = params;
    if (!SECRET_LIFETIMES.includes(lifetime)) throw refused('lifetime: expected a Secret Drop lifetime', { field: 'lifetime', expected: SECRET_LIFETIMES.join(' | ') });
    if (!Array.isArray(values) || !values.length || values.length > SECRET_PASTE_BATCH_LIMIT || this.#pastes.size + values.length > SECRET_PASTE_PENDING_LIMIT) {
      throw refused(`values: expected 1 to ${SECRET_PASTE_BATCH_LIMIT} keys and at most ${SECRET_PASTE_PENDING_LIMIT} pending`, { field: 'values', expected: 'a bounded batch' });
    }
    if (values.some(value => typeof value !== 'string' || !value || Buffer.byteLength(value) > SECRET_MAX_BYTES)) {
      throw refused(`values: expected keys of 1 to ${SECRET_MAX_BYTES} bytes`, { field: 'values', expected: 'nonempty keys' });
    }
    const stagedAt = this.now();
    const refs = values.map(value => {
      const ref = `secret:${newId('sec_paste_')}`;
      this.#pastes.set(ref, { threadId: thread?.id ?? null, projectId, lifetime, stagedAt, expiresAt: stagedAt + SECRET_TRANSIT_TTL_MS, value: encoder.encode(value) });
      return ref;
    });
    this.#arm();
    return { refs };
  }

  trackQueue(record: Pick<ComposerRecord, 'section' | 'id' | 'value'>): void {
    if (!this.#pastes.size) return;
    this.core.bus.whenCommitted(() => {
      trackQueuedPastes(this.#pastes, record, this.now());
      this.#arm();
    });
  }

  #discardPastes(matches: (paste: StagedPaste) => boolean): void {
    for (const [ref, paste] of this.#pastes) if (matches(paste)) {
      paste.value.fill(0);
      this.#pastes.delete(ref);
    }
  }

  /** Validate before delivery. Only the committed user prompt starts the lifetime. */
  preparePaste(threadId: ThreadId, turnId: TurnId, prompt: string): (() => void) | undefined {
    const refs = pastedRefs(prompt);
    if (!refs.length) return;
    const thread = this.core.threads.require(threadId);
    const now = this.now();
    for (const ref of refs) {
      const paste = this.#pastes.get(ref);
      const active = this.#transit.get(ref.slice('secret:'.length));
      if (active?.threadId === threadId && active.expiresAt > now) continue;
      if (!paste || !pasteBelongsTo(paste, thread, now)) throw refused(PASTE_UNAVAILABLE, { field: 'prompt', expected: 'a live key in this conversation' });
    }
    return () => this.core.bus.whenCommitted(() => this.#activate(threadId, turnId, refs));
  }

  #activate(threadId: ThreadId, turnId: TurnId, refs: string[]): void {
    const thread = this.core.journal.getThread(threadId);
    if (!thread) return;
    const createdAt = this.now();
    let changed = false;
    for (const ref of refs) {
      const paste = this.#pastes.get(ref);
      if (!paste || !pasteBelongsTo(paste, thread, createdAt)) continue;
      this.#pastes.delete(ref);
      const { projectId, value, lifetime } = paste;
      const id = ref.slice('secret:'.length);
      const name = 'API_KEY';
      this.#transit.set(id, { id, threadId, turnId, requestId: newId('sreq_'), projectId, name,
        lifetime, createdAt, expiresAt: deadline(lifetime, createdAt), uses: 0, lastUsedAt: null, inUse: 0, value });
      this.masks.add(threadScope(thread.id), `transit:${id}`, name, value);
      changed = true;
    }
    if (changed) { this.#arm(); this.#emitHeld(thread.id); }
  }

  /** Every open card of the thread closes, as `cancelled`. */
  #closeCards(match: (request: SecretRequest) => boolean, touchStatus: boolean): void {
    for (const pending of [...this.#pending.values()]) if (match(pending.request)) this.#settle(pending, 'cancelled', null, touchStatus);
  }

  // ---- Use ----

  async use(params: UseParams, connection: Connection | undefined, signal?: AbortSignal): Promise<SecretUseResult> {
    const thread = this.core.threads.require(params.threadId);
    if (thread.archived) throw refused('an archived conversation uses no secret', { threadId: thread.id, field: 'archived', expected: false });
    const parsed = typeof params.ref === 'string' ? parseSecretRef(params.ref) : null;
    if (parsed === null) throw refused('ref: expected a temporary secret:<id>; ask for it again', { field: 'ref', expected: 'secret:<id>' });
    const action = params.use?.action;
    if (action !== 'write' && action !== 'run' && action !== 'pipe') throw refused('use.action: expected write, run or pipe', { field: 'use.action', expected: 'write | run | pipe' });
    const entry = this.#transit.get(parsed.id);
    if (entry === undefined) throw refused('ref: this secret was erased or never existed; ask for it again', { field: 'ref', expected: 'a live ref' });
    if (entry.threadId !== thread.id || entry.projectId !== thread.projectId) throw refused('ref: this secret belongs to another conversation', { field: 'ref', expected: 'a ref this conversation received' });
    const once = entry.lifetime === 'once';
    if (once && entry.inUse > 0) throw refused('ref: this single-use secret is already in use', { field: 'ref', expected: 'an unused ref' });
    this.#assertLiveUse(entry);
    const execution = params.use.action === 'write' ? null : prepareSecretExec(thread.cwd, params.use);
    const recipient = execution === null ? undefined : JSON.stringify([execution.action, execution.command, execution.args, execution.cwd]);
    if (once && entry.recipient !== undefined && entry.recipient !== recipient) {
      throw refused('ref: retry the same recipient after a launcher version refusal, or ask for a new ref', { field: 'use', expected: 'the original action, command, args and cwd' });
    }
    const mask = (text: string): string => this.mask(thread.id, text);
    signal?.throwIfAborted();
    // Reserve synchronously: a second use of a once ref is refused above. Lifecycle events can still retire a reserved ref.
    entry.inUse += 1;
    const value = entry.value;
    // Only a use that hands the value over counts, and spends a once ref (use.ts sets it). A revoke or
    // an expiry during the checks and launches before that moment still stops the value there.
    const delivery: SecretDelivery = { delivered: false, live: () => this.#assertLiveUse(entry) };
    try {
      if (execution?.checkArgs !== undefined) {
        await checkSecretRecipient(this.core, thread.id, execution, mask, connection);
        if (connection?.identity.principal === 'agent') assertContactTool(this.core, thread.id, 'secrets.use');
        signal?.throwIfAborted();
        this.#assertLiveUse(entry);
      }
      if (params.use.action === 'write') return await writeSecret(this.core, thread.id, thread.cwd, params.use, value, delivery);
      return await execSecret(this.core, thread.id, execution!, value, mask, connection, delivery);
    } catch (error) {
      if (error instanceof SecretLauncherVersionRefusal && once) entry.recipient ??= recipient;
      throw error;
    } finally {
      entry.inUse -= 1;
      const live = this.#transit.get(entry.id) === entry;
      if (delivery.delivered) {
        entry.uses += 1;
        entry.lastUsedAt = this.now();
        this.core.logs.info(`Secret ${entry.name} used: ${action}`, { source: 'secrets', event: 'secret.used', threadId: thread.id, data: { name: entry.name, action, kind: 'transit', lifetime: entry.lifetime } });
      }
      if (!live || (once && delivery.delivered)) this.#eraseTransit(entry);
      else if (delivery.delivered) this.#emitHeld(thread.id);
      this.#arm();
    }
  }

  #assertLiveUse(entry: Transit): void {
    if (this.#transit.get(entry.id) !== entry) throw refused('ref: this secret was erased or never existed; ask for it again', { field: 'ref', expected: 'a live ref' });
    if (entry.expiresAt <= this.now()) {
      this.#eraseTransit(entry);
      const after = entry.lifetime === 'hour' ? 'an hour' : 'ten minutes';
      throw refused(`ref: this secret expired after ${after} and was erased; ask for it again`, { field: 'ref', expected: 'a live ref' });
    }
    if (turnBound(entry) && this.core.journal.runningTurn(entry.threadId)?.id !== entry.turnId) {
      this.#eraseTransit(entry);
      throw refused('ref: this secret was erased when its turn ended; ask for it again', { field: 'ref', expected: 'a ref of the running turn' });
    }
  }

  /** What conversations hold now, one's or all, never a value. An expired entry the sweeper has not reached yet is left out. */
  held(threadId?: ThreadId): SecretHeld[] {
    const now = this.now();
    const held: SecretHeld[] = [];
    for (const entry of this.#transit.values()) {
      if ((threadId !== undefined && entry.threadId !== threadId) || entry.expiresAt <= now) continue;
      held.push({
        ref: `secret:${entry.id}`, requestId: entry.requestId, threadId: entry.threadId, name: entry.name, lifetime: entry.lifetime,
        createdAt: entry.createdAt, expiresAt: Number.isFinite(entry.expiresAt) ? entry.expiresAt : null, uses: entry.uses, lastUsedAt: entry.lastUsedAt,
      });
    }
    return held.sort((a, b) => a.createdAt - b.createdAt);
  }

  /** Erase one held key now. A ref of another conversation reads as already gone. */
  revoke(threadId: ThreadId, ref: string): { revoked: boolean } {
    this.core.threads.require(threadId);
    const parsed = typeof ref === 'string' ? parseSecretRef(ref) : null;
    if (parsed === null) throw refused('ref: expected secret:<id>', { field: 'ref', expected: 'secret:<id>' });
    const entry = this.#transit.get(parsed.id);
    if (entry === undefined || entry.threadId !== threadId) return { revoked: false };
    this.#eraseTransit(entry);
    this.#arm();
    this.core.logs.info(`Secret ${entry.name} revoked`, { source: 'secrets', event: 'secret.revoked', threadId, data: { name: entry.name, lifetime: entry.lifetime, uses: entry.uses } });
    return { revoked: true };
  }

  #emitHeld(threadId: ThreadId): void {
    if (this.core.journal.isClosed()) return;
    this.core.bus.emit('secret.held', { threadId, held: this.held(threadId) });
  }

  /** Compatibility metadata only; project secrets cannot be saved or reused. */
  async list(_projectId: ProjectId | null): Promise<{ secrets: SecretKeyInfo[]; storage: 'memory' }> {
    return { secrets: [], storage: 'memory' };
  }

  /** Forget the entry now; its buffer is wiped once no use holds it. Tells clients when it was still held. */
  #eraseTransit(entry: Transit): void {
    if (entry.inUse === 0) entry.value.fill(0);
    const held = this.#transit.delete(entry.id);
    // Keep hashes (never the value) for late output and diagnostic masking until shutdown.
    if (held) this.#emitHeld(entry.threadId);
  }

  #forgetThread(threadId: ThreadId): void {
    this.#discardPastes(paste => paste.threadId === threadId);
    this.#closeCards(request => request.threadId === threadId, false);
    for (const entry of this.#transit.values()) if (entry.threadId === threadId) this.#eraseTransit(entry);
    this.#arm();
  }

  #onEvent(name: string, payload: unknown): void {
    if (name === 'turn.finished') {
      const turn = payload as RpcEvents['turn.finished'];
      this.#closeCards(request => request.turnId === turn.id, false);
      for (const entry of this.#transit.values()) if (entry.turnId === turn.id && turnBound(entry)) this.#eraseTransit(entry);
      this.#arm();
    } else if (name === 'thread.updated') {
      const thread = payload as RpcEvents['thread.updated'];
      if (thread.archived) this.#forgetThread(thread.id);
    } else if (name === 'thread.removed') {
      this.#forgetThread((payload as RpcEvents['thread.removed']).threadId);
    } else if (name === 'project.removed') {
      const { projectId } = payload as RpcEvents['project.removed'];
      this.#discardPastes(paste => paste.projectId === projectId);
      for (const entry of this.#transit.values()) if (entry.projectId === projectId) this.#eraseTransit(entry);
      this.#arm();
    }
  }

  /** Erase legacy values without reading them; retain failed entries so cleanup can retry. */
  async sweep(startup: boolean): Promise<void> {
    this.#discardPastes(paste => !paste.queuedIn && paste.expiresAt <= this.now());
    for (const entry of this.#transit.values()) {
      const thread = this.core.journal.getThread(entry.threadId);
      const status = turnBound(entry) ? this.core.journal.getTurn(entry.turnId)?.status : 'running';
      const turnEnded = status !== 'running' && status !== 'queued';
      if (entry.expiresAt <= this.now() || !thread || thread.archived || thread.projectId !== entry.projectId || turnEnded) this.#eraseTransit(entry);
    }
    if (!this.index.exists()) return;
    if (startup) {
      for (const card of [...this.index.data.cards]) {
        if (this.#pending.has(card.requestId)) continue;
        const found = this.core.journal.messagePart(card.messageId, card.partIndex)?.part;
        if (found?.type === 'secret_request' && found.status === 'pending') {
          const part: SecretPart = { ...found, status: 'cancelled' };
          this.core.journal.append(
            { type: 'message.part', threadId: card.threadId, version: 1, payload: { messageId: card.messageId, partIndex: card.partIndex, part } },
            () => this.core.journal.setMessagePart(card.messageId, card.partIndex, part),
          );
          this.core.bus.emit('message.part', { threadId: card.threadId, messageId: card.messageId, partIndex: card.partIndex, part });
        }
        this.index.update(data => { data.cards = data.cards.filter(item => item.requestId !== card.requestId); });
      }
    }
    if (this.index.data.version !== 1) return;
    const vault = await this.vault();
    if (!vault.persistent && (this.index.data.transit.length > 0 || this.index.data.kept.length > 0)) {
      this.#vault = null;
      throw new Error('legacy secret vault unavailable; retained cleanup metadata for retry');
    }
    const ids = new Set([...this.index.data.transit, ...this.index.data.kept].map(entry => entry.id));
    for (const id of (await vault.ids?.()) ?? []) ids.add(id);
    const failures: unknown[] = [];
    for (const id of ids) {
      try { await vault.delete(id); }
      catch (error) { failures.push(error); continue; }
      this.index.update(data => {
        data.transit = data.transit.filter(entry => entry.id !== id);
        data.kept = data.kept.filter(entry => entry.id !== id);
      });
    }
    if (failures.length > 0) throw failures[0];
    this.index.update(data => { data.version = 2; });
    if (ids.size > 0) this.core.logs.info(`Erased ${ids.size} legacy secrets`, { source: 'secrets', event: 'secret.swept', data: { erased: ids.size } });
  }

  #warn(message: string, error: unknown): void {
    this.core.logs.warn(`secrets: ${message}: ${error instanceof Error ? error.message : 'unknown error'}`, { source: 'secrets', event: 'secret.error' });
  }
}
