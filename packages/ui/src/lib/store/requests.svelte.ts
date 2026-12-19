import type { PermissionAlways } from '../permission-choice';
import { RpcErrorCode, type Attachment, type HostAccessCard, type HostAccessMinutes, type PermissionRequest, type QuestionRequest, type RequestId, type RpcEvents, type SecretHeld, type SecretRequest, type Thread, type ThreadId } from '@boite/contracts';
import { mergeRequests, requestsOf, type RequestScope } from '../requests';
import { needsUser } from '../thread-state';
import type { StoreContext } from './context';
import { RpcFailure, type Client } from '../client';
import { SnapshotReads } from './snapshot-reads';

/** The permission and question cards: what is pending, and what was asked on the open thread. */
/** The Secret Drop keys this machine holds, as the Store shows them. */
export type HeldSecrets = Pick<Requests, 'heldSecrets' | 'secretLifetimes' | 'revokeSecret'>;

export class Requests {
  #permissions = new SnapshotReads<PermissionRequest>(row => row.threadId);
  #questions = new SnapshotReads<QuestionRequest>(row => row.threadId);
  #secrets = new SnapshotReads<SecretRequest>(row => row.threadId);
  #secretExpiry: ReturnType<typeof setTimeout> | undefined;
  pendingSecrets = $state<SecretRequest[]>([]);
  /** The keys conversations hold on this machine (`secrets.held`): a card's receipt and Settings draw them. Never a value. */
  heldSecrets = $state<SecretHeld[]>([]);
  /** The core keeps a key for the lifetime a card picks; an older one spends it on its first use, so its cards offer no choice. */
  secretLifetimes = $state(false);
  pendingPermissions = $state<PermissionRequest[]>([]);
  /** The host access requests waiting for the owner and the grants open on this machine (`host.list`, `host.updated`). */
  hostCards = $state<HostAccessCard[]>([]);
  #hostExpiry: ReturnType<typeof setTimeout> | undefined;
  /**
   * Kept after the answer so a resolved card still shows what was asked. Only
   * the open thread has cards on the screen, so only its entries are held: this
   * record grew for the life of the page before that.
   */
  permissionRequests = $state<Record<RequestId, PermissionRequest>>({});
  pendingQuestions = $state<QuestionRequest[]>([]);
  /** Kept after the answer so a folded card still shows what was asked. Same bound. */
  questionRequests = $state<Record<RequestId, QuestionRequest>>({});
  #permissionThreads = $derived(new Set(this.pendingPermissions.map(request => request.threadId)));
  #questionThreads = $derived(new Set(this.pendingQuestions.map(request => request.threadId)));

