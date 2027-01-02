import { MAX_ANSWER_IMAGES, TRACE_LIMIT, lastAgentText, requestKind, type ProviderInstallState, type RpcEventName, type ThreadId, type ThreadSummary, type TurnId } from '@boite/contracts';
import { proxyRevision } from './proxy-revision';
import type { Client, EventHandler } from '../client';
import { noteThisComputer } from '../device';
import { noteQuestionAsked } from '../question-reply.svelte';
import { deviceKind, finishNotifies, readNotificationKinds } from '../notify';
import { upkeepOf } from '../agent-upkeep';
import { resetPullRequestSupport } from '../pull-request';
import { revealRequested } from '../reveal';
import { appUpdateRequested } from '../desktop-update.svelte';
import { offerSurface } from '../panel-offer';
import { rightPanel } from '../right-panel.svelte';
import { undo } from '../undo.svelte';
import { lastIndexById, patchFields, patchLoad, patchProgress, placePart } from '../thread-rows';
import { strings } from '../strings';
import { needsUser } from '../thread-state';
import { installStatesOf } from './accounts.svelte';
import { observable } from './connection.svelte';
import { reportPreferences } from '../client-preferences.svelte';
import { desktopHeard, heardBuild, heardDesktop } from '../experiments';
import { lightPage } from './reading-pages.svelte';
import type { StoreContext } from './context';
import { probeKey } from './models.svelte';
import { openOnDefaultModel } from './sign-in-default';
import { sameProcess } from './workbench.svelte';
import { linkRecovered, networkChanged } from '../network-change';
import { appendText } from '../text-revisions';

/**
 * Every event the core pushes, applied to the Store that owns `client`. The
 * handlers are registered in this order, and each one removed by `ctx.off`
 * when the Store detaches.
 */
