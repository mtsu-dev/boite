import { createWithPreparation, mergeCreationSnapshot } from './thread-creation';
import { messageCopies, RowIndex, threadCopies } from './thread-lookup';
import type { Message, MessageId, PermissionMode, ProjectId, ProviderId, RpcParams, RpcResult, Thread, ThreadId, ThreadSummary, ThreadUnrewind } from '@boite/contracts';
import { ReadingCache } from '../reading-cache';
import { DeviceSnapshots, readingPage } from './device-snapshots';
import { mergeWorkingChildren, READING_PAGE_BYTES } from '@boite/contracts';
import { DeferredParts } from './deferred-parts';
import { askPage, resumedPage, ThreadPreloads } from './thread-preload';
import { markThreadOpened, openThreadRequests, paintWhileFetching, reloadThreadPage, retireThreadOpen, showThreadTrace, threadGone, unsubscribeThreads, type PreviewOrigin } from './thread-open';
import { publishSearchJump, lightPage, NewerPages, type ReadingPosition } from './reading-pages.svelte';
import { LiveWeights } from './live-weights.svelte';
export type { ReadingPosition } from './reading-pages.svelte';
import { forgetArchivedThread } from '../archive-history';
import { rightPanel } from '../right-panel.svelte';
import { workingChildren, type WorkingChildren, lastIndexById, patchFields, patchRow, reconcileThread, summaryOf, threadsByProject } from '../thread-rows';
import type { StoreContext } from './context';
import { RpcErrorCode, threadActive } from '@boite/contracts';
import { RpcFailure, wasDropped } from '../client';
import { wasClosed } from '../rpc-error';
import { strings } from '../strings';
import { rewindThread, unrewindThread, type RewoundMessage } from './rewind';
import { onBotsPage } from '../experiments.svelte';
import { ThreadTimelineRows } from '../timeline-rows.svelte';
import { archiveWhile, keepArchived, pinWhile } from './optimistic';

/** What a rewind hands back to the composer: the removed message's content, and how the agent forgets it. */
export type { RewoundMessage } from './rewind';

/** The thread list, the open thread and its subscription, and what one thread's lifecycle asks of the core. */
export class Threads {
  threads = $state<ThreadSummary[]>([]);
  #rowIndex = new RowIndex();
  /** `threads.get` loads the last page. `loadOlder` prepends earlier messages. */
  openThread = $state<Thread | null>(null);
  /** True while a page of older messages is in flight, so the timeline can say so. */
  loadingOlder = $state(false);
  loadingThreadId = $state<ThreadId | null>(null);
  /** How much of the loading thread's page arrived, against the core's own total; null until a slice says it. */
  loadingBytes = $state<{ threadId: ThreadId; received: number; total: number } | null>(null);
  /** The pages below a window opened around a reading position. */
  readonly newer: NewerPages;
  readonly preloads: ThreadPreloads;
  /** The threads a `threads.retitle` is out for: their menu item waits. */
  retitling = $state<ThreadId[]>([]);
  /** Hide the rewound message and what follows while the core restores files. */
  rewinding = $state<Record<ThreadId, MessageId>>({});
  readonly readingPositions = new Map<string, ReadingPosition>();
  readonly timelineRows = new ThreadTimelineRows(thread => this.ctx.positions.placement(thread.id, thread.messages));
  readonly readingThreads = new ReadingCache(
    threadId => this.snapshots.drop(threadId), () => this.ctx.store.visible, () => this.openThread?.id
  );
  readonly readingWeights = new LiveWeights(() => this.openThread?.messages, () => lightPage(this.ctx));
  subscribedThreadId: ThreadId | null = null;
  /** The newest open or navigation, including a quiet revalidation of the current thread. */
  openGeneration = 0;
  /** The user's destination: a background revalidation must not cancel a pending bot selection. */
  navigationGeneration = 0;
  /** What that newest run is opening, so an older one knows what to give back. */
  #openTarget: ThreadId | null = null;
  #preview: PreviewOrigin | null = null;
  #olderGeneration = 0;
  /** Threads shown as their bare row until their first page arrives; a page that came back empty takes its thread out, and it reopens empty. */
  readonly #unloaded = new Set<ThreadId>();
  /** The folded parts of this visit's messages, fetched when opened. */
  readonly parts: DeferredParts;
  /** The device's copies of recent threads, for an open after a reload; a visit the reading cache forgets goes there too. */
  readonly snapshots: DeviceSnapshots;

