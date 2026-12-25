import { INITIAL_MESSAGE_PAGE, INITIAL_PAGE_BYTES, RpcErrorCode, unreadInterruptionAt, type Thread, type ThreadId, type ThreadSnapshot } from '@boite/contracts';
import type { Client } from '../client';
import { RpcFailure } from '../rpc-error';
import type { StoreContext } from './context';
import type { Preload } from './thread-preload';
import { lightPage, setMessagesAfter } from './reading-pages.svelte';

export interface PreviewOrigin {
  threadId: ThreadId;
  generation: number;
  previous: Thread | null;
  page: StoreContext['store']['page'];
  draft: StoreContext['store']['draft'];
  previousAllowed: () => boolean;
}

/** Read the last page again when the held copies cannot be patched. */
export async function reloadThreadPage(ctx: StoreContext, threadId: ThreadId): Promise<void> {
  const client = ctx.client;
  const generation = ctx.clientGeneration;
  if (!client) return;
  try {
    const fresh = ctx.positions.noted(threadId, await client.call('threads.get', { threadId, limit: INITIAL_MESSAGE_PAGE, maxBytes: INITIAL_PAGE_BYTES, ...lightPage(ctx) }));
    if (!ctx.currentClient(client, generation)) return;
    for (const held of ctx.threads.threadSnapshots(threadId)) {
      held.messages = fresh.messages;
      held.turns = fresh.turns;
      held.messagesBefore = fresh.messagesBefore;
      setMessagesAfter(held, fresh.messagesAfter);
    }
  } catch (error) {
    if (ctx.currentClient(client, generation)) ctx.fail(error);
  }
}

/** The machine has no such thread for this connection, or will not show it: deleted, or not this principal's. */
export function threadGone(error: unknown): boolean {
  return error instanceof RpcFailure && (error.code === RpcErrorCode.NotFound || error.code === RpcErrorCode.Refused);
}

/** A superseded open hands its subscription back unless the newer visit uses it. */
export async function retireThreadOpen(ctx: StoreContext, client: Client, threadId: ThreadId, newest: () => boolean): Promise<void> {
  const { threads, delegation } = ctx;
  if (client === ctx.client && threads.openTarget === null && threads.subscribedThreadId && threads.subscribedThreadId !== threadId) {
    await client.call('threads.subscribe', { threadId: threads.subscribedThreadId, ...ctx.streams.params(threads.subscribedThreadId) }).catch(() => undefined);
  }
  if (client !== ctx.client || (threads.subscribedThreadId !== threadId && delegation.delegationSubscribedThreadId !== threadId && threads.preloads.waitingThreadId !== threadId && (threads.openTarget !== threadId || newest()))) {
    await client.call('threads.unsubscribe', { threadId }).catch(() => undefined);
  }
}

/** Releases the main and delegated subscriptions held by this store. */
export async function unsubscribeThreads(ctx: StoreContext): Promise<void> {
  const { threads } = ctx;
  threads.invalidateNavigation();
  threads.preloads.stop();
  const { store, delegation, client } = ctx;
  const previous = threads.subscribedThreadId;
  const delegated = delegation.delegationSubscribedThreadId;
  delegation.delegationSelectionEpoch++;
  threads.subscribedThreadId = null;
  delegation.delegationSubscribedThreadId = null;
  store.delegationSelectedAgentId = null;
  store.delegationThread = null;
  if (!client || (!previous && !delegated)) return;
  const ids = [...new Set([previous, delegated].filter((id): id is string => id !== null))];
  await Promise.all(ids.map(threadId => client.call('threads.unsubscribe', { threadId }).catch(() => undefined)));
}

/** An idle preview can replace a device copy. A late device read must never undo it. */
export function paintThreadPreviews(
  idle: Promise<Thread | undefined> | undefined, local: Promise<Thread | undefined> | undefined,
  network: Promise<unknown>, newest: () => boolean, paint: (page: Thread, device: boolean) => boolean, onMiss: () => void,
): void {
  let previewed = false;
  paintWhileFetching(idle, network, newest, page => {
    previewed = paint(page, false);
    return previewed;
  });
  paintWhileFetching(local, network, () => !previewed && newest(), page => paint(page, true), onMiss);
}

/** The device can fill the summary unless a page or an authoritative refusal arrived first. */
function paintWhileFetching(local: Promise<Thread | undefined> | undefined, network: Promise<unknown>, newest: () => boolean, paint: (page: Thread) => boolean, onMiss?: () => void): void {
  if (!local) return;
  let answered = false;
  let settled = false;
  void network.then(() => { answered = true; settled = true; }, error => {
    settled = true;
    answered = error instanceof RpcFailure && (error.code === RpcErrorCode.NotFound || error.code === RpcErrorCode.Refused);
  });
  void local.then(page => {
    if (answered || !newest()) return;
    if ((!page || !paint(page)) && !settled) onMiss?.();
  }, () => { if (!settled && newest()) onMiss?.(); });
}

/** Open claims the press's reads so events received during the press still win over its snapshot. */
export function openThreadRequests(ctx: StoreContext, client: Client, threadId: ThreadId, fetched: Promise<ThreadSnapshot>, press: Preload | null, bundled: boolean, requested: boolean) {
  const { requests } = ctx;
  if (!requested) {
    press?.permissionRead?.cancel();
    press?.questionRead?.cancel();
  }
  const permission = requested ? press?.permissionRead ?? requests.permissionRead(client, threadId,
    bundled ? () => fetched.then(thread => thread.opened?.permissions ?? []) : undefined) : undefined;
  const question = requested ? press?.questionRead ?? requests.questionRead(client, threadId,
    bundled ? () => fetched.then(thread => thread.opened?.questions ?? []) : undefined) : undefined;
  const secret = requested ? requests.secretRead(client, threadId, () => fetched.then(thread => requests.secretParts(thread))) : undefined;
  const cards = Promise.all([permission?.promise ?? [], question?.promise ?? []]);
  void fetched.catch(() => undefined);
  void cards.catch(() => undefined);
  void secret?.promise.catch(() => undefined);
  return {
    async apply(newest: () => boolean, unsubscribed: Promise<unknown>): Promise<void> {
      const [permissions, questions] = await cards;
      if (!newest()) return;
      permission?.apply(permissions);
      question?.apply(questions);
      const secrets = await secret?.promise;
      await unsubscribed;
      if (newest() && secrets) secret?.apply(secrets);
    },
    cancel() {
      permission?.cancel();
      question?.cancel();
      secret?.cancel();
    }
  };
}

/** Mark only interruptions and unread status that still belong to the current visit. */
export async function markThreadOpened(client: Client, thread: Thread, newest: () => boolean, marked: () => void): Promise<void> {
  const interruptionAt = thread.interruptionReadAt === undefined ? undefined : unreadInterruptionAt(thread);
  if (interruptionAt !== undefined) await client.call('threads.markRead', { threadId: thread.id, interruptionAt });
  if (!newest() || !thread.unread) return;
  await client.call('threads.markRead', { threadId: thread.id });
  if (!newest()) return;
  thread.unread = false;
  marked();
}

/** The workbench trace belongs to the thread on screen. */
export function showThreadTrace(ctx: StoreContext, threadId: ThreadId, refresh: boolean): void {
  const { store, workbench } = ctx;
  if (workbench.tracedThreadId !== threadId) { store.trace = []; store.builds = []; }
  else if (refresh && store.traceWatched) void store.refreshTrace();
  workbench.tracedThreadId = threadId;
}