export function listen(ctx: StoreContext, client: Client): void {
  const s = ctx.store;
  const generation = ctx.clientGeneration;
  const current = () => ctx.currentClient(client, generation);
  const { accounts, models, threads, requests, layout } = ctx;
  const on = <E extends RpcEventName>(event: E, handler: EventHandler<E>): void => {
    ctx.off.push(client.on(event, payload => { if (current()) handler(payload); }));
  };

  if (observable(client)) {
    let wasReady = client.state === 'ready';
    ctx.off.push(
      client.onState((state) => {
        if (!current()) return;
        // Counted here, not read from `connection`: a replaced socket goes connecting then ready in one
        // callback, which an effect reading `connection` would see as ready all along.
        const returned = state === 'ready' && wasReady && s.connection !== 'ready';
        if (returned) ctx.connection.returns++;
        if (state === 'ready') wasReady = true;
        if (state !== 'ready') {
          ctx.connection.invalidateReads();
          ctx.workflows.disconnected();
          ctx.draftStartup.reset();
          // A reply may be queued when the socket closes. Invalidate its draft before the next hello.
          models.probeEpoch++;
          models.probeRequests.clear();
          models.probingModels = [];
        }
        s.connection = state;
        ctx.connection.recovery.watch(client, state, wasReady);
        if (state === 'ready') {
          // A retry can finish pairing after the first connect() already failed.
          ctx.connection.pairingRequired = false;
          resetPullRequestSupport(client);
          models.probeEpoch++;
          models.probeAttempts.clear();
          models.forgetConfirmed();
          models.probeTimes.clear();
          models.effortAttempts.clear();
          s.recovered('connection');
          s.core = client.core;
          // The primary machine's build decides which experiments exist.
          heardBuild(s, s.core?.version);
          ctx.connection.clockOffset = client.clockOffset ?? 0;
          if (ctx.connection.localCore) noteThisComputer(s.core?.hostname);
          undo.discardExpired(s, s.core?.startedAt);
          // `WsClient` writes its principal from the hello answer before it
          // reports `ready`, and this handler runs before `connect()` returns:
          // reading it here is what keeps the owner-only calls out of the very
          // first load, and what refreshes it after a reconnect.
          s.principal = client.principal; ctx.connection.link = client.link ?? null;
          ctx.connection.agents.heard();
          ctx.connection.startup.verify(client);
          // A client that failed its first hello can reach ready without Store.connect.
          ctx.projects.restoreFolds();
          ctx.serverUpdater.reset();
          if (s.owner && !s.localCore) { void ctx.serverUpdater.freshen(); void ctx.serverUpdater.loadDesktop(); }
          void s.reload();
          if (s.openThread) void s.loadWorkflows(s.openThread.id);
          // A reconnect also hydrates after a first hello that never reached connect()'s startup path.
          void ctx.connection.syncComposer(client, generation).catch(error => { if (current()) ctx.fail(error); });
          ctx.shared.reconnected();
          ctx.terminals.reconnected(client);
          if (!s.owner) layout.checkPushKinds(client);
          // Back by itself after failing: the link likely came back, so the other saved connections try now too. Not a
          // network change: what waits for a reason of its own keeps waiting. Counted as a return, `returns` says it.
          if (client.recovered === true && !returned) linkRecovered();
        }
      })
    );
  }

  // After the state handler above, so a reconnect has its principal and core first.
  if (observable(client) && client.onClockOffset) ctx.off.push(client.onClockOffset((offset) => { if (current()) ctx.connection.clockOffset = offset; }));
  if (observable(client)) ctx.off.push(reportPreferences(client, current, experiments => heardDesktop(s, experiments, s.core?.coreId ?? null)));
  on('client.desktopExperiments', (said) => heardDesktop(s, desktopHeard(said), s.core?.coreId ?? null));

  on('network.changed', () => networkChanged());
  on('core.updateChanged', snapshot => ctx.serverUpdater.apply(snapshot));
  on('composer.updated', record => ctx.sync.receive(record));
  on('composer.revision', revision => ctx.sync.receiveRevision(revision));
  on('core.desktopUpdateChanged', ({ status }) => { if (!s.localCore) ctx.serverUpdater.applyDesktop(status); });
  on('ui.appUpdate', ({ version }) => appUpdateRequested(s, version));

  /** Whether the core tells this page what the conversation asks: the page watches it, or its parent. */
  const hears = (row: ThreadSummary): boolean =>
    [s.openThread?.id, threads.subscribedThreadId, s.delegationThread?.id].some(id => id && (id === row.id || id === row.parentThreadId));

  // Rows are patched in place: a load tick on one running thread must not
  // hand the sidebar a new array and re-render every other row.
  // A shell that ended leaves its tab or split, shown or not.
  on('terminal.exited', ({ id }) => ctx.terminals.shellEnded(id));
  on('thread.created', (summary) => threads.upsertThread(summary));
  on('thread.updated', (summary) => {
    if (summary.archived) requests.dropSecretsOf(summary.id);
    const held = threads.rowOf(summary.id);
    const turnedToUser = needsUser(summary) && !(held && needsUser(held));
    // One that works beside its open question changes often, and asks nothing new by that.
    const asks = turnedToUser || summary.status === 'waiting' || held?.openQuestions !== summary.openQuestions;
    threads.upsertThread(summary);
    ctx.delegation.patchThread(summary);
    const open = s.openThread;
    if (open && open.id === summary.id) patchFields(open, summary);
    // Archived from another client: release the inactive view.
    else if (summary.archived) threads.forgetThread(summary.id, summary);
    if (s.delegationThread?.id === summary.id) patchFields(s.delegationThread, summary);
    // A sub-agent of the open thread now asks: its parent's dock reads what it asks.
    if (turnedToUser && open && summary.parentThreadId === open.id) requests.readChildren(client, open.id, summary.id);
    if (summary.archived || !hears(summary)) requests.readUnheard(client, summary, asks);
  });
  // A load sample alone: every copy of the row this client holds takes the new load and nothing else.
  on('thread.load', ({ threadId, load }) => {
    const row = threads.rowOf(threadId);
    if (row) patchLoad(row, load);
    // A read in flight would land an older load over this one. It keeps the
    // load alone: the rest of its fresh row is newer than the row held here.
    ctx.threadReads.patch(threadId, { load });
    ctx.delegation.patchLoad(threadId, load);
    if (s.openThread?.id === threadId) patchLoad(s.openThread, load);
    if (s.delegationThread?.id === threadId) patchLoad(s.delegationThread, load);
  });
  on('thread.progress', ({ threadId, progress }) => {
    const row = threads.rowOf(threadId);
    if (!row || patchProgress(row, progress)) ctx.threadReads.patch(threadId, { progress });
    ctx.delegation.patchProgress(threadId, progress);
    for (const thread of threads.threadSnapshots(threadId)) patchProgress(thread, progress);
  });
  // The agent's `/name` list is the whole list each time, and it lives on the
  // open thread only: a summary in the sidebar carries none.
  on('thread.commands', ({ threadId, commands }) => {
    const open = s.openThread;
    if (open && open.id === threadId) open.commands = commands;
    // A page a press loaded is the open thread a moment later (press-preload.ts).
    const preloaded = threads.preloads.thread(threadId);
    if (preloaded) preloaded.commands = commands;
  });
  // The agent's suggested next message, the latest only, on the open thread like the commands.
  on('thread.suggestion', ({ threadId, suggestion }) => {
    const open = s.openThread;
    if (open && open.id === threadId) open.suggestion = suggestion;
    const preloaded = threads.preloads.thread(threadId);
    if (preloaded) preloaded.suggestion = suggestion;
  });
  // What the agent still runs in the background, whole each time, like the commands.
  on('thread.background', ({ threadId, tasks, history }) => {
    const open = s.openThread;
    if (open && open.id === threadId) {
      open.background = tasks;
      if (history) open.backgroundHistory = history;
    }
    const preloaded = threads.preloads.thread(threadId);
    if (preloaded) {
      preloaded.background = tasks;
      if (history) preloaded.backgroundHistory = history;
    }
  });
  on('thread.activity', ({ threadId, activity }) => {
    if (s.openThread?.id === threadId) s.openThread.activity = activity;
    const preloaded = threads.preloads.thread(threadId);
    if (preloaded) preloaded.activity = activity;
  });
  on('sharedProjects.changed', scope => ctx.shared.changed(scope));
  on('collaboration.changed', ({ threadId }) => {
    if (s.openThread?.id === threadId) void s.loadCoordination(threadId, false);
  });
  on('workflows.changed', event => ctx.workflows.changed(event));
  on('delegation.changed', ({ threadId }) => {
    const open = s.openThread;
    const view = s.delegation;
    if (open && (threadId === open.id || threadId === open.parentThreadId || threadId === view?.rootThreadId)) {
      void s.loadDelegation(open.id);
    }
  });
  // The agent of a thread asked its panel for something. The layout is per
  // thread, so it is written on that thread's panel even while another one is
  // on screen: opening the thread later shows what was asked for.
  on('panel.requested', ({ threadId, surface }) => {
    if (surface.kind === 'browser' && surface.artifact && s.endpointUrl) {
      // The owning machine may have been reached through a LAN name different from the core's own.
      const url = new URL(surface.url);
      url.hostname = new URL(s.endpointUrl).hostname;
      url.port = String(surface.artifact.port);
      surface = { ...surface, url: url.href };
    }
    const panel = rightPanel.for(s.threadKey(threadId));
    if (s.openThread?.id === threadId) offerSurface(panel, () => panel.showSurface(surface));
    else panel.showSurface(surface);
  });
  // The project's whole list after any change, whoever moved a card.
  on('todos.updated', ({ projectId, todos }) => {
    s.todos = { ...s.todos, [projectId]: todos };
  });
  on('thread.removed', ({ threadId, undoable }) => {
    void threads.removed(threadId, undoable).catch(error => ctx.fail(error));
  });

  on('turn.toolCompleted', ({ threadId, turnId, boundary }) => {
    if (s.openThread?.id === threadId || s.composerStates[threadId]?.queued.length) ctx.composer.inputBoundaries[threadId] = { turnId, boundary };
  });

  on('turn.started', (turn) => threads.upsertTurn(turn.threadId, turn));
  // Preparation can change the divider while the client is displaying the running turn.
  on('turn.switched', ({ threadId, turnId, switched, effort }) => {
    for (const thread of threads.threadSnapshots(threadId)) {
      const index = lastIndexById(thread.turns, turnId);
      if (index < 0) continue;
      const turn = thread.turns[index]!;
      const execution = effort === undefined || !turn.execution ? turn.execution : { ...turn.execution, effort };
      thread.turns[index] = { ...turn, execution, switched: switched ?? undefined };
    }
  });
  // A subscription window crossed the alert set on its account.
  on('quotas.alerted', (alert) => layout.notifyLimit(alert));
  on('turn.finished', (turn) => {
    threads.upsertTurn(turn.threadId, turn);
    if (turn.status === 'done') s.recovered('turn:' + turn.id);
    // A stop is the user's own doing, and a delegated agent's result or a
    // persistent agent's routine work is not news of its own.
    if (!finishNotifies(s.threads, turn, upkeepOf(s))) return;
    // The start of the reply, as the core's push says it. An error's own text
    // is often a stack or a provider's JSON: the thread shows it, not the toast.
    if (turn.status === 'done') {
      const tell = (): void => {
        const thread = s.rowOf(turn.threadId);
        if (s.pendingQuestions.some(q => q.turnId === turn.id && readNotificationKinds().includes(deviceKind(requestKind(q))))) return;
        layout.notify(thread?.agentSessionId ? 'direct' : 'finished', turn.threadId, () => lastReply(turn.threadId, turn.id), 'turn-' + turn.id);
      };
      const reading = requests.reading(turn.threadId);
      if (reading) void reading.then(() => { if (current()) tell(); }); else tell();
    }
    else if (turn.status === 'error') layout.notify('errors', turn.threadId, null, 'turn-' + turn.id);
  });

  /** What the agent last wrote in the turn: from the thread on screen, else a short read of its tail. */
  const lastReply = async (threadId: ThreadId, turnId: TurnId): Promise<string | null> => {
    const held = [...threads.threadSnapshots(threadId)];
    if (held.length) return lastAgentText(held[0]!.messages.filter(message => message.turnId === turnId));
    if (!current()) return null;
    const thread = await client.call('threads.get', { threadId, limit: 4 + MAX_ANSWER_IMAGES, ...lightPage(ctx) });
    return lastAgentText(thread.messages.filter(message => message.turnId === turnId));
  };

  on('message.started', (message) => {
    threads.invalidateSync(message.threadId);
    // Before the push: the local row and the core's copy never share a frame.
    ctx.composer.landed(message);
    for (const target of threads.threadSnapshots(message.threadId)) {
      const index = lastIndexById(target.messages, message.id);
      if (index >= 0) target.messages[index] = message;
      // A window opened around a reading position stops short of the end: what
      // starts now comes with the pages below it, not after a gap.
      else if ((target.messagesAfter ?? null) === null) target.messages.push(message);
      // A prompt sent meanwhile lands on the last page: the window jumps there.
      else if (message.role === 'user' && target === threads.openThread) void threads.newer.loadLatest();
    }
  });

  on('message.delta', ({ threadId, messageId, partIndex, text }) => {
    threads.invalidateSync(threadId);
    for (const message of threads.messages(threadId, messageId)) {
      const part = message.parts[partIndex];
      // A delta appends to whatever kind of text part sits there: text or thinking.
      if (part && (part.type === 'text' || part.type === 'thinking')) appendText(part, text);
      // On a tool part it is the input's JSON, still being typed by the model.
      else if (part && part.type === 'tool') part.inputText = (part.inputText ?? '') + text;
      else if (!part) placePart(message.parts, partIndex, { type: 'text', text });
    }
  });

  on('message.part', ({ threadId, messageId, partIndex, part }) => {
    threads.invalidateSync(threadId);
    for (const message of threads.messages(threadId, messageId)) placePart(message.parts, partIndex, part);
  });

  on('message.completed', ({ threadId, messageId, state }) => {
    threads.invalidateSync(threadId);
    for (const message of threads.messages(threadId, messageId)) message.state = state;
  });

  // A rewind, from this client or another: the message and what follows it go.
  on('message.truncated', ({ threadId, messageId }) => threads.truncate(threadId, messageId));
  on('message.restored', ({ threadId, messageId }) => threads.restored(threadId, messageId));

  on('permission.requested', (request) => {
    requests.mergePermissions([request], 'one');
    requests.announce(request);
  });
  on('permission.resolved', ({ requestId, threadId, decision, unanswered, byScript }) => {
    threads.invalidateSync(threadId);
    requests.resolvePermission(requestId);
    if (decision !== 'allow' && decision !== 'deny') return;
    for (const thread of threads.threadSnapshots(threadId)) {
      for (const message of thread.messages) {
        for (const part of message.parts) {
          if (part.type !== 'permission' || part.requestId !== requestId || part.decision !== null) continue;
          part.decision = decision;
          // Boite closed with it open: the agent was told no, the user never said it.
          if (unanswered && decision === 'deny') part.unanswered = true;
          if (byScript) part.byScript = true;
        }
      }
    }
  });

  on('question.asked', (request) => {
    noteQuestionAsked(s, request);
    requests.mergeQuestions([request], 'one');
    requests.announce(request);
  });
  on('question.answered', ({ questionId, threadId, answer }) => {
    threads.invalidateSync(threadId);
    for (const thread of threads.threadSnapshots(threadId)) {
      for (const message of thread.messages) for (const part of message.parts) {
        if (part.type === 'question' && part.questionId === questionId) part.answer = answer;
      }
    }
    requests.resolveQuestion(questionId);
  });
  on('secret.requested', request => {
    requests.mergeSecret(request);
    layout.notify('questions', request.threadId, null, 'request-' + request.id, request.id);
  });
  on('secret.resolved', ({ requestId, threadId }) => {
    threads.invalidateSync(threadId);
    requests.resolveSecret(requestId);
  });
  on('secret.held', ({ threadId, held }) => requests.mergeHeldSecrets(threadId, held));

  // A shell loop can start and end dozens of processes a second. The first
  // visible reader gets a snapshot, then both views share the bounded live list.
  on('process.started', (record) => {
    if (s.openThread?.id !== record.threadId || !s.traceWatched) return;
    s.trace = [record, ...s.trace.filter((p) => !sameProcess(p, record))].slice(0, TRACE_LIMIT);
  });
  on('process.exited', (record) => {
    if (s.openThread?.id !== record.threadId || !s.traceWatched) return;
    s.trace = s.trace.map((p) => (sameProcess(p, record) ? record : p));
  });

  on('builds.ran', ({ threadId, runs }) => {
    if (s.openThread?.id === threadId && s.traceWatched) s.builds = runs;
  });

  on('scheduler.updated', (state) => {
    ctx.metadataRevision.scheduler++;
    s.scheduler = state;
  });
  on('resources.memory', (event) => ctx.workbench.memoryEvent(event));
  on('thread.memory', (event) => {
    for (const thread of threads.threadSnapshots(event.threadId)) {
      thread.memoryEvents = [...(thread.memoryEvents ?? []), event].slice(-100);
    }
  });
  on('account.login', (event) => {
    accounts.loginChanges.set(event.accountId, ++accounts.loginRevision);
    if (event.state === 'done') {
      const { [event.accountId]: _done, ...rest } = s.logins;
      s.logins = rest;
      return;
    }
    s.logins = {
      ...s.logins,
      [event.accountId]: {
        state: event.state,
        output: event.output,
        url: event.url,
        exitCode: event.exitCode
      }
    };
  });
  on('accounts.updated', (account) => {
    // A write held under the old row goes now, before a list answered under the new one can join it.
    models.flushModels();
    ctx.accountReads.change(account.id, account);
    s.accounts = s.accounts.some((a) => a.id === account.id)
      ? s.accounts.map((a) => (a.id === account.id ? account : a))
      : [...s.accounts, account];
    // The core forgets its probe for a changed account; so does the UI, or
    // the picker offers a model the core no longer accepts.
    models.dropProbes(account.id);
    ctx.connection.agents.droppedLive('accounts', [account.id]);
  });
  // The five below also reach the client that made the call, so every handler
  // has to survive being applied twice.
  on('accounts.removed', ({ accountId }) => {
    models.flushModels();
    ctx.accountReads.change(accountId, null);
    s.accounts = s.accounts.filter((a) => a.id !== accountId);
    accounts.loginChanges.set(accountId, ++accounts.loginRevision);
    const { [accountId]: _gone, ...rest } = s.logins;
    s.logins = rest;
    models.dropProbes(accountId);
    ctx.connection.agents.droppedLive('accounts', [accountId]);
  });
  on('brain.configured', () => { void s.loadBrainCommands(); });
  on('subscriptionProxy.quotasUpdated', quotas => accounts.acceptProxyQuotas(quotas));
  on('settings.updated', (settings) => {
    ctx.metadataRevision.settings++;
    // Settings this load never read are no known change: the lists it answered go, under a proxy it cannot know
    // (`AgentLists.settingsUnread`), and the load compares the rest itself (`AgentLists.settingsIn`). The settings of an
    // earlier connection say nothing either: the core may have left that proxy and come back to it while the link was down.
    if (s.settings == null || ctx.connection.agents.proxyOfLoad() === undefined) ctx.connection.agents.settingsUnread();
    const proxyChanged = s.settings != null && proxyRevision(s.settings) !== proxyRevision(settings);
    // A write held under the old proxy goes first; the next is held under the new one.
    if (proxyChanged) models.flushModels();
    s.settings = settings;
    if (proxyChanged) {
      accounts.proxyQuotas = null;
      // Every agent's lists and reads go, an account's this load has not listed too, and one whose first read is still
      // running, which the core now refuses: the next look asks again.
      const keys = [...Object.keys(models.probedModels), ...models.probeAttempts, ...models.probeRequests.keys()];
      models.dropProviderProbes([...new Set([...s.providers.map(provider => provider.id), ...keys.map(key => key.split('::')[0]!)])]);
    }
    ctx.connection.agents.settingsIn();
    void accounts.readProxyQuotas(client);
    void s.refreshMemory();
  });
  on('policy.changed', (policy) => { ctx.metadataRevision.policy++; s.policy = policy; });
  on('keybindings.updated', (keybindings) => {
    ctx.metadataRevision.keybindings++;
    s.keybindings = keybindings;
  });
  on('sessions.updated', () => {
    if (s.page === 'settings') void s.loadSessions();
  });
  // The machines of the group decide which machines this client connects to: read on every change.
  on('group.updated', () => {
    void s.loadGroup();
  });
  // Only dates changed: the roster, its routes and the contacts did not.
  on('group.presence', () => {
    void s.loadGroup();
  });
  on('providers.installProgress', ({ providerId, ...state }) => {
    s.installStates = { ...s.installStates, [providerId]: state as ProviderInstallState };
  });
  on('providers.updatesChanged', (updates) => {
    s.harnessUpdates = updates;
  });
  on('providers.updated', ({ loaded, rejected }) => {
    ctx.metadataRevision.providers++;
    // A summary that just landed is newer than any progress this client kept.
    s.installStates = installStatesOf(loaded);
    const before = s.providers;
    // A write held under the old rows goes now, before a list answered under the new ones can join it.
    models.flushModels();
    ctx.connection.agents.updatedFirst(loaded);
    // As `providers.list` would have: its answer, outdated by this event, is then dropped (`Connection.#load`).
    ctx.accounts.takeProviders(loaded, rejected);
    // A core that names no drop dropped every list on any change. One that does drops the lists of the agents whose
    // setup changed (`providers.catalogsDropped`): the client drops them now, so a list answered under the old setup
    // is never read back or written under the new one, even when the link drops before that event.
    const dropped = s.core?.features?.catalogDrops === true
      ? ctx.connection.agents.changedProviders(before)
      : [...new Set([...loaded.map((provider) => provider.id), ...Object.keys(s.probedModels).map((key) => key.split('::')[0]!)])];
    if (dropped.length > 0) models.dropProviderProbes(dropped);
    // Every row it brings is held, a new one too: a change while the link is down then shows at the next load.
    ctx.connection.agents.droppedLive('providers', [...new Set([...before, ...loaded].map((provider) => provider.id))]);
    // The machine's providers are in: with its accounts, the plain models cache is read back before a held write goes.
    ctx.connection.agents.listIn('providers');
  });
  // The core dropped these agents' lists; holding them would offer a model it
  // now refuses. The other agents' lists stand, as they do in the core.
  on('providers.catalogsDropped', ({ providerIds }) => {
    models.dropProviderProbes(providerIds);
  });
  on('providers.probed', ({ providerId, accountId, models: probed, signIn }) => {
    models.takeProbed(probeKey(providerId, accountId), probed);
    models.probeAttempts.add(probeKey(providerId, accountId));
    models.confirmed.add(probeKey(providerId, accountId));
    models.probeTimes.set(probeKey(providerId, accountId), Date.now());
    models.saveModels();
    if (signIn) openOnDefaultModel(ctx, providerId, accountId);
  });
  on('project.added', (project) => ctx.projects.upsertProject(project));
  // Archived or restored anywhere, or its count of archived threads moved.
  on('project.updated', (project) => ctx.projects.upsertProject(project));
  on('project.categories', ({ categories }) => ctx.projects.takeProjectCategories(categories));
  on('project.removed', ({ projectId }) => {
    ctx.projectReads.change(projectId, null);
    void ctx.projects.dropProject(projectId);
  });
  on('ui.reveal', ({ target }) => revealRequested(s, target));
  on('core.log', (entry) => {
    if (entry.level !== 'error') return;
    if (entry.threadId && entry.turnId) {
      s.threadFailure(entry.threadId, entry.turnId, s.rowOf(entry.threadId)?.title ?? strings.app.name);
      return;
    }
    // What the core has to say to the person comes in its own words, as that a model refuses to write the mochis' memory.
    if (!entry.threadId) { s.reportError(entry.message); return; }
    s.error = s.rowOf(entry.threadId)?.title ?? strings.app.name;
    s.errorThreadId = entry.threadId;
  });
}