  constructor(private readonly ctx: StoreContext) { this.newer = new NewerPages(ctx); this.preloads = new ThreadPreloads(ctx, this, this.#unloaded); this.parts = new DeferredParts(ctx, this); this.snapshots = new DeviceSnapshots(ctx, this, this.#unloaded); }
  releaseCaches(machineId: string): void {
    this.readingThreads.clear();
    rightPanel.releaseMachine(machineId || null);
  }
  get openTarget(): ThreadId | null { return this.#openTarget; }

  /** One read for the client in hand: null once it changed meanwhile, or from an older core, which keeps its own checks. */
  async #read<M extends 'threads.capabilities' | 'drafts.images' | 'threads.previewAccountSwitch' | 'threads.stats'>(method: M, params: RpcParams<M>): Promise<RpcResult<M> | null> {
    const client = this.ctx.client, generation = this.ctx.clientGeneration;
    if (!client) return null;
    try {
      const value = await client.call(method, params);
      return this.ctx.currentClient(client, generation) ? value : null;
    } catch (error) {
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) return null;
      throw error;
    }
  }

  /** What a thread, or a draft's first prompt on this choice, may carry. */
  capabilities(threadId: ThreadId) { return this.#read('threads.capabilities', { threadId }); }
  draftImages(params: RpcParams<'drafts.images'>) { return this.#read('drafts.images', params); }
  previewAccountSwitch(threadId: ThreadId, accountId: string) { return this.#read('threads.previewAccountSwitch', { threadId, accountId }); }
  /** The whole thread's compactions and prompts for the context popup; null from a core that predates `threads.stats`. */
  stats(threadId: ThreadId) { return this.#read('threads.stats', { threadId }); }

  async recoverTurn(threadId: ThreadId, turnId: string, action: 'resume' | 'discard'): Promise<void> {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return;
    try {
      const turn = await client.call('turns.recover', { threadId, turnId, action });
      if (this.ctx.currentClient(client, generation)) this.upsertTurn(threadId, turn);
    } catch (error) {
      if (this.ctx.currentClient(client, generation) && this.openThread?.id === threadId) this.ctx.fail(error);
    }
  }

  /** The conversation to restore when returning to Chat from Agents. */
  lastChatThreadId: ThreadId | null = null;

  /** Agent and team threads open on Agents. Other threads open in Chat. */
  pageOf(thread: Pick<ThreadSummary, 'agentSessionId' | 'teamId'>): 'chat' | 'agents' {
    return onBotsPage(thread) ? 'agents' : 'chat';
  }

  invalidateNavigation(navigate = true): number {
    if (navigate) this.navigationGeneration++;
    this.#openTarget = null;
    this.#preview = null;
    this.preloads.cancelRepair();
    this.#olderGeneration++;
    this.loadingOlder = false;
    this.newer.reset();
    this.loadingThreadId = null;
    this.loadingBytes = null;
    this.ctx.store.messageSearchJump = null;
    return ++this.openGeneration;
  }

  rememberReadingThread(): void {
    const thread = this.openThread;
    // A bare row whose page never came holds nothing (navigation clears `loadingThreadId` before this runs): reopened, it loads.
    if (!thread || (thread.messages.length === 0 && this.#unloaded.has(thread.id))) return;
    const id = thread.id;
    const copy = (held: Thread) => this.timelineRows.get(held)?.rows.hasRows ? held : $state.snapshot(held) as Thread;
    const settle = () => this.openThread?.id !== id && this.preloads.waitingThreadId !== id;
    const compacted = this.readingWeights.compacted;
    if (compacted) {
      this.readingThreads.remember(id, { ...thread, messages: compacted.messages }, compacted.bytes, copy, settle);
    } else if (!this.readingThreads.defer(thread, this.readingWeights.bytes, held => readingPage(this.ctx, held), copy, settle)) return;
    this.snapshots.schedule(id);
  }

  #unreadCount = $derived(this.threads.filter((t) => t.unread).length);
  get unreadCount(): number {
    return this.#unreadCount;
  }

  get busy(): boolean {
    const status = this.openThread?.status;
    return status !== undefined && threadActive(status);
  }

  /** One pass over the rows per change of a project, flag or the list itself; a load tick is none of those. */
  #byProject = $derived(threadsByProject(this.threads));
  /** A project's listed conversations; with `snoozed`, those put off until later instead, soonest back first. */
  threadsOf(projectId: ProjectId, snoozed = false): ThreadSummary[] {
    return (snoozed ? this.#byProject.snoozed : this.#byProject.groups).get(projectId) ?? [];
  }

  #workingChildren = $derived(workingChildren(this.threads));
  /** The thread's delegated agents still at work or asking the user; null when none is. */
  subagents(threadId: ThreadId): WorkingChildren | null { return mergeWorkingChildren(this.#workingChildren.get(threadId) ?? null, this.rowOf(threadId)?.remoteSubagents ?? null); }

  /** The owning core projects local and remote children even when another conversation is open. */
  subagentQuestions(threadId: ThreadId): NonNullable<ThreadSummary['subagentQuestions']> { return this.rowOf(threadId)?.subagentQuestions ?? []; }
  /** A question or PR watch alone does not hold a move once the child's turn ends. */
  moveBlocked(threadId: ThreadId): boolean {
    const children = this.#workingChildren.get(threadId);
    return children !== undefined && children.count > (children.watching ?? 0);
  }

  /** Compacts the open thread; the compaction turn's id once the core started it, null when it refused (the store shows why). */
  async compact(): Promise<string | null> {
    const thread = this.openThread;
    if (!thread) return null;
    let started: string | null = null;
    await this.ctx.command('threads.compact', { threadId: thread.id, expectedSelectionVersion: thread.selectionVersion ?? 0 }, turn => { started = turn.id; });
    return started;
  }

  /**
   * Edit a sent message: it and everything after it leave the thread, on the
   * core and on screen, and what it held comes back for the composer to fill
   * itself with. The thread must be idle: the caller stops a running turn
   * first, and a refusal is shown like any other and answers null. `threadId`
   * defaults to the open thread. `images` says the prompt replacing it carries
   * some, which the core refuses before cutting when the model left cannot read them.
   * `keep` (`/undo`): the core holds what it removed for `unrewind`.
   */
  rewind(messageId: MessageId, threadId: ThreadId | undefined = this.openThread?.id, images = false, keep = false): Promise<RewoundMessage | null> {
    return threadId && this.ctx.client ? rewindThread(this.ctx, messageId, threadId, images, keep) : Promise.resolve(null);
  }

  /** `/undo` taken back: what a rewind with `keep` removed, `messageId` on, and its files (`rewind.ts`). */
  unrewind(messageId: MessageId, threadId: ThreadId): Promise<ThreadUnrewind | null> { return unrewindThread(this.ctx, messageId, threadId); }

  /**
   * A new thread holding this one's history up to and including `messageId`,
   * opened once the core made it. `worktree` puts it in a git worktree of its
   * own, as a new thread's worktree switch does. `threadId` defaults to the
   * open thread. Answers null on a refusal, which is shown.
   */
  async fork(messageId: MessageId, options: { worktree?: boolean } = {}, threadId: ThreadId | undefined = this.openThread?.id): Promise<ThreadSummary | null> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client || !threadId) return null;
    const generation = this.openGeneration;
    try {
      const summary = await client.call('threads.fork', { threadId, messageId, worktree: options.worktree === true });
      if (!this.ctx.currentClient(client, clientGeneration)) return null;
      this.upsertThread(summary);
      if (this.ctx.currentNavigation(client, generation)) await this.ctx.store.open(summary.id);
      return summary;
    } catch (error) {
      if (this.ctx.currentNavigation(client, generation)) this.ctx.fail(error);
      return null;
    }
  }

  async forkSideQuestion(threadId: ThreadId, requestId: string): Promise<ThreadSummary | null> {
    const client = this.ctx.client;
    if (!client) return null;
    try {
      const summary = await client.call('threads.btw.fork', { threadId, requestId });
      if (this.ctx.client !== client) return summary;
      this.upsertThread(summary);
      if (this.openThread?.id === threadId) await this.ctx.store.open(summary.id);
      return summary;
    } catch (error) {
      if (this.ctx.client === client) this.ctx.fail(error);
      return null;
    }
  }

  async mergeBack(threadId: ThreadId, summary: string, requestId: string) {
    const client = this.ctx.client;
    const generation = this.ctx.clientGeneration;
    if (!client) return null;
    try {
      const receipt = await client.call('threads.mergeBack', { threadId, summary, requestId });
      return this.ctx.currentClient(client, generation) ? receipt : null;
    } catch (error) {
      if (this.ctx.currentClient(client, generation) && this.openThread?.id === threadId) this.ctx.fail(error);
      return null;
    }
  }

  /** The thread as `threads.rewind` left it, over every copy this client holds. */
  applyRewound(thread: Thread): void {
    this.upsertThread(summaryOf(thread)); this.ctx.positions.note(thread.id, thread.messages, thread.messageOffset);
    // A cached visit holds the removed messages: the next open reads the thread again.
    this.readingThreads.forget(thread.id);
    for (const held of this.threadSnapshots(thread.id)) {
      delete held.messagesFrom;
      delete held.messagesSync;
      delete held.messagesAfter;
      Object.assign(held, structuredClone(thread));
    }
  }

  /**
   * `message.truncated`: `messageId` and what follows it left the thread,
   * whichever client asked. A copy that holds the message drops it and the
   * rest; one whose window starts after it can vouch for nothing it holds and
   * reads the thread again. A copy that already applied the rewind holds none
   * of it and has nothing to do.
   */
  truncate(threadId: ThreadId, messageId: MessageId): void {
    this.readingThreads.forget(threadId);
    let stale = false;
    for (const thread of this.threadSnapshots(threadId)) {
      const index = lastIndexById(thread.messages, messageId);
      if (index < 0) {
        if (thread.messagesBefore !== null || this.ctx.positions.hasGap(thread)) stale = true;
        continue;
      }
      const gone = new Set(thread.messages.slice(index).map((message) => message.turnId));
      thread.messages.splice(index);
      const kept = new Set(thread.messages.map((message) => message.turnId));
      thread.turns = thread.turns.filter((turn) => kept.has(turn.id) || !gone.has(turn.id));
    }
    if (stale) void this.reload(threadId);
  }

  /** `message.restored`: a copy that does not hold `messageId` yet reads the thread again. */
  restored(threadId: ThreadId, messageId: MessageId): void {
    this.readingThreads.forget(threadId);
    if ([...this.threadSnapshots(threadId)].some(thread => lastIndexById(thread.messages, messageId) < 0)) void this.reload(threadId);
  }

  reload(threadId: ThreadId): Promise<void> { return reloadThreadPage(this.ctx, threadId); }

  /** The newest visit subscribes before leaving. A `listed` open shares its row with the list read. */
  async open(threadId: ThreadId, navigate = true, options: { requests?: boolean; liveCreation?: boolean; listed?: boolean; restored?: boolean; match?: { messageId: MessageId; query: string } } = {}): Promise<void> {
    const s = this.ctx.store;
    // A connection back without reading this conversation again (`caughtUp`) shows a copy that may predate the gap: it is read.
    const current = s.connection !== 'ready' || s.caughtUp;
    if (options.match && current && this.openThread?.id === threadId && this.openThread.messages.some(message => message.id === options.match!.messageId)) {
      if (navigate) s.page = this.pageOf(this.openThread);
      publishSearchJump(s, this.openThread, options.match); return;
    }
    const { delegation, client } = this.ctx;
    if (!client && !s.startupListPainted) return;
    const preview = this.#preview && this.#preview.generation === this.openGeneration && this.openThread?.id === this.#preview.threadId ? this.#preview : null;
    const generation = this.invalidateNavigation(navigate);
    this.#openTarget = threadId;
    if (!client || s.connection !== 'ready') { this.loadingThreadId = null; this.#openOffline(threadId, navigate); return; }
    // An answer that lands after the link dropped predates the gap: it does not catch the next connection up.
    const readEpoch = this.ctx.connection.readEpoch;
    const newest = (): boolean => this.ctx.currentNavigation(client, generation);
    const retire = () => retireThreadOpen(this.ctx, client, threadId, newest);
    const previousThread = preview ? preview.previous : this.openThread;
    const previousAllowed = preview?.previousAllowed ?? this.ctx.connection.startup.pageStillAllowed(previousThread?.id);
    // A search hit needs the page around its message; other opens can take over a press's page or held copy.
    const memory = options.match ? undefined : this.preloads.held(threadId);
    const preloaded = options.match ? null : this.preloads.claim(threadId, client, memory);
    const ready = preloaded?.thread;
    let snapshot = !memory && !ready ? preloaded?.snapshot?.page : undefined;
    if (snapshot && !this.snapshots.accept(snapshot)) snapshot = undefined;
    let held = memory ?? snapshot;
    const deselect = this.openThread?.id !== threadId && s.delegationSelectedAgentId && s.delegationSelectedAgentId !== threadId;
    // Paint a recent visit in this task. Its revalidation and subscription can
    // take a whole network round trip without holding the reader's text back.
    const row = this.rowOf(threadId);
    // Opening acknowledges the sidebar dot before the page lands. Keep its
    // boundary on this machine, including when a cached page paints first.
    if (!options.match && row?.unread && row.firstUnreadMessageId) {
      const place: ReadingPosition = this.readingPositions.get(threadId) ?? { pinned: true, top: 0, heights: new Map() };
      place.firstUnreadMessageId ??= row.firstUnreadMessageId;
      this.readingPositions.set(threadId, place);
    }
    if (ready && preloaded) {
      const { opened: _opened, ...preview } = ready;
      const base = preloaded.base;
      if (base) resumedPage(base, preview, preloaded.proofFirst);
      const metadata = preloaded.summaryRead.preview([summaryOf(preview)], this.threads).find(item => item.id === threadId);
      if (metadata) Object.assign(preview, metadata);
      this.#unloaded.delete(threadId);
      this.#show(preview, navigate);
    } else if (held) held = this.#showHeld(held, navigate, row);
    else if (row) this.#showSummary(row, navigate);
    const local = !options.match && !ready && !held ? (preloaded?.snapshot?.read ?? (this.snapshots.mayHold(threadId) ? this.snapshots.read(threadId) : undefined)) : undefined;
    // The device's own copy is still being read: the chat shows the page on its way, not a blank one under the title.
    this.loadingThreadId = ready || held ? null : threadId;
    this.loadingBytes = this.loadingThreadId ? preloaded?.progress ?? null : null;
    const deselected = deselect ? s.selectDelegatedAgent(null) : Promise.resolve();
    let loaded = false;
    const summaryRead = preloaded?.summaryRead ?? this.ctx.threadReads.begin(threadId, !options.listed);
    let requests: ReturnType<typeof openThreadRequests> | undefined;
    try {
      const previous = this.subscribedThreadId;
      // Send reads together so the timeline and request cards share one round trip.
      const bundled = s.core?.features?.threadSnapshots === true;
      // A claimed press left the previous thread, the unread mark and the requests to this open.
      const ask = preloaded ?? askPage(this.ctx, this, client, threadId, held,
        { ...(previous && previous !== threadId && previous !== delegation.delegationSubscribedThreadId ? { previous } : {}), ...(options.requests === false ? { requests: false } : {}), markRead: true }, newest, undefined, options.match?.messageId);
      const { subscribed, fetched } = ask;
      if (preloaded?.idlePreview && !ready && !held) {
        paintWhileFetching(preloaded.idlePreview, fetched, newest, page => {
          this.#unloaded.delete(threadId); held = this.#showHeld(page, navigate, this.rowOf(threadId));
          this.loadingThreadId = null; this.loadingBytes = null; return true;
        });
      }
      // A late device read must neither replace the idle preview nor restart its loading bar.
      paintWhileFetching(local, fetched, () => !held && newest(), page => {
        if (!this.snapshots.accept(page)) return false;
        snapshot = page;
        this.#unloaded.delete(threadId);
        held = this.#showHeld(page, navigate, this.rowOf(threadId));
        this.loadingThreadId = null; this.loadingBytes = null; return true;
      }, () => {
        if (loaded) return;
        this.loadingThreadId = threadId;
        this.loadingBytes = preloaded?.progress ?? null;
      });
      requests = openThreadRequests(this.ctx, client, threadId, fetched, preloaded, bundled, options.requests !== false);
      await (subscribed ?? fetched);
      if (!newest()) {
        // A newer click took over while this one was in flight. Its own thread
        // is the one the socket keeps, so this subscription goes back.
        await retire();
        return;
      }
      const { opened: _opened, ...thread } = await fetched;
      if (!newest()) { await retire(); return; }
      // What events said of the thread while it was read, newer than this answer.
      const heard = { ...summaryRead.changes.get(threadId), ...summaryRead.patches.get(threadId) };
      const listed = summaryRead.apply([summaryOf(thread)], this.threads).find(row => row.id === threadId);
      // A newer read owns the row (a reconnect's list): the held row may predate the gap, as a turn
      // that ended offline still running, so this answer stands with only what was heard since.
      const metadata = summaryRead.deferred ? heard : listed;
      if (metadata) Object.assign(thread, metadata);
      this.upsertThread(summaryOf(thread));
      this.subscribedThreadId = threadId;
      // A thread already left that the core will not let go of costs a few
      // events, not the open of this one.
      const unsubscribed: Promise<unknown> = (!bundled || preloaded) && previous && previous !== threadId && previous !== delegation.delegationSubscribedThreadId && previous !== this.preloads.waitingThreadId
        ? client.call('threads.unsubscribe', { threadId: previous }).catch(() => undefined)
        : Promise.resolve();
      this.ctx.composer.settle(threadId);
      // The proof only vouches for the base actually sent with the request.
      const base = preloaded ? preloaded.base : snapshot ? undefined : held;
      const repair = this.preloads.revalidate(client, thread, base, snapshot !== undefined || this.ctx.connection.startup.hasProvisionalPage(threadId), ask.around, ask.proofFirst, newest, previousThread?.id !== threadId);
      if (repair) {
        if (!await repair) { if (!newest()) await retire(); return; }
        // Events heard while the history was repaired (a turn stopped elsewhere) reached the row, newer than this answer.
        const heard = this.rowOf(threadId);
        if (heard) patchFields(thread, heard);
      }
      if (options.liveCreation && this.openThread?.id === threadId) mergeCreationSnapshot(thread, this.openThread);
      this.#unloaded.delete(threadId);
      if (options.match) publishSearchJump(s, thread, options.match);
      const shown = this.openThread?.id === threadId && (ready || held) ? this.openThread : held;
      if (shown && thread.messagesAfter === undefined) delete shown.messagesAfter;
      this.#show(shown ? reconcileThread(shown, thread) : thread, navigate, true);
      this.ctx.connection.startup.confirmedPage(threadId);
      this.preloads.done(preloaded);
      loaded = true;
      this.ctx.connection.opened(readEpoch);
      this.loadingThreadId = null; this.loadingBytes = null;
      this.ctx.connection.startup.note(threadId, false);
      this.snapshots.schedule(threadId);
      await requests.apply(newest, unsubscribed);
      if (!newest()) return;
      if (options.requests !== false) this.ctx.requests.readChildren(client, threadId);
      await markThreadOpened(client, thread, newest, () => {
        this.threads = this.threads.map(t => t.id === threadId ? { ...t, unread: false } : t);
        this.ctx.connection.startup.changed();
      });
    } catch (error) {
      if (newest()) {
        this.#openTarget = null;
        if (!loaded && threadGone(error)) {
          if (previousThread && previousAllowed() && previousThread.id !== threadId && summaryRead.changes.get(previousThread.id) !== null) {
            this.#show(previousThread, preview ? false : navigate);
            if (preview) s.page = preview.page;
          } else {
            this.openThread = null;
            if (previousThread && !options.restored) s.startDraft(previousThread.projectId, { refresh: false });
            else if (preview) { s.draft = preview.draft; s.page = preview.page; }
          }
          // Rollback can remember the rejected target: discard it afterwards.
          this.readingThreads.forget(threadId);
          this.readingPositions.delete(threadId);
        }
        // A thread a copy here showed before hello (`restored`), gone on the machine, leaves quietly. The machine went while the thread opened: it shows offline, and the reconnect opens it again.
        if (!(options.restored && !loaded && threadGone(error)) && !((wasDropped(error) || wasClosed(error)) && s.connection !== 'ready')) this.ctx.fail(error);
      }
      await retire();
    } finally {
      this.preloads.done(preloaded);
      summaryRead.cancel();
      requests?.cancel();
      if (newest()) { this.loadingThreadId = null; this.loadingBytes = null; }
      await deselected;
    }
  }
  /** A plain visit becomes a new proxy on screen that does not write through to it: later changes go to what this answers. */
  previewAgentThread(threadId: ThreadId): (() => void) | undefined {
    const held = this.preloads.held(threadId);
    const previous = this.openThread;
    if (!held?.agentSessionId || previous?.id === threadId) return undefined;
    const previousAllowed = this.ctx.connection.startup.pageStillAllowed(previous?.id);
    const s = this.ctx.store;
    const page = s.page;
    const draft = s.draft;
    const generation = this.invalidateNavigation();
    this.#preview = { threadId, generation, previous, page, draft, previousAllowed };
    const shown = this.#showHeld(held, true, this.rowOf(threadId));
    this.preloads.replaceHeld(threadId, held, shown);
    return () => {
      if (this.openGeneration !== generation || this.openThread?.id !== threadId) return;
      if (this.#preview?.generation === generation) this.#preview = null;
      this.rememberReadingThread();
      if (previous && previousAllowed()) this.#show(previous, false);
      else { this.openThread = null; s.draft = draft; }
      s.page = page;
    };
  }

  #showHeld(held: Thread, navigate: boolean, row?: ThreadSummary): Thread {
    this.#show(row && this.ctx.connection.startup.canOverlaySummary(held.id) ? patchFields(held, row) : held, navigate);
    if (this.ctx.store.offlineCopy) this.ctx.connection.startup.note(held.id, true); // Painted from the copy: read-only until the machine's page.
    const shown = this.openThread;
    if (!shown || Object.is(shown, held) || shown.id !== held.id) return held; // Object.is: a proxy of `held` is another object, without `===`'s dev warning.
    this.readingThreads.replace(held.id, held, shown);
    return shown;
  }
  /** Select the history synchronously; network work never owns navigation. */
  #show(thread: Thread, navigate: boolean, refreshTrace = false): void {
    const s = this.ctx.store;
    if (this.openThread?.id !== thread.id) this.#leaveFor(thread.id);
    this.openThread = thread;
    this.readingThreads.visited(thread.id);
    this.timelineRows.prepare(this.openThread);
    if (navigate) {
      s.page = this.pageOf(thread);
      s.sidebarOpen = false;
      if (thread.projectId) this.ctx.projects.rememberProject(thread.projectId);
      if (s.page === 'chat') this.lastChatThreadId = thread.id;
    }
    showThreadTrace(this.ctx, thread.id, refreshTrace);
    this.ctx.connection.startup.changed();
  }

  #showSummary(row: ThreadSummary, navigate: boolean): void {
    this.ctx.connection.startup.provisionalSummary(row.id);
    this.#unloaded.add(row.id);
    this.#show({ ...row, messages: [], turns: [], commands: [], messagesBefore: null }, navigate);
  }
  restoreStartup(threadId: ThreadId, page?: Thread): boolean {
    const row = this.rowOf(threadId) ?? (page && this.ctx.store.startupHistory.find(row => row.id === threadId));
    if (!row || row.incognito || row.incognitoParent || this.pageOf(row) !== 'chat') return false;
    if (page) {
      this.#unloaded.delete(threadId);
      this.#showHeld(page, false, row);
    } else this.#showSummary(row, false);
    return true;
  }
  clearStartup(): void {
    if (this.openThread) this.#unloaded.delete(this.openThread.id);
    this.openThread = null;
    this.readingThreads.clear();
  }

  /** What the thread on screen leaves behind when `next` replaces it, online or not. */
  #leaveFor(next: ThreadId): void {
    const s = this.ctx.store;
    const { delegation } = this.ctx;
    this.parts.leave();
    this.rememberReadingThread();
    this.ctx.drafts.park();
    s.draft = null;
    this.loadingOlder = false;
    delegation.delegationEpoch++;
    delegation.delegationConfigureEpoch++;
    s.delegation = null;
    s.delegationLoading = false;
    s.delegationSaving = false;
    s.delegationError = null;
    this.leaveArchived(next);
    this.ctx.requests.keepRequestsOf(next);
  }

  /**
   * A machine that dropped keeps its rows, and one of them still opens: the
   * timeline this client last read, this device's page of it or the bare row,
   * so a prompt can wait in the composer's queue until the machine is back.
   * Nothing is asked of the core; the reconnect reopens it and fetches the rest.
   */
  #openOffline(threadId: ThreadId, navigate: boolean): void {
    const s = this.ctx.store;
    const row = this.rowOf(threadId) ?? s.startupHistory.find(t => t.id === threadId);
    const readKept = () => this.snapshots.readOffline(threadId, () => this.openThread?.id === threadId && this.#unloaded.delete(threadId), page => this.#showHeld(page, false, this.rowOf(threadId) ?? row));
    if (this.openThread?.id !== threadId) {
      const held = this.readingThreads.get(threadId);
      if (!row && !held) return;
      this.#leaveFor(threadId);
      // A bare row has no messages in hand and says so: nothing above it to page in.
      if (!held && row) { this.#unloaded.add(threadId); this.ctx.connection.startup.provisionalSummary(row.id); }
      this.openThread = held ? { ...held, ...(this.ctx.connection.startup.canOverlaySummary(threadId) ? row : undefined) } : { ...row!, messages: [], turns: [], commands: [], messagesBefore: null };
      if (!held) readKept();
    } else if (row && !this.openThread.messages.length && !this.readingThreads.get(threadId)) {
      // A bare row still being read (the launch copy's): this open took over its navigation, so this read replaces it; one claim applies.
      this.#unloaded.add(threadId);
      readKept();
    }
    showThreadTrace(this.ctx, threadId, false);
    if (navigate) {
      s.page = this.openThread ? this.pageOf(this.openThread) : 'chat';
      s.sidebarOpen = false;
      if (s.page === 'chat' && this.openThread) this.lastChatThreadId = this.openThread.id;
      if (this.openThread?.projectId) this.ctx.projects.rememberProject(this.openThread.projectId);
    }
  }

  /** The cursor above the loaded window, null when the first message is already in hand. */
  get messagesBefore(): MessageId | null {
    return this.openThread?.messagesBefore ?? null;
  }

  /**
   * One page of messages older than the window, prepended in place. Nothing
   * happens without a cursor or while a page is already in flight, and a page
   * that lands on a thread the user has left is dropped. Returns how many
   * messages landed, so the caller can put their height back into `scrollTop`.
   */
  async loadOlder(): Promise<number> {
    const client = this.ctx.client;
    const open = this.openThread;
    if (!client || !open) return 0;
    const cursor = open.messagesBefore;
    if (cursor === null || this.loadingOlder) return 0;
    this.loadingOlder = true;
    const generation = ++this.#olderGeneration;
    const navigation = this.openGeneration;
    const current = () => generation === this.#olderGeneration && this.ctx.currentNavigation(client, navigation);
    try {
      const page = this.ctx.positions.noted(open.id, await client.call('messages.list', { threadId: open.id, before: cursor, maxBytes: READING_PAGE_BYTES, ...lightPage(this.ctx) }));
      const still = this.openThread;
      if (!current() || !still || still.id !== open.id || still.messagesBefore !== cursor) return 0;
      const known = new Set(still.messages.map((m) => m.id));
      const older = page.messages.filter((m) => !known.has(m.id));
      still.messages.unshift(...older);
      const knownTurns = new Set(still.turns.map((turn) => turn.id));
      // Older turns go first, as in the journal: the last one is the latest turn.
      still.turns.unshift(...(page.turns ?? []).filter((turn) => !knownTurns.has(turn.id)));
      still.messagesBefore = page.before;
      return older.length;
    } catch (error) {
      if (current()) this.ctx.fail(error);
      return 0;
    } finally {
      if (current()) this.loadingOlder = false;
    }
  }

  /** Hydrate only a card the reader opened (`store/deferred-parts.ts`). */
  loadToolOutput(threadId: ThreadId, messageId: MessageId, toolId: string): Promise<void> { return this.parts.toolOutput(threadId, messageId, toolId); }
  acquireToolOutput(threadId: ThreadId, messageId: MessageId, toolId: string, load = true) { return this.parts.acquireToolOutput(threadId, messageId, toolId, load); }
  loadMessageAttachment(threadId: ThreadId, messageId: string, partIndex: number): Promise<string | null> { return this.parts.attachment(threadId, messageId, partIndex); }
  loadThinking(threadId: ThreadId, messageId: MessageId, partIndex: number): Promise<void> { return this.parts.thinking(threadId, messageId, partIndex); }

  async createThread(input: {
    projectId: ProjectId;
    providerId: ProviderId;
    accountId: string;
    title?: string;
    permissionMode?: PermissionMode;
    model?: string;
    effort?: string | null;
    speed?: string | null;
    worktree?: { branch?: string };
    incognito?: boolean;
    preparationId?: string;
    subscribe?: boolean;
  }, options: { navigate?: boolean } = {}): Promise<ThreadSummary | null> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return null;
    const generation = this.openGeneration;
    try {
      const summary = await createWithPreparation(client, input, () => this.ctx.currentClient(client, clientGeneration));
      if (!this.ctx.currentClient(client, clientGeneration)) return null;
      this.upsertThread(summary);
      if (options.navigate !== false && this.ctx.currentNavigation(client, generation)) await this.ctx.store.open(summary.id);
      return summary;
    } catch (error) {
      if (this.ctx.currentNavigation(client, generation)) this.ctx.fail(error);
      return null;
    }
  }

  async update(
    threadId: ThreadId,
    patch: Omit<RpcParams<'threads.update'>, 'threadId'>
  ): Promise<boolean> {
    return (await this.updateRow(threadId, client => client.call('threads.update', { threadId, ...patch }))) !== null;
  }

  async setPermissionMode(mode: PermissionMode): Promise<void> {
    const open = this.openThread;
    if (!open) return;
    await this.ctx.store.update(open.id, { permissionMode: mode });
  }

  async rename(threadId: ThreadId, title: string): Promise<void> {
    const clean = title.trim();
    if (clean.length === 0) return;
    await this.ctx.store.update(threadId, { title: clean });
  }

  /** The agent's own title for the thread, asked again. The menu item is out while it runs. */
  async retitle(threadId: ThreadId): Promise<void> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client || this.retitling.includes(threadId)) return;
    this.retitling = [...this.retitling, threadId];
    try {
      const summary = await client.call('threads.retitle', { threadId });
      if (this.ctx.currentClient(client, clientGeneration)) this.#applyThreadRow(threadId, summary);
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
    } finally {
      if (this.ctx.currentClient(client, clientGeneration)) this.retitling = this.retitling.filter((id) => id !== threadId);
    }
  }

  async pin(threadId: ThreadId, pinned?: boolean, menuRow?: ThreadSummary): Promise<void> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return;
    try {
      // Apply earlier rows before the menu or shortcut reads the flag and flips it locally.
      client.flushRows?.();
      const shown = [this.rowOf(threadId), this.openThread?.id === threadId ? this.openThread : null];
      const next = pinned ?? !(shown[0] ?? shown[1] ?? menuRow)?.pinned;
      const summary = await pinWhile(shown, next, () => client.call('threads.pin', { threadId, pinned: next }));
      if (!this.ctx.currentClient(client, clientGeneration)) return;
      this.upsertThread(summary);
      const open = this.openThread;
      if (open && open.id === threadId) open.pinned = summary.pinned;
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
    }
  }

  /**
   * The owner accepts the contact mail that holds this thread
   * (`Thread.contactHold`), so its turns run again. Resolves whether the core
   * took it; a refusal is reported like any failed action.
   */
  async trustContactHistory(threadId: ThreadId): Promise<boolean> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('threads.trustContactHistory', { threadId });
      // The core announces the cleared hold before it answers; clearing it here
      // again would erase a hold a letter set in between.
      return this.ctx.currentClient(client, clientGeneration);
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
      return false;
    }
  }

  /**
   * The thread and its sub-threads into another project. The core answers
   * the row in its new place, or with `pendingMove` while its turn runs, and
   * tells every other client with `thread.updated`; the sidebar moves the row
   * from either.
   */
  async move(threadId: ThreadId, projectId: ProjectId, stopBackground?: boolean): Promise<ThreadSummary | null> {
    return this.updateRow(threadId, client => client.call('threads.move', { threadId, projectId, ...(stopBackground === undefined ? {} : { stopBackground }) }));
  }

  /** The move waiting for the turn to end goes; the thread stays where it is. */
  async cancelMove(threadId: ThreadId): Promise<ThreadSummary | null> {
    return this.updateRow(threadId, client => client.call('threads.moveCancel', { threadId }));
  }

  moveToMachine(threadId: ThreadId, coreId: string, projectId: ProjectId): Promise<ThreadSummary | null> {
    return this.updateRow(threadId, client => client.call('threads.moveToMachine', { threadId, coreId, projectId }));
  }

  cancelMachineMove(threadId: ThreadId): Promise<ThreadSummary | null> {
    return this.updateRow(threadId, client => client.call('threads.moveMachineCancel', { threadId }));
  }

  private async updateRow(threadId: ThreadId, call: (client: NonNullable<typeof this.ctx.client>) => Promise<ThreadSummary>): Promise<ThreadSummary | null> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return null;
    try {
      const summary = await call(client);
      if (!this.ctx.currentClient(client, clientGeneration)) return null;
      this.#applyThreadRow(threadId, summary);
      return summary;
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
      return null;
    }
  }