  hasRequest(kind: 'question' | 'permission', threadId: ThreadId): boolean {
    return (kind === 'question' ? this.#questionThreads : this.#permissionThreads).has(threadId);
  }

  constructor(private readonly ctx: StoreContext) {}

  /**
   * The two records exist for the cards of the thread on the screen, so they
   * hold that thread and its direct children, whose requests its sidebar links to,
   * and nothing else. Called when a thread opens, when the chat goes to a
   * draft, and when a thread is archived or removed: before this, a page left
   * open all day kept every request it had ever been told about.
   */
  keepRequestsOf(threadId: ThreadId | null): void {
    const children = new Set(threadId === null ? [] : this.ctx.threads.threads.filter(row => row.parentThreadId === threadId).map(row => row.id));
    const mine = (id: ThreadId): boolean => id === threadId || children.has(id);
    this.permissionRequests = requestsOf(this.permissionRequests, mine);
    this.questionRequests = requestsOf(this.questionRequests, mine);
  }

  /**
   * The requests of the open thread's direct children that wait on the user,
   * read from the core: the parent's sidebar and dock link to them, and a child's
   * `question.asked` or `permission.requested` may have gone out before this
   * page listened. `only` reads that one child, the one that just turned to
   * the user. A refused or failed read leaves the requests as they were.
   */
  readChildren(client: Client, parentId: ThreadId, only?: ThreadId): void {
    for (const child of this.ctx.threads.threads) {
      if (child.parentThreadId !== parentId || child.archived || !needsUser(child) || (only !== undefined && child.id !== only)) continue;
      const permissions = this.permissionRead(client, child.id), questions = this.questionRead(client, child.id);
      void permissions.promise.then(permissions.apply, () => undefined);
      void questions.promise.then(questions.apply, () => undefined);
      const secrets = this.secretRead(client, child.id);
      void secrets.promise.then(secrets.apply, () => undefined);
    }
  }

  /** The same, for a thread that is gone while another one stays open. */
  dropRequestsOf(threadId: ThreadId): void {
    const others = (id: ThreadId): boolean => id !== threadId;
    this.permissionRequests = requestsOf(this.permissionRequests, others);
    this.questionRequests = requestsOf(this.questionRequests, others);
    this.dropSecretsOf(threadId);
  }

  /** A list or an event of requests over the cards held: `mergeRequests` says what `scope` drops. */
  mergePermissions(requests: PermissionRequest[], scope: RequestScope): void {
    if (scope === 'one') for (const row of requests) this.#permissions.change(row.id, row);
    const previous = this.pendingPermissions;
    ({ pending: this.pendingPermissions, records: this.permissionRequests } = mergeRequests(this.pendingPermissions, this.permissionRequests, requests, scope));
    if (scope !== 'one') {
      const pending = new Set(this.pendingPermissions.map(row => row.id));
      for (const row of previous) if (!pending.has(row.id)) this.#settled('permission', row.id, row.threadId);
    }
  }

  mergeQuestions(requests: QuestionRequest[], scope: RequestScope): void {
    if (scope === 'one') for (const row of requests) this.#questions.change(row.id, row);
    const previous = this.pendingQuestions;
    ({ pending: this.pendingQuestions, records: this.questionRequests } = mergeRequests(this.pendingQuestions, this.questionRequests, requests, scope));
    if (scope !== 'one') {
      const pending = new Set(this.pendingQuestions.map(row => row.id));
      for (const row of previous) if (!pending.has(row.id)) this.#settled('question', row.id, row.threadId);
    }
  }

  permissionRead(client: Client, scope: ThreadId | 'all', fetch?: () => Promise<PermissionRequest[]>) {
    const read = this.#permissions.begin(scope), generation = this.ctx.clientGeneration;
    return {
      promise: (fetch ? fetch() : client.call('permissions.list', scope === 'all' ? {} : { threadId: scope })).catch(error => { read.cancel(); throw error; }),
      apply: (rows: PermissionRequest[]) => {
        if (this.ctx.currentClient(client, generation) && read.active) this.mergePermissions(read.apply(rows, this.pendingPermissions), 'all');
        else read.cancel();
      },
      cancel: () => read.cancel()
    };
  }

  questionRead(client: Client, scope: ThreadId | 'all', fetch?: () => Promise<QuestionRequest[]>) {
    const read = this.#questions.begin(scope), generation = this.ctx.clientGeneration;
    return {
      promise: (fetch ? fetch() : client.call('questions.list', scope === 'all' ? {} : { threadId: scope })).catch(error => { read.cancel(); throw error; }),
      apply: (rows: QuestionRequest[]) => {
        if (this.ctx.currentClient(client, generation) && read.active) this.mergeQuestions(read.apply(rows, this.pendingQuestions), 'all');
        else read.cancel();
      },
      cancel: () => read.cancel()
    };
  }

  /** An older core can only restore metadata for cards in the page it returned. */
  secretParts(thread: Thread | null): SecretRequest[] {
    if (!thread) return [];
    return thread.messages.flatMap(message => message.parts.flatMap(part => part.type === 'secret_request' && part.status === 'pending' ? [{
      id: part.requestId, threadId: thread.id, turnId: message.turnId, name: part.name,
      reason: part.reason, placeholder: part.placeholder,
      status: part.status, ref: part.ref, createdAt: message.createdAt,
      expiresAt: part.expiresAt ?? Number.POSITIVE_INFINITY
    }] : []));
  }

  secretRead(client: Client, scope: ThreadId | 'all', fallback?: () => Promise<SecretRequest[]>) {
    const read = this.#secrets.begin(scope), generation = this.ctx.clientGeneration;
    return {
      promise: client.call('secrets.pending', scope === 'all' ? {} : { threadId: scope }).catch(async error => {
        if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) {
          return fallback ? fallback() : this.pendingSecrets.filter(row => scope === 'all' || row.threadId === scope);
        }
        read.cancel(); throw error;
      }).catch(error => { read.cancel(); throw error; }),
      apply: (rows: SecretRequest[]) => {
        if (this.ctx.currentClient(client, generation) && read.active) this.#setSecrets(read.apply(rows, this.pendingSecrets));
        else read.cancel();
      },
      cancel: () => read.cancel()
    };
  }

  mergeSecret(request: SecretRequest): void {
    this.#secrets.change(request.id, request);
    this.#setSecrets([...this.pendingSecrets.filter(row => row.id !== request.id), request]);
  }

  resolveSecret(id: RequestId): void {
    this.#secrets.change(id, null);
    this.#setSecrets(this.pendingSecrets.filter(row => row.id !== id));
  }

  dropSecretsOf(threadId: ThreadId): void {
    // Protect the whole scope, including cards an older global snapshot has not delivered yet.
    this.#setSecrets(this.#secrets.begin(threadId).apply([], this.pendingSecrets));
  }

