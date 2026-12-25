import { ownerThreadSelection, pullRequestAddress, unreadInterruptionAt, type AccountId, type ProviderId, type RpcResult, type ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { promptOrigin } from '../client-preferences.ts';
import { invalidParams, messageOf, refused } from '../errors.ts';
import { requireAgent } from './agentless.ts';
import { ensureThreadCwd } from './cwd.ts';
import { readHeldModel } from './held-model.ts';
import type { ProviderProbe } from '../providers/probe.ts';
import { defaultModel, imageInputModel, nativeMediaOf, needsModelDiscovery, selectionFor } from './selection.ts';
import { LinkedPullRequests } from '../linked-pull-requests.ts';
import { threadCapabilities } from './capabilities.ts';
import { agentShape } from './agent-shape.ts';
import { steerUser } from './user-steering.ts';
import { readThinking, readToolOutput, readToolPart } from './records.ts';
import { readMessageAttachment } from './attachment-read.ts';
import { CreationRequests } from './creation-requests.ts';
import { checkTurnRequest } from './inputs.ts';
import { archiveForPlugin } from './plugin-archive.ts';
import { pluginActor, recordCreator } from '../plugins/actor.ts';
import { trustLetters } from '../contacts/letter-scopes.ts';
import { searchJournalMessages } from '../journal-reads.ts';
import { stopTarget } from '../delegation/composer-results.ts';
import { recoverFolder } from './folder-recovery.ts';
import type { Connection, RpcContext } from '../router.ts';

/**
 * A turn in a folder that is gone gets it back from its branch when it can
 * (`restoreThreadCwd`), and is refused by that folder otherwise. An archived
 * thread keeps its `cwd` when its worktree is removed; restored, its next turn
 * would otherwise start an agent in nothing (the echo driver answered as if all
 * were well). Checked off the event loop, so a share whose host is gone stalls
 * this call only. An archived thread gets its own refusal from `startTurn`.
 */
async function requireCwd(core: Core, threadId: ThreadId): Promise<void> {
  const thread = core.threads.require(threadId);
  if (thread.archived) return;
  // The project's own folder is asked too, beside this turn: gone or put back, every client hears it.
  if (thread.projectId !== null) void core.projects.requireFolder(thread.projectId).catch(() => undefined);
  await ensureThreadCwd(core, thread);
}

/** `12` or `#12`, else null. */
function pullRequestNumber(input: string): number | null {
  const match = /^#?([1-9]\d{0,9})$/.exec(input.trim());
  return match ? Number(match[1]) : null;
}

/**
 * The pull request `boite pr watch` names: a linked one by URL or number, a
 * new URL linked first (which checks it on GitHub), or with nothing named
 * the conversation's only linked one, or its only open one.
 */
async function watchTarget(linked: LinkedPullRequests, threadId: ThreadId, input: string | undefined): Promise<string> {
  const saved = linked.saved(threadId);
  const listed = saved.map(pr => pr.url).join(', ');
  if (input === undefined) {
    const open = saved.filter(pr => pr.state === 'OPEN');
    const only = saved.length === 1 ? saved[0] : open.length === 1 ? open[0] : undefined;
    if (only) return only.url;
    throw refused(saved.length ? `this conversation links several pull requests (${listed}); name the one to watch` : 'this conversation has no linked pull request: run boite pr link <url> first, or name its URL', { field: 'url', expected: 'a pull request URL or number' });
  }
  const number = pullRequestNumber(input);
  if (number !== null) {
    const matches = saved.filter(pr => pr.number === number);
    if (matches.length === 1) return matches[0]!.url;
    throw refused(matches.length ? `several linked pull requests are #${number}; name it by URL` : `no linked pull request is #${number}; name its URL to link and watch it`, { field: 'url', expected: listed || 'a pull request URL' });
  }
  const { url } = pullRequestAddress(input);
  if (!saved.some(pr => pr.url.toLowerCase() === url.toLowerCase())) await linked.link(threadId, url);
  return url;
}

export function registerThreadMethods(core: Core, probe: ProviderProbe): void {
  const creations = new CreationRequests();
  const ownerCreations = new CreationRequests();
  /** `held`: a level or speed asked for the model the thread is already on (`readHeldModel`). */
  async function discover(providerId: ProviderId, accountId: AccountId, model: string | null, effort: string | null, speed: string | null, held = false): Promise<void> {
    const provider = core.providers.require(providerId);
    const account = core.accounts.require(accountId);
    if (account.providerId !== provider.id) throw refused('the account belongs to another provider', { accountId, providerId, accountProviderId: account.providerId });
    if (needsModelDiscovery(provider, accountId, model, effort, speed)) {
      await probe({ providerId, accountId, ...(provider.protocol === 'acp' && model !== null && effort !== null ? { model: selectionFor(provider, accountId, model)?.model.id ?? model } : {}) });
    }
    if (held) await readHeldModel(core, probe, { providerId, accountId, model });
  }
  core.router.register('agent.model', async params => {
    const target = params.effort === undefined ? null : core.journal.getThread(params.target ?? params.threadId);
    if (target !== null && (target.id === params.threadId || target.parentThreadId === params.threadId)) await readHeldModel(core, probe, target);
    return core.threads.agentState.models.request(params);
  });
  core.router.register('threads.btw', async params => {
    requireAgent(core.threads, params.threadId);
    await requireCwd(core, params.threadId);
    return core.threads.sideQuestions.ask(params.threadId, params.question, params.requestId);
  });
  core.router.register('threads.btw.fork', async params => {
    requireAgent(core.threads, params.threadId);
    await requireCwd(core, params.threadId);
    return core.threads.sideQuestions.fork(params.threadId, params.requestId);
  });
  core.router.register('threads.btw.cancel', params => {
    if (typeof params.requestId !== 'string' || !/^[A-Za-z0-9_-]{8,128}$/.test(params.requestId)) throw invalidParams('threads.btw.cancel.requestId: expected 8 to 128 URL-safe characters');
    core.threads.require(params.threadId);
    core.threads.sideQuestions.cancel(params.threadId, params.requestId);
    return { ok: true };
  });
  core.router.register('threads.capabilities', params => threadCapabilities(core, params.threadId));
  core.router.register('drafts.media', ({ providerId, accountId, model }) => {
    const provider = core.providers.require(providerId);
    const account = core.accounts.require(accountId);
    if (account.providerId !== providerId) throw invalidParams('drafts.media.accountId: expected an account of this provider');
    if (model !== null && typeof model !== 'string') throw invalidParams('drafts.media.model: expected a model id or null');
    return nativeMediaOf(core, provider, account.id, model);
  });
  core.router.register('drafts.images', (params, ctx) => {
    const project = core.projects.require(params.projectId);
    const provider = core.providers.require(params.providerId);
    const account = core.accounts.require(params.accountId);
    if (account.providerId !== provider.id) throw invalidParams(`drafts.images.accountId: ${account.id} is an account of ${account.providerId}, not ${provider.id}`, { field: 'accountId', expected: provider.id });
    const thread = params.threadId === undefined ? null : core.threads.require(params.threadId);
    if (thread && thread.projectId !== project.id) throw invalidParams(`drafts.images.threadId: ${thread.id} is a thread of project ${thread.projectId}, not ${project.id}`, { field: 'threadId', expected: project.id });
    for (const field of ['worktree', 'incognito'] as const) {
      if (thread && params[field]) throw invalidParams(`drafts.images.${field}: ${thread.id} already runs in ${thread.cwd}`, { field, expected: 'absent with threadId' });
    }
    if (params.incognito && project.kind !== 'drafts') throw invalidParams(`drafts.images.incognito: ${project.id} is not the drafts project`, { field: 'incognito', expected: 'the drafts project' });
    // A pick for a thread's next prompt goes to the thread's folder, which may be a worktree of the project. A draft
    // of the drafts project starts in a new folder of its own and a worktree draft in a new worktree: neither holds
    // the project folder's untracked pi settings. Until this connection's preparation made that folder, only the
    // first turn's admission there can tell.
    const fresh = params.worktree === true || project.kind === 'drafts';
    const cwd = thread?.cwd ?? (fresh ? core.drafts.reservedFolder(ctx.connection.id, project.id, { worktree: params.worktree === true, incognito: params.incognito === true }) : project.path);
    if (cwd === undefined) return { supported: provider.capabilities.images };
    const model = imageInputModel(core, provider, { accountId: account.id, model: params.model, cwd });
    return { supported: provider.capabilities.images && model?.images !== false };
  });
  core.router.register('threads.previewAccountSwitch', params => {
    const thread = requireAgent(core.threads, params.threadId);
    const account = core.accounts.require(params.accountId);
    return { session: account.id === thread.accountId ? 'unchanged' : core.threads.accountSessions.canResume(thread, account) ? 'resume' : 'fresh' };
  });
  core.router.register('threads.stats', params => {
    core.threads.require(params.threadId);
    return { threadId: params.threadId, ...core.journal.threadStats(params.threadId) };
  });
  core.router.register('threads.agentShape', params => agentShape(core, params.threadId));
  const pullRequests = core.pullRequests;
  const linked = core.linkedPullRequests;
  core.router.register('threads.pullRequestReview', async p => {
    const url = linked.requireLink(p.threadId, p.url), result = await pullRequests.reviews.review(p.threadId, url);
    linked.requireLink(p.threadId, url); return result;
  });
  core.router.register('threads.pullRequestFiles', async p => {
    const url = linked.requireLink(p.threadId, p.url), result = await pullRequests.reviews.files(p.threadId, url, p.page, p.path);
    linked.requireLink(p.threadId, url); return result;
  });
  core.router.register('threads.pullRequests', p => linked.list(p.threadId, p.refresh === true));
  core.router.register('threads.linkPullRequest', p => linked.link(p.threadId, p.url));
  core.router.register('threads.unlinkPullRequest', p => linked.unlink(p.threadId, p.url));
  core.router.register('threads.pullRequest', params => pullRequests.read(params.threadId, params.refresh === true));
  core.router.register('threads.jobWake', p => core.jobWakes.take(p.threadId, p.job, p.text));
  core.router.register('threads.watchPullRequest', async p => core.pullRequestWatches.watch(p.threadId, await watchTarget(linked, p.threadId, p.url)));
  core.router.register('threads.unwatchPullRequest', p => {
    if (p.url === undefined) return core.pullRequestWatches.unwatch(p.threadId);
    const number = pullRequestNumber(p.url);
    const watched = core.pullRequestWatches.of(p.threadId);
    const matches = number === null ? [] : watched.filter(watch => watch.number === number);
    if (number !== null && matches.length !== 1) throw refused(matches.length ? `several watched pull requests are #${number}; name it by URL` : `this conversation does not watch #${number}`, { field: 'url', expected: watched.map(watch => watch.url).join(', ') || 'a watched pull request' });
    return core.pullRequestWatches.unwatch(p.threadId, matches[0]?.url ?? p.url);
  });
  core.router.register('threads.compact', async (params) => {
    await requireCwd(core, params.threadId);
    return core.threads.compact(params.threadId, params.expectedSelectionVersion);
  });
  core.router.register('threads.rewind', (params) => core.threads.rewind(params.threadId, params.messageId, params.images === true, params.keep === true));
  core.router.register('threads.unrewind', (params) => core.threads.unrewind(params.threadId, params.messageId));
  core.router.register('threads.mergeBack', params => core.threads.branching.mergeBack(params));
  core.router.register('threads.fork', (params) => core.threads.fork(params.threadId, params.messageId, params.worktree === true));
  core.router.register('threads.list', (params) => core.threads.list(params));
  core.router.register('threads.archived', ({ projectId }) => core.threads.list({ projectId, includeArchived: true }).filter(thread => thread.archived));
  core.router.register('threads.listChanges', (params, ctx) => core.threads.listLog.answer(params, ctx.connection));
  // This core asks the remote as it prepares the draft.
  core.router.register('drafts.expect', () => ({ ok: true }));
  core.router.register('drafts.prepare', (params, ctx) => core.drafts.prepare(ctx.connection.id, params));
  core.router.register('drafts.release', async (params, ctx) => {
    await core.drafts.release(ctx.connection.id, params.preparationId);
    return { ok: true };
  });
  core.router.register('attachments.begin', (params, ctx) => {
    if (params.threadId !== undefined) core.sharedAccess.assertChunkedUpload(params.threadId);
    return core.attachmentUploads.large.begin(ctx.connection.id, params);
  });
  core.router.register('attachments.append', (params, ctx) => core.attachmentUploads.large.append(ctx.connection.id, params));
  core.router.register('attachments.cancel', async (params, ctx) => {
    await core.attachmentUploads.large.cancel(ctx.connection.id, params.id);
    return { ok: true };
  });
  core.router.register('attachments.upload', (params, ctx) => core.attachmentUploads.upload(ctx.connection.id, params.attachment));
  core.router.register('attachments.release', async (params, ctx) => {
    await core.attachmentUploads.release(ctx.connection.id, params.ids);
    return { ok: true };
  });
  core.router.register('threads.create', async (params, ctx) => {
    const thread = await creations.once(params, async () => {
      // A thread made in a folder that is gone could never run a turn: refused here, by the folder.
      const project = core.projects.require(params.projectId);
      await core.projects.requireFolder(project.id);
      const provider = core.providers.require(params.providerId);
      await discover(provider.id, params.accountId, params.model ?? defaultModel(provider), params.effort ?? null, params.speed ?? null);
      const adopted = await core.drafts.claim(ctx.connection.id, params);
      const made = adopted ?? (params.worktree === undefined ? core.threads.create(params) : await core.threads.createInWorktree(params));
      return recordCreator(core, made, pluginActor(core, ctx.connection.identity));
    }, threadId => core.journal.getThread(threadId));
    if (params.subscribe === true) ctx.connection.subscriptions.add(thread.id);
    return thread;
  });
  core.router.register('threads.createFromPrompt', async (params, ctx) => {
    const thread = await ownerCreations.onceFromPrompt(params, async () => {
      const project = core.projects.find(params.project, 'threads.createFromPrompt', 'project');
      await core.providers.settle();
      const { loaded } = core.providers.list();
      let selection;
      try { selection = ownerThreadSelection(params, project.id, core.journal.listThreads(undefined, { includeArchived: true }), loaded, core.accounts.list()); }
      catch (error) { throw refused(messageOf(error)); }
      return await core.router.dispatch('threads.create', selection, ctx) as RpcResult<'threads.create'>;
    }, id => core.journal.getThread(id));
    const { prompt, clientRequestId } = params;
    const receipt = checkTurnRequest(core.journal, thread.id, prompt, [], [], clientRequestId);
    const turn = receipt.turn ?? await core.router.dispatch('turns.start', { threadId: thread.id, prompt, clientRequestId }, ctx) as RpcResult<'turns.start'>;
    return { thread, turn, project: core.projects.require(thread.projectId).name };
  });
  // Projection queues missing image previews without delaying the snapshot or its subscription.
  core.router.register('threads.get', (params, ctx) => {
    const thread = core.threads.get(params.threadId, params.after, params);
    if (!params.open) return thread;
    ctx.connection.subscriptions.add(params.threadId);
    // Live tool parts, files and pictures reach this socket the way its pages do.
    ctx.connection.transport = { compactTools: params.compactTools, compactToolParts: params.compactToolParts, compactFiles: params.compactFiles, compactImages: params.compactImages };
    ctx.connection.setStreamChannels?.(params.threadId, params.channels);
    if (params.open.previous && params.open.previous !== params.threadId) {
      ctx.connection.subscriptions.delete(params.open.previous);
      ctx.connection.setStreamChannels?.(params.open.previous, undefined);
    }
    if (params.open.markRead) {
      const read = core.threads.markRead(params.threadId, unreadInterruptionAt(thread), true);
      thread.unread = read.unread;
      delete thread.firstUnreadMessageId;
      thread.interruptionReadAt = read.interruptionReadAt ?? thread.interruptionReadAt;
    }
    return { ...thread, opened: params.open.requests === false ? {} : {
      permissions: core.threads.listPermissions(params.threadId), questions: core.threads.listQuestions(params.threadId)
    } };
  });
  core.router.register('messages.list', params => core.threads.messages(params));
  const replaceableSearches = new WeakMap<Connection, AbortController>();
  core.router.register('threads.search', async (params, { connection, signal }) => {
    const query = params.query;
    if (!params.replacePending) return { query, matches: await searchJournalMessages(core.journal.db, params, signal) };
    replaceableSearches.get(connection)?.abort();
    const request = new AbortController();
    replaceableSearches.set(connection, request);
    const stop = signal ? AbortSignal.any([signal, request.signal]) : request.signal;
    try {
      return { query, matches: await searchJournalMessages(core.journal.db, params, stop) };
    } finally {
      if (replaceableSearches.get(connection) === request) replaceableSearches.delete(connection);
    }
  });
  core.router.register('messages.toolOutput', (params) => readToolOutput(core, params));
  core.router.register('messages.toolPart', (params) => readToolPart(core, params));
  core.router.register('messages.thinking', (params) => readThinking(core, params));
  core.router.register('messages.attachment', params => readMessageAttachment(core, params));
  core.router.register('threads.update', async (params) => {
    const thread = requireAgent(core.threads, params.threadId);
    const version = thread.selectionVersion ?? 0;
    if (params.expectedSelectionVersion !== undefined && params.expectedSelectionVersion !== version) return core.threads.update(params);
    // Its account was removed: nothing to discover, and the store says what still changes.
    if (params.accountId === undefined && core.journal.getAccount(thread.accountId) === null) return core.threads.update(params);
    const account = core.accounts.require(params.accountId ?? thread.accountId);
    const provider = core.providers.require(account.providerId);
    const changedModel = account.id !== thread.accountId || (params.model !== undefined && params.model !== thread.model);
    const model = params.model === undefined ? account.id !== thread.accountId ? defaultModel(provider) : thread.model : params.model;
    const effort = params.effort === undefined ? changedModel ? null : thread.effort : params.effort;
    const speed = params.speed === undefined ? changedModel ? null : thread.speed ?? null : params.speed;
    // A mochi's route is its settings': a client's pick outside them would fail every turn after it.
    if (changedModel) core.workforce.resident.assertPick(thread, { ...thread, providerId: provider.id, accountId: account.id, model, effort });
    if (changedModel || effort !== thread.effort || speed !== (thread.speed ?? null)) {
      await discover(provider.id, account.id, model, effort, speed, !changedModel && (params.effort ?? params.speed ?? null) !== null);
    }
    // Discovery can yield to another client's selection; never overwrite that choice with stale metadata.
    return core.threads.update({ ...params, expectedSelectionVersion: params.expectedSelectionVersion ?? version }, true);
  });
  core.router.register('threads.retitle', (params) => core.threads.retitle(params.threadId));
  core.router.register('threads.archive', async (params, { connection }) => {
    const { principal, pluginId } = connection.identity;
    // A plugin's call is always idle-only and named; `archived: false` was refused before this (contracts/access.ts).
    if (principal === 'plugin' && pluginId !== undefined) {
      return archiveForPlugin(core, params.threadId, pluginId);
    }
    // A mochi's thread comes back with its mochi: its profile rules the thread's archive state (`AgentStore.#edited`).
    const agent = params.archived === false ? core.workforce.agentOfThread(params.threadId) : null;
    if (agent?.status === 'archived' && agent.builtin === undefined) core.workforce.setStatus(agent, 'active');
    const thread = core.threads.archive(params.threadId, params.archived !== false, params.onlyIfIdle === true);
    if (!thread.archived) return thread;
    const { pending } = await core.delegation.remote.pendingQuotaStops(thread.id);
    return pending ? { ...thread, pendingRemoteStops: pending } : thread;
  });
  core.router.register('threads.remove', async (params) => {
    await core.threads.remove(params.threadId);
    return { ok: true } as const;
  });
  core.router.register('threads.deleted', () => core.threads.listDeleted());
  core.router.register('threads.restore', params => core.threads.restoreDeleted(params.threadId));
  core.router.register('threads.move', (params) => core.threads.move(params.threadId, params.projectId, params.stopBackground));
  core.router.register('threads.moveCancel', (params) => core.threads.moves.cancel(params.threadId));
  core.router.register('threads.moveMachines', params => core.threads.machineMoves.machines(params.threadId));
  core.router.register('threads.moveToMachine', params => core.threads.machineMoves.move(params));
  core.router.register('threads.moveMachineCancel', params => core.threads.machineMoves.cancel(params.threadId));
  core.router.register('threads.recoverFolder', (params) => recoverFolder(core, params));
  core.router.register('threads.pin',(params) => core.threads.pin(params.threadId, params.pinned !== false));
  core.router.register('threads.snooze', (params) => core.snoozes.set(params.threadId, params.until));
  core.router.register('threads.markRead', (params) => {
    core.threads.markRead(params.threadId, params.interruptionAt);
    return { ok: true } as const;
  });
  core.router.register('threads.trustContactHistory', (params) => {
    trustLetters(core, params.threadId);
    return { ok: true } as const;
  });
  core.router.register('threads.subscribe', (params, ctx) => {
    core.threads.require(params.threadId);
    ctx.connection.subscriptions.add(params.threadId);
    ctx.connection.setStreamChannels?.(params.threadId, params.channels);
    return { ok: true } as const;
  });
  core.router.register('threads.unsubscribe', (params, ctx) => {
    ctx.connection.subscriptions.delete(params.threadId);
    ctx.connection.setStreamChannels?.(params.threadId, undefined);
    return { ok: true } as const;
  });
  core.router.register('threads.focus', (params, ctx) => {
    core.threads.focus.set(ctx.connection.id, params.threadId, params.protectedThreadIds, params.protectAllThreads, params.attentive, params.idleMs, ctx.connection.identity.sessionId);
    if (params.threadId !== null) core.threads.autoCompact.shown(params.threadId);
    return { ok: true } as const;
  });
  core.router.register('turns.start', (params, ctx) => core.threads.resumes.starting(params.threadId, async () => {
    await requireCwd(core, params.threadId);
    const attachments = await core.attachmentUploads.resolve(ctx.connection.id, params.attachments ?? [], params.attachmentIds);
    // A subagent put away as done takes a new prompt, as it takes a letter from its parent.
    const thread = core.threads.require(params.threadId);
    const preferences = core.clients.use(ctx.connection);
    const start = () => core.threads.startTurn(params.threadId, { prompt: params.prompt, attachments, previews: params.previewReferences ?? [] }, { kind: 'user', requestId: params.clientRequestId, sentFrom: promptOrigin(ctx.connection, preferences), plugin: pluginActor(core, ctx.connection.identity) }, { expectedSelectionVersion: params.expectedSelectionVersion });
    return core.delegation.retirements.revivable(thread) ? core.delegation.retirements.revive(thread, start) : start();
  }));
  core.router.register('turns.stop', async (params, ctx) => {
    if (params.expectedTurnId !== undefined) {
      core.threads.require(params.threadId);
      if (stopTarget(core, params.threadId) !== params.expectedTurnId) return { stopped: false };
    }
    const by = ctx.connection.identity.principal === 'agent' ? `agent of ${ctx.connection.identity.threadId}` : `${ctx.connection.identity.principal} from ${ctx.connection.sentFrom?.client ?? 'a client'}`;
    core.activity.pauseAll(params.threadId);
    // Stop ends what would wake the thread again, its pull request watches included.
    const unwatched = core.pullRequestWatches.endThread(params.threadId);
    const stop = core.threads.stopThreadWork(params.threadId);
    const { pending, busy } = await core.delegation.remote.pendingQuotaStops(params.threadId);
    const stopped = stop.stopped || unwatched > 0 || stop.childrenStopped > busy;
    // After the stop, so an unknown thread (which throws) logs nothing, and with what it did.
    core.logs.info(`Stop requested by the ${by}: ${pending ? 'waiting for a remote subagent' : stopped ? 'a turn was stopped' : 'nothing was running'}`, { source: 'turns', event: 'turn.stop-asked', threadId: params.threadId, data: { principal: ctx.connection.identity.principal, client: ctx.connection.sentFrom?.client ?? null, stopped, ...(pending ? { pending } : {}) } });
    return pending ? { stopped, pending } : { stopped };
  });
  core.router.register('turns.recover', async params => {
    if (params.action === 'resume') await requireCwd(core, params.threadId);
    return core.threads.recoverTurn(params);
  });
  core.router.register('turns.resume', async (params, ctx) => {
    await requireCwd(core, params.threadId);
    return core.threads.resumes.resume(params, pluginActor(core, ctx.connection.identity));
  });
  core.router.register('turns.cancelRetry', (params) => ({ cancelled: core.threads.cancelRetry(params.threadId) }));
  core.router.register('turns.steer', (params, ctx) => steerUser(core, core.threads, params, promptOrigin(ctx.connection, core.clients.use(ctx.connection)), pluginActor(core, ctx.connection.identity)));
  core.router.register('permissions.list', (params) => core.threads.listPermissions(params.threadId));
  core.router.register('permissions.answer', (params) => {
    core.threads.answerPermission({ requestId: params.requestId, decision: params.decision, ...(params.always !== undefined ? { always: params.always } : {}), ...(params.scope !== undefined ? { scope: params.scope } : {}) });
    return { ok: true } as const;
  });
  core.router.register('questions.list', (params) => core.threads.listQuestions(params.threadId));
  core.router.register('questions.ask', (params) => core.threads.askAsync(params));
  // A plugin answers as itself, so a card only the owner answers (a decision card, the Contacts bot's) refuses it.
  const answeredBy = (ctx: RpcContext): string => {
    const plugin = pluginActor(core, ctx.connection.identity);
    return plugin === undefined ? 'user' : `the plugin ${plugin.pluginName}`;
  };
  core.router.register('questions.skip', (params, ctx) => {
    core.threads.skipQuestion(params, answeredBy(ctx));
    return { ok: true } as const;
  });
  core.router.register('questions.answer', (params, ctx) => {
    core.threads.answerQuestion({
      threadId: params.threadId,
      questionId: params.questionId,
      optionIds: params.optionIds,
      ...(params.text === undefined ? {} : { text: params.text }),
      ...(params.attachments === undefined ? {} : { attachments: params.attachments }),
    }, answeredBy(ctx));
    return { ok: true } as const;
  });
}