  #applyThreadRow(threadId: ThreadId, summary: ThreadSummary): void {
    this.upsertThread(summary);
    const open = this.openThread;
    if (open && open.id === threadId) patchFields(open, summary);
  }

  async archive(threadId: ThreadId, onlyIfIdle = false): Promise<void> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return;
    const navigationGeneration = this.openGeneration;
    try {
      const archived = await archiveWhile(() => this.threads, threadId, client.call('threads.archive', { threadId, archived: true, ...(onlyIfIdle ? { onlyIfIdle: true } : {}) }), (row) => this.ctx.projects.keepActivity(row));
      if (!this.ctx.currentClient(client, clientGeneration)) return;
      this.ctx.threadReads.change(threadId, null);
      this.threads = this.threads.filter((t) => t.id !== threadId);
      this.ctx.requests.dropRequestsOf(threadId);
      if (this.openThread?.id === threadId && this.openGeneration === navigationGeneration) this.ctx.store.startDraft(this.openThread.projectId, { refresh: false });
      this.forgetThread(threadId, archived);
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
    }
  }

  async removeThread(threadId: ThreadId): Promise<boolean> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return false;
    try {
      await client.call('threads.remove', { threadId });
      if (!this.ctx.currentClient(client, clientGeneration)) return false;
      await this.removed(threadId);
      return true;
    } catch (error) {
      if (!this.ctx.currentClient(client, clientGeneration)) return false;
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) {
        this.ctx.store.error = strings.sidebar.deleteUnavailable;
      } else if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
      return false;
    }
  }

  async restoreDeletedThread(threadId: ThreadId): Promise<ThreadSummary | null> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client) return null;
    try {
      const summary = await client.call('threads.restore', { threadId });
      if (!this.ctx.currentClient(client, clientGeneration)) return null;
      this.upsertThread(summary);
      return summary;
    } catch (error) { if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error); return null; }
  }

  /** Applied to this machine only, for both RPC answers and removal events. */
  async removed(threadId: ThreadId): Promise<void> {
    this.ctx.threadReads.change(threadId, null);
    const s = this.ctx.store;
    const openingOther = this.loadingThreadId !== null && this.loadingThreadId !== threadId;
    this.threads = this.threads.filter(t => t.id !== threadId);
    this.ctx.connection.startup.changed();
    forgetArchivedThread(s, threadId);
    this.ctx.requests.dropRequestsOf(threadId);
    if (this.#openTarget === threadId) { this.openGeneration++; this.#openTarget = null; }
    if (s.delegationThread?.id === threadId) s.delegationThread = null;
    if (this.openThread?.id === threadId && !openingOther) s.startDraft(this.openThread.projectId, { refresh: false });
    this.forgetThread(threadId);
  }

  // -------------------------------------------------------------------------
  // Internals
  // -------------------------------------------------------------------------

  unsubscribe(): Promise<void> {
    return unsubscribeThreads(this.ctx);
  }

  /** The row of `threadId` the list holds, through the id index. */
  rowOf(threadId: ThreadId): ThreadSummary | undefined { return this.#rowIndex.of(this.threads, threadId); }

  upsertThread(summary: ThreadSummary): void {
    this.ctx.threadReads.change(summary.id, summary);
    const row = this.rowOf(summary.id);
    if (row) patchRow(row, keepArchived(row, summary));
    else this.#rowIndex.push(this.threads, summary);
    this.ctx.connection.startup.heard('threads', summary.id);
  }

  /** Drops reading state. An archived conversation keeps its draft for restoration. */
  forgetThread(threadId: ThreadId, archive?: ThreadSummary): void {
    const { store: s, composer } = this.ctx;
    const preservePanel = archive?.archiveReason?.type === 'pr-merged';
    if (archive && !archive.incognito) {
      const input = s.composerStates[threadId];
      if (input && (input.queued.length || preservePanel)) input.paused = true;
    } else delete s.composerStates[threadId];
    if (!preservePanel) {
      composer.previewUndo.delete(s.threadKey(threadId));
      composer.pendingSends.delete(threadId);
      delete composer.staged[threadId];
      rightPanel.forget(s.threadKey(threadId));
    }
    this.readingThreads.forget(threadId);
    this.readingPositions.delete(threadId);
    if (s.terminalShown(threadId)) s.hideTerminal(threadId);
  }

  /** The open thread, archived from another client, stayed on screen with its panel; leaving it lets that go. */
  leaveArchived(next: ThreadId | null): void {
    const left = this.openThread;
    if (left?.archived && left.id !== next) this.forgetThread(left.id, left);
  }

  threadSnapshots(threadId: ThreadId): Thread[] {
    return threadCopies(threadId, this.openThread, this.ctx.store.delegationThread, this.preloads.pages());
  }

  messages(threadId: ThreadId, messageId: string): Message[] {
    return messageCopies(this.threadSnapshots(threadId), messageId);
  }

  invalidateSync(threadId: ThreadId): void {
    for (const thread of this.threadSnapshots(threadId)) {
      this.snapshots.changed(thread);
      delete thread.messagesSync;
    }
  }

  upsertTurn(threadId: ThreadId, turn: Thread['turns'][number]): void {
    for (const thread of this.threadSnapshots(threadId)) {
      this.snapshots.changed(thread);
      const index = lastIndexById(thread.turns, turn.id);
      if (index >= 0) thread.turns[index] = turn;
      else thread.turns.push(turn);
    }
  }
}