  resetSecrets(): void {
    this.#secrets.clear();
    clearTimeout(this.#secretExpiry);
    this.pendingSecrets = [];
    this.heldSecrets = [];
    this.secretLifetimes = false;
    clearTimeout(this.#hostExpiry);
    this.hostCards = [];
  }

  /** Null from a core older than lifetimes, which holds nothing past one use. */
  readHeldSecrets(client: Client): Promise<SecretHeld[] | null> {
    return client.call('secrets.held', {}).then(result => result.held, (error: unknown) => {
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) return null;
      throw error;
    });
  }

  /** `secret.held` carries one conversation's whole list. */
  mergeHeldSecrets(threadId: ThreadId, held: SecretHeld[]): void {
    this.heldSecrets = [...this.heldSecrets.filter(row => row.threadId !== threadId), ...held];
    this.secretLifetimes = true;
  }

  /** Erase a key a conversation holds. The row leaves at once; the core's `secret.held` confirms it. */
  async revokeSecret(threadId: ThreadId, ref: string): Promise<boolean> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('secrets.revoke', { threadId, ref });
      if (!this.ctx.currentClient(client, generation)) return false;
      this.heldSecrets = this.heldSecrets.filter(row => row.ref !== ref);
      return true;
    } catch (error) {
      if (this.ctx.currentClient(client, generation)) this.ctx.fail(error);
      return false;
    }
  }

  /** Every pending request and open grant of this machine; none from a core without host access. */
  readHostCards(client: Client): Promise<HostAccessCard[]> {
    return client.call('host.list', {}).then(result => result.access, (error: unknown) => {
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) return [];
      throw error;
    });
  }

  /** Pending requests until they expire, and open grants: what the composer of their conversation shows. */
  setHostCards(rows: HostAccessCard[]): void {
    clearTimeout(this.#hostExpiry);
    const now = Date.now();
    this.hostCards = rows.filter(card => card.status === 'open' || (card.status === 'pending' && card.expiresAt > now));
    const next = Math.min(...this.hostCards.filter(card => card.status === 'pending').map(card => card.expiresAt));
    if (Number.isFinite(next)) this.#hostExpiry = setTimeout(() => this.setHostCards(this.hostCards), Math.max(0, next - now));
  }

  #putHostCard(card: HostAccessCard): void {
    this.setHostCards([...this.hostCards.filter(row => row.requestId !== card.requestId), card]);
  }

  /** `host.updated` carries the state, not the reason or the facts: a request this page has not seen yet is read whole. */
  mergeHostUpdate(client: Client, update: RpcEvents['host.updated']): void {
    if (this.hostCards.some(card => card.requestId === update.requestId)) {
      const merged = (card: HostAccessCard): HostAccessCard => {
        const { withdrawError: _withdrawError, ...rest } = card;
        return { ...rest, status: update.status, grant: update.grant, ...(update.withdrawError === undefined ? {} : { withdrawError: update.withdrawError }) };
      };
      this.setHostCards(this.hostCards.map(card => card.requestId === update.requestId ? merged(card) : card));
      return;
    }
    if (update.status !== 'pending' && update.status !== 'open') return;
    const generation = this.ctx.clientGeneration;
    void client.call('host.status', { threadId: update.threadId }).then(({ access }) => {
      if (access && this.ctx.currentClient(client, generation) && !this.hostCards.some(card => card.requestId === access.requestId)) this.#putHostCard(access);
    }, () => undefined);
  }

  /** The owner's answer to a host access card. False gives the card its buttons back, and the error is shown. */
  answerHost(threadId: ThreadId, requestId: RequestId, decision: 'grant' | 'deny', minutes?: HostAccessMinutes): Promise<boolean> {
    return this.#once(`host:${requestId}`, () => this.#hostCall(client => client.call('host.answer', { threadId, requestId, decision, ...(minutes === undefined ? {} : { minutes }) }), requestId));
  }

  /** Ends the conversation's open grant now, or takes back its request. */
  closeHost(threadId: ThreadId, requestId: RequestId): Promise<boolean> {
    return this.#once(`host-close:${requestId}`, () => this.#hostCall(client => client.call('host.close', { threadId, requestId }), requestId));
  }

  async #hostCall(send: (client: Client) => Promise<{ access: HostAccessCard | null }>, requestId: RequestId): Promise<boolean> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      const { access } = await send(client);
      if (!this.ctx.currentClient(client, generation)) return false;
      if (access) this.#putHostCard(access);
      else this.setHostCards(this.hostCards.filter(card => card.requestId !== requestId));
      return true;
    } catch (error) {
      if (this.ctx.currentClient(client, generation)) this.ctx.fail(error);
      return false;
    }
  }

  #setSecrets(rows: SecretRequest[]): void {
    clearTimeout(this.#secretExpiry);
    const previous = this.pendingSecrets;
    this.pendingSecrets = rows.filter(row => row.status === 'pending' && row.expiresAt > Date.now());
    for (const row of previous) if (!this.pendingSecrets.some(current => current.id === row.id)) this.ctx.layout.withdraw(row.threadId, row.id);
    if (this.pendingSecrets.length) {
      const next = Math.min(...this.pendingSecrets.map(row => row.expiresAt));
      if (Number.isFinite(next)) this.#secretExpiry = setTimeout(() => this.#setSecrets(this.pendingSecrets), Math.max(0, next - Date.now()));
    }
  }

  cancelReads(): void { this.#permissions.clear(); this.#questions.clear(); this.#secrets.clear(); }

  #settled(kind: string, id: string, threadId?: string): void {
    this.ctx.store.recovered(kind + ':' + id);
    if (threadId) this.ctx.layout.withdraw(threadId, id);
  }

  resolvePermission(id: RequestId): void {
    this.#settled('permission', id, this.pendingPermissions.find(row => row.id === id)?.threadId);
    this.#permissions.change(id, null);
    this.pendingPermissions = this.pendingPermissions.filter(row => row.id !== id);
  }

  resolveQuestion(id: RequestId): void {
    this.#settled('question', id, this.pendingQuestions.find(row => row.id === id)?.threadId);
    this.#questions.change(id, null);
    this.pendingQuestions = this.pendingQuestions.filter(row => row.id !== id);
  }

  /**
   * The answers out to the core, by request: a second tap while one is in
   * flight gets the first one's outcome instead of sending again. Keys carry
   * the kind, so a permission and a question never share one.
   */
  readonly #answering = new Map<string, Promise<boolean>>();

  #once(key: string, send: () => Promise<boolean>): Promise<boolean> {
    const inFlight = this.#answering.get(key);
    if (inFlight) return inFlight;
    const sent = send().finally(() => this.#answering.delete(key));
    this.#answering.set(key, sent);
    return sent;
  }

  answerQuestion(
    threadId: ThreadId,
    questionId: string,
    optionIds: string[],
    text?: string,
    attachments: Attachment[] = []
  ): Promise<boolean> {
    return this.#once(`question:${questionId}`, () => this.#answerQuestion(threadId, questionId, optionIds, text, attachments));
  }

  async #answerQuestion(
    threadId: ThreadId,
    questionId: string,
    optionIds: string[],
    text?: string,
    attachments: Attachment[] = []
  ): Promise<boolean> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('questions.answer', {
        threadId,
        questionId,
        optionIds,
        ...(text === undefined || text.length === 0 ? {} : { text }),
        ...(attachments.length === 0 ? {} : { attachments })
      });
      if (!this.ctx.currentClient(client, generation)) return false;
      this.resolveQuestion(questionId);
      return true;
    } catch (error) {
      // False gives the card back: a drop on a bad link must not leave it greyed out.
      if (this.ctx.currentClient(client, generation) && this.pendingQuestions.some(row => row.id === questionId)) this.ctx.fail(error, 'question:' + questionId);
      return false;
    }
  }

  skipQuestion(threadId: ThreadId, questionId: RequestId): Promise<boolean> {
    return this.#once(`question:${questionId}`, () => this.#skipQuestion(threadId, questionId));
  }

  async #skipQuestion(threadId: ThreadId, questionId: RequestId): Promise<boolean> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('questions.skip', { threadId, questionId });
      if (!this.ctx.currentClient(client, generation)) return false;
      this.resolveQuestion(questionId);
      return true;
    } catch (error) {
      if (!this.ctx.currentClient(client, generation)) return false;
      if (this.pendingQuestions.some(row => row.id === questionId)) this.ctx.fail(error, 'question:' + questionId);
      return false;
    }
  }

  /**
   * True once the core took the decision. False gives the card its buttons
   * back, and the error is shown; a second call while the first is out sends
   * nothing and answers what the first one does. `always` (with allow) lets
   * the same call run unasked in this conversation until its mode changes;
   * `'folder'`, the same tool anywhere in the request's folder.
   */
  answer(requestId: string, decision: 'allow' | 'deny', always: PermissionAlways = false): Promise<boolean> {
    return this.#once(`permission:${requestId}`, () => this.#answerPermission(requestId, decision, always));
  }

  async #answerPermission(requestId: string, decision: 'allow' | 'deny', always: PermissionAlways): Promise<boolean> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('permissions.answer', always === 'folder' ? { requestId, decision, always: true, scope: 'folder' } : always ? { requestId, decision, always } : { requestId, decision });
      // Another connection holds the card now: false hands its buttons back.
      if (!this.ctx.currentClient(client, generation)) return false;
      this.resolvePermission(requestId);
      return true;
    } catch (error) {
      if (this.ctx.currentClient(client, generation) && this.pendingPermissions.some(row => row.id === requestId)) this.ctx.fail(error, 'permission:' + requestId);
      return false;
    }
  }
}
