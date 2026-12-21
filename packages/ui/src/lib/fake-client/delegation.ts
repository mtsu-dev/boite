/** Delegation: a parent thread's team of child threads, their usage and letters. */
import { errorText } from '../errors';
import { collectNativeAgents, collectProcessAgents, CONVERSATION_PROFILE_ID, DEFAULT_DELEGATION_CONFIG, OWNER_DEFAULT_PROFILE_ID, delegationNeeds, delegationReply, matchSpeed, providerEnabled, RpcErrorCode, SPEED_NEEDS_MODEL, speedRefusal, threadActive, workingChildren, type AgentLetter, type DelegatedAgent, type DelegationConfig, type DelegationModelChoice, type DelegationProfile, type DelegationView, type DelegationWaitResult, type RpcParams, type Message, type Thread, type ThreadId, type Turn } from '@boite/contracts';
import { fakeContextMode } from './context-mode';
import { RpcFailure } from '../client';
import { addUsage, emptyUsage, toSummary } from './shared';
import { agentListsModels } from '../agent-listed';
import { modelsOf, probe } from './provider-catalog';
import { checkEffort, checkModel } from './checks';
import type { FakeContext, FakeMethods } from './context';
import { delegationProject } from './delegation-project';
import { accountFor, memberModels, modelChoices } from './thread-models';
import { childContext, childId, remoteAgent, sendThere, spawnThere, type DelegationRow } from './delegation-machine';
import { fakeCore } from './coordination';
import { fakeMember } from './requests';

function delegationRoot(ctx: FakeContext, threadId: ThreadId): ThreadId {
  const thread = ctx.thread(threadId);
  return thread.parentThreadId ?? thread.id;
}

export function delegationConfig(ctx: FakeContext, rootId: ThreadId): DelegationConfig {
  const saved = ctx.delegationConfigs.get(rootId) ?? DEFAULT_DELEGATION_CONFIG;
  const pause = saved.paused && saved.pausedBy ? { pausedBy: saved.pausedBy, ...(saved.pausedAt === undefined ? {} : { pausedAt: saved.pausedAt }) } : {};
  return structuredClone({ enabled: saved.enabled, paused: saved.paused, ...pause, profiles: saved.profiles, anyModel: saved.anyModel !== false });
}

/** The core's bound on a speed before it looks at any model: `text(speed, 'speed', 64)`. */
function checkSpeedText(wanted: unknown): void {
  if (typeof wanted !== 'string' || !wanted.trim() || wanted.length > 64) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'speed: expected 1 to 64 characters' });
}

/** The core's speed resolution: by id or label, any case, refused naming the model and what it offers. */
function pickSpeed(ctx: FakeContext, route: ChildRoute, wanted: string | undefined): string | null {
  if (wanted === undefined) return null;
  if (route.model === null) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: SPEED_NEEDS_MODEL });
  const speeds = modelsOf(ctx, route.providerId, route.accountId).find(model => model.id === route.model)?.speeds;
  const speed = matchSpeed(speeds, wanted);
  if (speed !== null) return speed;
  // As in the core: unread only while an agent that owns its list has given none.
  const unread = speeds === undefined && agentListsModels(ctx.providers.find(provider => provider.id === route.providerId)?.protocol) && !ctx.modelCatalogs.has(route.providerId + '::' + route.accountId);
  throw new RpcFailure({ code: RpcErrorCode.Refused, message: speedRefusal(`${route.providerId}/${route.model}`, unread ? null : speeds ?? [], wanted) });
}

/** A named profile, else the conversation's own route under its built-in id. */
/** As the core's `unnamedRoute`: the owner's default while its provider and account remain and a mochi parent may use it. */
export function unnamedRoute(ctx: FakeContext, parent: Thread): ChildRoute | null {
  const saved = ctx.delegationDefaultRoute;
  if (!saved || !ctx.providers.some(entry => entry.id === saved.providerId) || !ctx.accounts.some(entry => entry.id === saved.accountId && entry.providerId === saved.providerId)) return null;
  // As the core's `resident.allowed(..., true)`: a mochi's child takes its listed subagent routes, or any of a granted account when none is listed.
  const owner = ctx.agents.ownerOf(parent.id);
  if (owner) {
    const { subagents } = ctx.agents.configOf(owner);
    if (!ctx.agents.accountAllowed(owner, saved.accountId)) return null;
    if (subagents.profiles.length ? !subagents.profiles.some(p => p.providerId === saved.providerId && p.accountId === saved.accountId && p.model === saved.model) : subagents.anyModel === false) return null;
  }
  return { id: OWNER_DEFAULT_PROFILE_ID, name: saved.model, ...saved };
}

function namedRoute(ctx: FakeContext, parent: Thread, config: DelegationConfig, profileId: string | undefined): ChildRoute | undefined {
  if (profileId == null) {
    const route = unnamedRoute(ctx, parent);
    if (route) return route;
  }
  const id = profileId ?? CONVERSATION_PROFILE_ID;
  return config.profiles.find(entry => entry.id === id)
    ?? (id === CONVERSATION_PROFILE_ID ? { id: CONVERSATION_PROFILE_ID, name: parent.model ?? parent.providerId, providerId: parent.providerId, accountId: parent.accountId, model: parent.model, effort: parent.effort ?? null } : undefined);
}

/** `provider/model`, a model id (the parent's provider first) or a unique part of an id or name. */
export function pickModel(ctx: FakeContext, parent: Thread, config: DelegationConfig, wanted: string, effort: string | undefined): ChildRoute {
  const choices = modelChoices(ctx, parent), query = wanted.toLowerCase();
  const full = (c: DelegationModelChoice) => `${c.providerId}/${c.model}`;
  const byId = choices.filter(c => full(c) === query || c.model.toLowerCase() === query);
  const found = byId.length ? byId : choices.filter(c => full(c).toLowerCase().includes(query) || c.name.toLowerCase().includes(query));
  const choice = found.find(c => c.providerId === parent.providerId) && found.length > 1 && byId.length ? found.find(c => c.providerId === parent.providerId)! : found.length === 1 ? found[0]! : undefined;
  if (!choice) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `model: ${found.length ? `"${wanted}" matches ${found.map(full).join(', ')}` : `no installed model matches "${wanted}"`}` });
  if (config.anyModel === false && !(choice.providerId === parent.providerId && choice.model === parent.model) && !config.profiles.some(p => p.providerId === choice.providerId && p.model === choice.model)) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the owner limited subagents to this conversation\'s model and the profiles' });
  }
  if (effort !== undefined && !choice.efforts.includes(effort)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the model does not offer this reasoning effort' });
  return { id: full(choice), name: choice.name, providerId: choice.providerId, accountId: choice.accountId, model: choice.model, effort: effort ?? choice.defaultEffort };
}

function delegatedAgent(ctx: FakeContext, row: DelegationRow, rootId: ThreadId): DelegatedAgent {
  if (row.machine !== undefined) return remoteAgent(row, rootId, there => delegatedAgent(there, { threadId: row.threadId, profileId: row.profileId, task: row.task }, rootId));
  const thread = ctx.thread(row.threadId);
  const summary = toSummary(thread.parentThreadId ? thread : { ...thread, parentThreadId: rootId });
  const lastTurn = thread.turns.findLast(turn => turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive') ?? null;
  const terminal = lastTurn !== null && !['queued', 'running'].includes(lastTurn.status);
  const result = terminal
    ? thread.messages.filter(message => message.turnId === lastTurn.id && message.role === 'assistant').at(-1)?.parts
        .filter(part => part.type === 'text').map(part => part.text).join('\n').trim().slice(0, 4000) || lastTurn.error
    : null;
  // As the core: a turn ended on its own background work left a checkpoint, no result is available yet.
  const wait = summary.backgroundWait?.state ?? null;
  const settled = terminal && wait !== 'waiting'
    ? { resultRef: { agentId: thread.id, turnId: lastTurn.id }, settlement: wait === 'interrupted' ? 'settled' as const : 'result_available' as const }
    : lastTurn === null ? { settlement: 'settled' as const } : {};
  // As the core: the cards the child waits on, and its own worktree when it has one.
  const needsInput = delegationNeeds([...ctx.pendingQuestions.values()].map(entry => entry.request).filter(request => request.threadId === thread.id),
    [...ctx.pendingPermissions.values()].map(entry => entry.request).filter(request => request.threadId === thread.id));
  const worktree = ctx.delegationWorktrees.get(thread.id);
  return { thread: structuredClone(summary), profileId: row.profileId, task: row.task, lastTurn: structuredClone(lastTurn), result: result || null, ...settled,
    ...(needsInput.length ? { needsInput } : {}), ...(worktree ? { worktree: structuredClone(worktree) } : {}) };
}

/** As in the core, parent rows receive the state of their subagents without a subscription. */
export function watchSubagentParents(ctx: FakeContext): void {
  let scheduled = false;
  for (const event of ['question.asked', 'question.answered', 'delegation.changed', 'thread.updated'] as const) ctx.bus.observe(event, () => {
    if (scheduled) return;
    scheduled = true;
    queueMicrotask(() => {
      scheduled = false;
      const local = [...new Set([...ctx.pendingQuestions.values()].map(entry => entry.request.threadId))]
        .flatMap(id => { const child = ctx.threads.get(id); return child && !child.archived && child.parentThreadId ? [child] : []; });
      for (const root of ctx.threads.values()) {
        if (root.parentThreadId) continue;
        const rootId = root.id;
        const reported = (rows: DelegationRow[]) => rows
          .filter(row => row.last !== undefined || fakeCore(row.machine!.coreId)?.threads.has(row.threadId))
          .map(row => delegatedAgent(ctx, row, rootId));
        const agents = reported((ctx.delegationAgents.get(rootId) ?? []).filter(row => row.machine));
        const steps = reported(ctx.workflows.childrenThere(rootId).map(child => ({ threadId: child.threadId, task: '', profileId: CONVERSATION_PROFILE_ID, machine: { coreId: child.coreId, name: fakeCore(child.coreId)?.identity.name ?? child.coreId } })));
        const remote = [...agents, ...steps]
          .filter(agent => !agent.thread.archived && agent.needsInput?.some(input => input.kind === 'question'))
          .map(agent => ({ threadId: agent.thread.id, title: agent.thread.title, ...(agent.machine ? { machine: agent.machine } : {}) }));
        const links = root.archived ? [] : [...local.filter(child => child.parentThreadId === rootId).map(child => ({ threadId: child.id, title: child.title })), ...remote];
        const work = root.remoteSubagents !== undefined || agents.length > 0
          ? root.archived ? null : workingChildren(agents.map(agent => agent.thread)).get(rootId) ?? null
          : undefined;
        if (JSON.stringify(root.subagentQuestions ?? []) === JSON.stringify(links) && JSON.stringify(root.remoteSubagents) === JSON.stringify(work)) continue;
        root.subagentQuestions = links;
        root.remoteSubagents = work;
        ctx.emit('thread.updated', structuredClone(toSummary(root)));
      }
    });
  });
}

/** A child still owes its parent a result: a turn under way, or a wait on its own background work. */
function owesResult(ctx: FakeContext, threadId: ThreadId): boolean {
  const thread = ctx.thread(threadId);
  const turn = thread.turns.findLast(turn => turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive');
  return (turn !== undefined && ['queued', 'running'].includes(turn.status)) || toSummary(thread).backgroundWait?.state === 'waiting';
}

function delegationView(ctx: FakeContext, rootId: ThreadId, callerId = rootId): DelegationView {
  ctx.thread(rootId);
  const rows = ctx.delegationAgents.get(rootId) ?? [];
  let usage = emptyUsage();
  // As the core: a child on another machine spends there, and is not counted here.
  for (const row of rows) if (row.machine === undefined) for (const turn of ctx.thread(row.threadId).turns) if (turn.usage) usage = addUsage(usage, turn.usage);
  const agents = rows.map(row => delegatedAgent(ctx, row, rootId));
  return {
    rootThreadId: rootId,
    settlement: agents.some(agent => (agent.lastTurn !== null && ['queued', 'running'].includes(agent.lastTurn.status)) || agent.thread.backgroundWait?.state === 'waiting') ? 'waiting_for_children' : 'settled',
    config: delegationConfig(ctx, rootId),
    defaultRoute: ctx.delegationDefaultRoute,
    defaultApplies: unnamedRoute(ctx, ctx.thread(rootId)) !== null,
    agents,
    nativeAgents: [...collectNativeAgents(ctx.thread(callerId).messages.flatMap(message => message.role === 'assistant' ? message.parts.map(part => ({ part, at: message.createdAt, turnId: message.turnId, turnStatus: ctx.thread(callerId).turns.find(turn => turn.id === message.turnId)?.status })) : []), ctx.thread(callerId).background), ...collectProcessAgents(ctx.processes.filter(record => record.threadId === callerId), ctx.processes.filter(record => record.threadId === callerId && record.exitedAt === null))],
    messages: structuredClone((ctx.delegationLetters.get(rootId) ?? []).filter(letter => callerId === rootId || letter.from.threadId === callerId || letter.to.threadId === callerId)),
    turnsUsed: ctx.delegationTurns.get(rootId) ?? 0,
    usage
  };
}

export async function stopDelegation(ctx: FakeContext, rootId: ThreadId, agentId?: ThreadId): Promise<number> {
  const rows = ctx.delegationAgents.get(rootId) ?? [];
  const selected = agentId ? rows.filter(row => row.threadId === agentId) : rows;
  if (agentId && selected.length === 0) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'agentId must name a direct child' });
  // Nothing unfinished, nothing to stop: the team stays usable. Finished children are history.
  // A child on another machine is stopped there, while the page reaches it.
  const reached = (row: DelegationRow) => {
    const owner = childContext(ctx, row);
    return owner?.threads.has(row.threadId) ? owner : undefined;
  };
  if (!agentId && rows.some(row => { const owner = reached(row); return owner !== undefined && (threadActive(owner.thread(row.threadId).status) || owesResult(owner, row.threadId)); })) ctx.delegationConfigs.set(rootId, { ...delegationConfig(ctx, rootId), paused: true, pausedBy: 'stop', pausedAt: Date.now() });
  let stopped = 0;
  for (const row of selected) {
    const owner = reached(row);
    if (owner === undefined) continue;
    const thread = owner.thread(row.threadId);
    if (threadActive(thread.status) || owesResult(owner, thread.id)) stopped += 1;
    // Stopping ends its agent process, and the background work with it.
    if (thread.background?.length) owner.setBackground(thread, [], 'session-ended');
    const queued = thread.turns.at(-1);
    if (queued?.status === 'queued') {
      queued.status = 'stopped';
      queued.finishedAt = owner.now();
      owner.scheduler.queued = owner.scheduler.queued.filter(entry => entry.turnId !== queued.id);
    }
    await owner.stopTurn(thread.id);
    thread.status = 'idle';
    owner.touch(thread);
  }
  return stopped;
}

export function seedDelegationDemo(ctx: FakeContext): void {
  const demoAt = Date.now() - 85_000;
  const root = ctx.thread('t-trace');
  const nativeId = 't-native';
  const nativeTurn: Turn = { id: 'turn-native-demo', threadId: nativeId, status: 'done', queuedAt: demoAt, startedAt: demoAt, finishedAt: demoAt + 10_000, usage: null, error: null };
  const nativeMessage: Message = { id: 'm-native-demo', threadId: nativeId, turnId: nativeTurn.id, role: 'assistant', state: 'complete', createdAt: demoAt, parts: [
    { type: 'tool', toolId: 'native-spawn', name: 'Agent', input: { action: 'spawnAgent' }, output: null, status: 'done', nativeAgents: [{ id: 'native-reviewer', name: 'Review parser boundaries', task: 'Check parsing and invalid inputs.', model: 'fake-smart', status: 'done', result: 'Parser checked' }] },
    { type: 'tool', toolId: 'native-research', name: 'Agent', input: { action: 'spawnAgent' }, output: null, status: 'done', nativeAgents: [{ id: 'native-research', name: 'Research compatibility', status: 'unknown' }] },
  ] };
  ctx.threads.set(nativeId, { ...root, id: nativeId, title: 'Review parser boundaries', providerId: 'codex', accountId: 'a-codex', model: 'gpt-6-astra', status: 'idle', turns: [nativeTurn], messages: [nativeMessage], activity: undefined, background: [], memoryEvents: [], pullRequest: null, load: null, context: null, messagesBefore: null, parentThreadId: null });
  const cliId = 't-cli';
  ctx.threads.set(cliId, { ...ctx.thread(nativeId), id: cliId, title: 'Review the gameplay audit', turns: [], messages: [], background: [] });
  const shell = { threadId: cliId, pid: 6400, parentPid: 1, exe: 'pwsh.exe', commandLine: 'pwsh.exe review.ps1', startedAt: demoAt, exitedAt: demoAt + 2000, exitCode: 0, cpuMs: null, peakMemoryBytes: null, ioBytes: null };
  ctx.processes.push(shell, { ...shell, pid: 6401, parentPid: shell.pid, exe: 'claude.exe', commandLine: 'claude.exe --print --model claude-opus-5-5 --effort xhigh "Review the gameplay audit"', startedAt: demoAt + 1000, exitedAt: null, exitCode: null });
  const reviewer: DelegationProfile = { id: 'reviewer', name: 'Reviewer', providerId: 'claude', accountId: 'a-claude-main', model: 'claude-sonnet-5-5', effort: 'high' };
  const implementer: DelegationProfile = { id: 'implementer', name: 'Implementer', providerId: 'codex', accountId: 'a-codex', model: 'gpt-6.1-sol', effort: 'medium' };
  ctx.delegationConfigs.set(root.id, { enabled: true, paused: false, profiles: [reviewer, implementer] });
  const make = (id: string, title: string, task: string, status: Thread['status'], answer: string, profile: DelegationProfile): Thread => {
    const turn: Turn = { id: `turn-${id}`, threadId: id, status: status === 'running' ? 'running' : 'done', queuedAt: demoAt, startedAt: demoAt + 1000, finishedAt: status === 'running' ? null : demoAt + 30_000, usage: status === 'running' ? null : { inputTokens: 820, outputTokens: 260, cacheReadTokens: 1200, cacheWriteTokens: 0, costUsdEquivalent: 0.012 }, error: null };
    return {
      ...root, id, parentThreadId: root.id, title, titleSource: 'user', status, unread: false, archived: false, pinned: false,
      providerId: profile.providerId, accountId: profile.accountId, model: profile.model, effort: profile.effort,
      sessionId: `session-${id}`, sessionGeneration: 0, selectionVersion: 0, load: status === 'running' ? { processes: 1, cpuPercent: 8, memoryBytes: 64 * 1024 * 1024 } : null,
      createdAt: demoAt, updatedAt: demoAt + 30_000, messagesBefore: null, commands: [], turns: [turn], background: [], backgroundHistory: [],
      messages: [
        { id: `m-${id}-1`, threadId: id, turnId: turn.id, role: 'user', parts: [{ type: 'text', text: task }], state: 'complete', createdAt: demoAt },
        { id: `m-${id}-2`, threadId: id, turnId: turn.id, role: 'assistant', parts: [{ type: 'text', text: answer }], state: status === 'running' ? 'streaming' : 'complete', createdAt: demoAt + 10_000 }
      ]
    };
  };
  const running = make('t-team-running', 'Audit subscription flow', 'Check selection races and own the store tests.', 'running', 'I found the subscription boundary and am checking stale responses.', reviewer);
  const done = make('t-team-done', 'Review panel copy', 'Review the panel wording and report confusing states.', 'idle', 'The queued delivery label now matches the core state.', implementer);
  // Its turn ended on a test run it left in the background: that run wakes it, it is not done.
  const waiting = make('t-team-waiting', 'Run the emote tests', 'Run test_emotes and fix what fails.', 'idle', 'test_emotes runs in the background; I report once it finishes.', reviewer);
  // Started just before its turn ended, as the launch card groups the team by when each child started.
  const startedAt = waiting.turns[0]!.finishedAt! - 20_000;
  waiting.background = [{ id: 'bg-emotes', kind: 'shell', description: 'test_emotes', toolId: null, startedAt }];
  waiting.backgroundHistory = [{ ...waiting.background[0]!, threadId: waiting.id, providerId: waiting.providerId, sessionGeneration: 0, parentTurnId: waiting.turns[0]!.id, state: 'running', observedAt: startedAt, finishedAt: null, reason: null }];
  // Its background build died with its agent process: it never woke, its result never came.
  const interrupted = make('t-team-interrupted', 'Build the release', 'Build the release and report the artifact sizes.', 'idle', 'The release build runs in the background; I report the sizes once it finishes.', implementer);
  const built = interrupted.turns[0]!;
  interrupted.backgroundHistory = [{ id: 'bg-build', kind: 'shell', description: 'release build', toolId: null, startedAt: built.finishedAt! - 2_000, threadId: interrupted.id, providerId: interrupted.providerId, sessionGeneration: 0, parentTurnId: built.id, state: 'ended', observedAt: built.finishedAt! - 2_000, finishedAt: built.finishedAt! + 20_000, reason: 'session-ended' }];
  for (const thread of [running, done, waiting, interrupted]) ctx.threads.set(thread.id, thread);
  ctx.delegationAgents.set(root.id, [
    { threadId: running.id, profileId: reviewer.id, task: 'Check selection races and own the store tests.' },
    { threadId: done.id, profileId: implementer.id, task: 'Review the panel wording and report confusing states.' },
    { threadId: waiting.id, profileId: reviewer.id, task: 'Run test_emotes and fix what fails.' },
    { threadId: interrupted.id, profileId: implementer.id, task: 'Build the release and report the artifact sizes.' }
  ]);
  ctx.delegationTurns.set(root.id, 4);
  if (ctx.loopDemo) seedLoopDemo(ctx, root.id);
  else if (ctx.checkpointDemo) seedCheckpointDemo(ctx, root.id);
  else seedWorkflowDemo(ctx, root.id);
}

/** A workflow step's thread, the way `delegation.spawn` makes one: the task sent, the turn running. */
/** A profile, or the conversation's own route, whose model may be the provider's default. */
export type ChildRoute = Omit<DelegationProfile, 'model'> & { model: string | null };

export function workflowChild(ctx: FakeContext, root: Thread, profile: ChildRoute, title: string, task: string, context?: unknown): ThreadId {
  const id = `t-${++ctx.seq}`;
  const at = ctx.now();
  const contextMode = fakeContextMode(ctx.providers.find(entry => entry.id === profile.providerId) ?? { protocol: 'echo', name: profile.providerId }, context);
  const turn: Turn = { id: `turn-${id}`, threadId: id, status: 'running', queuedAt: at, startedAt: at, finishedAt: null, usage: null, error: null };
  const child: Thread = {
    ...delegationProject(ctx, root), id, parentThreadId: root.id, parentIsBot: root.agentSessionId ? true : undefined, incognitoParent: root.incognito ? true : undefined, agentSessionId: undefined, title, titleSource: 'user',
    providerId: profile.providerId, accountId: profile.accountId, model: profile.model, effort: profile.effort, contextMode,
    status: 'running', unread: false, archived: false, pinned: false,
    sessionId: null, sessionGeneration: 0, selectionVersion: 0, load: null, context: null, activity: undefined, moveNote: null,
    createdAt: at, updatedAt: at, messagesBefore: null, turns: [turn], commands: [],
    messages: [{ id: `m-${id}-task`, threadId: id, turnId: turn.id, role: 'user', parts: [{ type: 'text', text: task }], state: 'complete', createdAt: at }]
  };
  delete child.pullRequest;
  delete child.lastUserMessageAt;
  ctx.threads.set(id, child);
  ctx.emit('thread.created', structuredClone(toSummary(child)));
  return id;
}

/** A loop's next round in a step's thread: its task as a new message, the thread running again. */
export function workflowAgain(ctx: FakeContext, threadId: ThreadId, task: string): void {
  const thread = ctx.threads.get(threadId);
  if (!thread) return;
  const at = ctx.now();
  const turn: Turn = { id: `turn-${threadId}-${++ctx.seq}`, threadId, status: 'running', queuedAt: at, startedAt: at, finishedAt: null, usage: null, error: null };
  const message: Message = { id: `m-${threadId}-${++ctx.seq}`, threadId, turnId: turn.id, role: 'user', parts: [{ type: 'text', text: task }], state: 'complete', createdAt: at };
  thread.turns.push(turn);
  thread.messages.push(message);
  thread.status = 'running';
  ctx.emitToThread(threadId, 'message.started', structuredClone(message));
  ctx.emitToThread(threadId, 'message.completed', { threadId, messageId: message.id, state: 'complete' });
  ctx.touch(thread);
}

/** The step's answer, and its thread idle again. */
export function workflowAnswer(ctx: FakeContext, threadId: ThreadId, text: string, ok: boolean): void {
  const thread = ctx.threads.get(threadId);
  if (!thread) return;
  const turn = thread.turns.findLast(turn => turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive');
  const at = ctx.now();
  if (turn && (turn.status === 'running' || turn.status === 'queued')) {
    Object.assign(turn, { status: ok ? 'done' : 'error', finishedAt: at, error: ok ? null : text,
      usage: ok ? { inputTokens: 1400, outputTokens: 320, cacheReadTokens: 2600, cacheWriteTokens: 0, costUsdEquivalent: 0.018 } : null });
  }
  const message: Message = { id: `m-${threadId}-${++ctx.seq}`, threadId, turnId: turn?.id ?? `turn-${threadId}`, role: 'assistant', parts: [{ type: 'text', text }], state: 'complete', createdAt: at };
  thread.messages.push(message);
  thread.status = 'idle';
  ctx.emitToThread(threadId, 'message.started', structuredClone(message));
  ctx.emitToThread(threadId, 'message.completed', { threadId, messageId: message.id, state: 'complete' });
  ctx.touch(thread);
}

/** The column graph's demo on `?fake=1&team=1`: a scan done, a review fanned out over three files, two still running. */
function seedWorkflowDemo(ctx: FakeContext, rootId: ThreadId): void {
  ctx.workflowLag = -150_000;
  ctx.workflows.hold(() => {
    const run = ctx.workflows.start(rootId, {
      name: 'Review the parser',
      limits: { maxConcurrent: 2 },
      steps: [
        { id: 'scan', title: 'List changed files', profile: 'implementer', task: 'List the source files of src/parser that changed this week.', output: { files: ['string'] } },
        { id: 'review', title: 'Review each file', profile: 'reviewer', context: 'light', forEach: 'scan.files', task: 'Review {{item}} for malformed-input bugs. Do not edit files.', output: { bugs: [{ line: 'number', text: 'string' }] } },
        { id: 'fix', title: 'Fix the bugs', profile: 'implementer', when: { path: 'review.bugs', notEmpty: true }, task: 'Fix these bugs, one commit each: {{review.bugs}}' },
        { id: 'tests', title: 'Add regression tests', profile: 'implementer', when: { path: 'review.bugs', notEmpty: true }, task: 'Add one failing test per bug, in test/parser only: {{review.bugs}}' },
        { id: 'report', title: 'Write the report', profile: 'reviewer', after: ['fix', 'tests'], task: 'Summarize what was reviewed and fixed: {{review}}' }
      ]
    }, 'demo-workflow', undefined, 'agent');
    ctx.workflowLag = -110_000;
    ctx.workflows.finish(run.id, 'scan');
    ctx.workflowLag = -45_000;
    ctx.workflows.finish(run.id, 'review#0');
  });
  ctx.workflowLag = 0;
}

/** A fix and review loop whose review asked for changes: the fix runs its second round in its own conversation. */
function seedLoopDemo(ctx: FakeContext, rootId: ThreadId): void {
  ctx.workflowLag = -240_000;
  ctx.workflows.hold(() => {
    const run = ctx.workflows.start(rootId, {
      name: 'Fix the lexer until approved',
      steps: [
        { id: 'plan', title: 'Plan the fix', profile: 'reviewer', task: 'Read issue 412 and list what the lexer must change.', output: { changes: ['string'] } },
        { id: 'tests', title: 'Write failing tests', profile: 'implementer', task: 'Add one failing test per change, in test/lexer only: {{plan.changes}}' },
        { id: 'fix', title: 'Fix the lexer', profile: 'implementer', task: 'Make these changes in src/lexer: {{plan.changes}}' },
        { id: 'review', title: 'Review the fix', profile: 'reviewer', after: ['fix', 'tests'], task: 'Review the lexer diff against the tests. Do not edit files.', output: { verdict: 'string', notes: 'string' },
          repeat: { from: 'fix', until: { path: 'review.verdict', equals: 'APPROVE' }, max: 3 } },
        { id: 'report', title: 'Write the report', profile: 'reviewer', task: 'Summarize the fix and the review: {{review.notes}}' }
      ]
    }, 'demo-loop', undefined, 'agent');
    ctx.workflowLag = -200_000;
    ctx.workflows.finish(run.id, 'plan');
    ctx.workflowLag = -150_000;
    ctx.workflows.finish(run.id, 'tests');
    ctx.workflowLag = -120_000;
    ctx.workflows.finish(run.id, 'fix');
    ctx.workflowLag = -70_000;
    ctx.workflows.finish(run.id, 'review');
  });
  ctx.workflowLag = 0;
}

/** A run held at its checkpoint: the scan done, an independent step at work, the fixes waiting for Continue. */
function seedCheckpointDemo(ctx: FakeContext, rootId: ThreadId): void {
  ctx.workflowLag = -180_000;
  ctx.workflows.hold(() => {
    const run = ctx.workflows.start(rootId, {
      name: 'Fix the lexer in phases',
      steps: [
        { id: 'scan', title: 'Scan the lexer', profile: 'reviewer', task: 'List the lexer files that mishandle escapes.', output: { files: ['string'] }, checkpoint: true },
        { id: 'docs', title: 'Update the docs', profile: 'implementer', task: 'Document the escape rules in docs/lexer.md.' },
        { id: 'tests', title: 'Write failing tests', profile: 'implementer', task: 'Add one failing test per file: {{scan.files}}' },
        { id: 'fix', title: 'Fix the lexer', profile: 'implementer', task: 'Fix the escapes in {{scan.files}}' },
        { id: 'review', title: 'Review the fix', profile: 'reviewer', after: ['fix', 'tests'], task: 'Review the lexer diff against the tests. Do not edit files.' }
      ]
    }, 'demo-checkpoint', undefined, 'user');
    ctx.workflowLag = -110_000;
    ctx.workflows.finish(run.id, 'scan');
  });
  ctx.workflowLag = 0;
}

export function pumpDelegation(ctx: FakeContext, rootId: ThreadId): void {
  const config = delegationConfig(ctx, rootId);
  if (ctx.thread(rootId).archived || !config.enabled || config.paused) return;
  const rows = ctx.delegationAgents.get(rootId) ?? [];
  for (const row of rows) {
    if (row.machine !== undefined) continue;
    const thread = ctx.thread(row.threadId);
    const turn = thread.turns.findLast(turn => turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive');
    if (thread.status !== 'queued' || turn?.status !== 'queued') continue;
    ctx.scheduler.queued = ctx.scheduler.queued.filter(entry => entry.turnId !== turn.id);
    ctx.scheduler.queued.forEach((entry, index) => { entry.position = index + 1; });
    ctx.startTurn(thread.id, row.task, [], 'delegation', undefined, turn);
  }
}

function directChildren(ctx: FakeContext, threadId: ThreadId, agentId?: ThreadId) {
  if (typeof threadId !== 'string' || !threadId || (agentId !== undefined && (typeof agentId !== 'string' || !agentId))) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'threadId and agentId: expected nonempty strings' });
  if (ctx.thread(threadId).parentThreadId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'threadId: expected the parent of direct delegated children' });
  const rows = ctx.delegationAgents.get(threadId) ?? [];
  if (agentId !== undefined && !rows.some(row => row.threadId === agentId && (row.machine !== undefined || ctx.thread(agentId).parentThreadId === threadId))) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'agentId: expected a direct delegated child of threadId' });
  return agentId === undefined ? rows : rows.filter(row => row.threadId === agentId);
}

function waitDelegation(ctx: FakeContext, params: RpcParams<'delegation.wait'>): Promise<DelegationWaitResult> {
  const timeout = params.timeoutMs === undefined ? 600_000 : params.timeoutMs;
  if (!Number.isInteger(timeout) || timeout < 0 || timeout > 3_600_000) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'timeoutMs: expected an integer from 0 to 3600000' });
  directChildren(ctx, params.threadId, params.agentId);
  return new Promise((resolve, reject) => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let finished = false;
    const subscriptions: (() => void)[] = [];
    const cleanup = () => { finished = true; subscriptions.forEach(off => off()); if (timer !== undefined) clearTimeout(timer); };
    const inspect = (timedOut = false) => {
      if (finished) return;
      try {
        directChildren(ctx, params.threadId, params.agentId);
        const agents = delegationView(ctx, params.threadId).agents.filter(agent => params.agentId === undefined || agent.thread.id === params.agentId);
        // A child that ended its turn to wait on its background work has not answered yet.
        const waiting = agents.some(agent => (agent.lastTurn !== null && ['queued', 'running'].includes(agent.lastTurn.status)) || agent.thread.backgroundWait?.state === 'waiting');
        // As the core: a child stopped on a question or an approval ends the wait at once.
        const asks = agents.some(agent => agent.needsInput?.some(need => need.kind === 'permission' || need.blocking));
        if (waiting && !asks && !timedOut) return;
        cleanup();
        resolve({ state: asks ? 'needs_input' : waiting ? 'waiting_for_children' : params.agentId && agents.some(agent => agent.settlement === 'result_available') ? 'result_available' : 'settled', timedOut: timedOut && !asks, agents });
      } catch (error) { cleanup(); reject(error); }
    };
    // A card is filed just after its event is emitted: read the child once the emitter returns.
    const later = () => queueMicrotask(() => inspect());
    const watch = (bus: FakeContext['bus']) => subscriptions.push(bus.observe('turn.finished', () => inspect()), bus.observe('thread.background', () => inspect()), bus.observe('question.asked', later), bus.observe('permission.requested', later));
    // A child on another machine finishes, asks and waits on that machine's bus.
    for (const coreId of new Set(directChildren(ctx, params.threadId, params.agentId).flatMap(row => (row.machine ? [row.machine.coreId] : [])))) {
      const there = fakeCore(coreId);
      if (there) watch(there.bus);
    }
    watch(ctx.bus);
    subscriptions.push(ctx.bus.observe('delegation.changed', () => inspect()), ctx.bus.observe('thread.removed', () => inspect()));
    subscriptions.push(ctx.bus.onState(state => {
      if (state !== 'ready') { cleanup(); reject(new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation.wait: connection closed' })); }
    }));
    timer = setTimeout(() => inspect(true), timeout);
    inspect();
  });
}

export function delegationMethods(ctx: FakeContext) {
  return {
    'delegation.wait': async params => waitDelegation(ctx, params),
    'delegation.result': async params => {
      const [row] = directChildren(ctx, params.threadId, params.agentId);
      if (typeof params.turnId !== 'string' || !params.turnId) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'turnId: expected a nonempty string' });
      // A child on another machine is read from it now.
      const owner = childContext(ctx, row!);
      if (!owner?.threads.has(params.agentId)) throw new RpcFailure({ code: RpcErrorCode.Unavailable, message: `${row!.machine?.name ?? 'this machine'} did not answer; boite delegate list keeps its last result`, data: { field: 'machine' } });
      const child = owner.thread(params.agentId);
      const turn = child.turns.find(turn => turn.id === params.turnId);
      if (!turn || ['queued', 'running'].includes(turn.status)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'turnId: expected a terminal turn of the named direct child' });
      const offset = params.offset === undefined ? 0 : params.offset, limit = params.limit === undefined ? 16_000 : params.limit;
      const full = child.messages.filter(message => message.turnId === turn.id && message.role === 'assistant').flatMap(message => message.parts.flatMap(part => part.type === 'text' ? [part.text] : [])).join('\n');
      const chars = Array.from(full);
      if (!Number.isInteger(offset) || offset < 0 || offset > chars.length) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `offset: expected an integer from 0 to ${chars.length}` });
      if (!Number.isInteger(limit) || limit < 1 || limit > 16_000) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'limit: expected an integer from 1 to 16000' });
      let text = chars.slice(offset, offset + limit).join('').slice(0, 16_000);
      if (text.charCodeAt(text.length - 1) >= 0xd800 && text.charCodeAt(text.length - 1) <= 0xdbff) text = text.slice(0, -1);
      const next = offset + Array.from(text).length;
      return { resultRef: { agentId: params.agentId, turnId: params.turnId }, text, offset, nextOffset: next < chars.length ? next : null, total: chars.length };
    },
    'delegation.models': async ({ threadId, machine }) => {
      const parent = ctx.thread(delegationRoot(ctx, threadId));
      // That machine's models, under this conversation's own rule on which a subagent may take.
      if (machine !== undefined) return { anyModel: delegationConfig(ctx, parent.id).anyModel !== false, choices: memberModels(ctx, parent, machine, 'delegation.models').choices, unavailable: [] };
      // The core's discover(): every agent-owned list nobody read yet is read first,
      // and a failed read is reported, never thrown. The fake's probe only clones
      // fixtures, so it cannot fail; this method skips the core's no-logged-in-account case.
      const unavailable: { providerId: string; reason: string }[] = [];
      await Promise.all(ctx.providers.filter(provider => provider.available && providerEnabled(provider) && agentListsModels(provider.protocol)).map(async provider => {
        const account = accountFor(ctx, parent, provider.id);
        if (!account || ctx.modelCatalogs.has(provider.id + '::' + account.id)) return;
        await probe(ctx, provider.id, account.id).catch((error: unknown) => { unavailable.push({ providerId: provider.id, reason: errorText(error) }); });
      }));
      return { anyModel: delegationConfig(ctx, parent.id).anyModel !== false, choices: modelChoices(ctx, parent), unavailable };
    },
    'delegation.get': async ({ threadId }) => {
      return delegationView(ctx, delegationRoot(ctx, threadId), threadId);
    },
    'delegation.defaultRoute.set': async ({ route }) => {
      if (route === null) {
        ctx.delegationDefaultRoute = null;
        ctx.emit('delegation.defaultRoute.changed', { route: null });
        return { route: null };
      }
      // As the core: the same checks as a profile, against this account's catalog.
      const { providerId, accountId, model, effort } = route ?? {};
      for (const [name, value, max] of [['providerId', providerId, 128], ['accountId', accountId, 128], ['model', model, 256]] as const) {
        if (typeof value !== 'string' || !value.trim() || value.length > max) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `route.${name}: expected 1 to ${max} characters` });
      }
      if (effort !== null && (typeof effort !== 'string' || effort.length > 32)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'route.effort: expected a level of the model or null' });
      const provider = ctx.providers.find(entry => entry.id === providerId);
      if (!provider) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown provider ${providerId}` });
      const account = ctx.accounts.find(entry => entry.id === accountId);
      if (!account) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown account ${accountId}` });
      if (account.providerId !== provider.id) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'route.accountId must belong to route.providerId' });
      const models = modelsOf(ctx, provider.id, account.id);
      const kept = ctx.delegationDefaultRoute;
      const same = kept?.providerId === provider.id && kept.accountId === account.id && kept.model === model;
      const checked = same ? model : checkModel(provider, account.id, models, model, ctx.modelCatalogs.has(provider.id + '::' + account.id)) ?? model;
      if (!same || kept.effort !== effort) checkEffort(provider, models, checked, effort);
      ctx.delegationDefaultRoute = { providerId: provider.id, accountId: account.id, model: checked, effort };
      ctx.emit('delegation.defaultRoute.changed', { route: structuredClone(ctx.delegationDefaultRoute) });
      return { route: structuredClone(ctx.delegationDefaultRoute) };
    },
    'delegation.configure': async ({ threadId, config: value }) => {
      const root = delegationRoot(ctx, threadId);
      if (root !== threadId || !value || typeof value.enabled !== 'boolean' || typeof value.paused !== 'boolean' || !Array.isArray(value.profiles) || value.profiles.length > 16) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'delegation.configure requires a parent thread and a valid config' });
      }
      const profiles = value.profiles.map(profile => {
        const provider = ctx.providers.find(entry => entry.id === profile.providerId);
        const account = ctx.accounts.find(entry => entry.id === profile.accountId);
        if (profile.id === OWNER_DEFAULT_PROFILE_ID) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `profile.id: ${OWNER_DEFAULT_PROFILE_ID} names the owner's default subagent model; expected another id` });
        if (!profile.id || !profile.name.trim() || !provider || !account || account.providerId !== provider.id || !profile.model) {
          throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'each profile needs a unique id, name, provider, account and model' });
        }
        return { ...profile, name: profile.name.trim() };
      });
      if (new Set(profiles.map(profile => profile.id)).size !== profiles.length) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'profile ids must be unique' });
      const config: DelegationConfig = {
        enabled: value.enabled,
        paused: value.paused,
        profiles,
        anyModel: value.anyModel !== false
      };
      ctx.delegationConfigs.set(root, structuredClone(config));
      if (!config.enabled || config.paused) await stopDelegation(ctx, root);
      ctx.emit('delegation.changed', { threadId: root });
      return delegationView(ctx, root);
    },
    'delegation.spawn': async (params) => {
      const parent = ctx.thread(params.threadId);
      if (parent.parentThreadId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation supports one level' });
      const task = params.task.trim();
      if (!task || task.length > 12000) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'task must contain 1 to 12000 characters' });
      if (params.speed !== undefined) checkSpeedText(params.speed);
      if (params.worktree !== undefined && typeof params.worktree !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'worktree: expected true, false or absent' });
      if (params.project !== undefined && (typeof params.project !== 'string' || !params.project.trim() || params.project.length > 4096)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'project: expected 1 to 4096 characters' });
      const wantedProject = params.project?.trim();
      // As the core: a bot's subagents stay on its machine, and the machine is part of the request.
      if (params.machine !== undefined && parent.agentSessionId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation.spawn.machine: a mochi\'s subagents run on its own machine', data: { field: 'machine' } });
      const machine = params.machine === undefined ? undefined : fakeMember(ctx, params.machine, 'delegation.spawn');
      const fingerprint = JSON.stringify([params.profileId ?? null, params.model ?? null, params.effort ?? null, params.speed ?? null, task, params.title ?? null, params.context ?? null, params.worktree === true, ...(wantedProject === undefined ? [] : [wantedProject]), ...(machine === undefined ? [] : [{ machine: machine.coreId }])]);
      const requestKey = `${parent.id}:${params.requestId}`;
      const prior = ctx.delegationRequests.get(requestKey);
      if (prior) {
        if (prior.fingerprint !== fingerprint) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'requestId already used for different content' });
        const row = (ctx.delegationAgents.get(parent.id) ?? []).find(entry => entry.threadId === prior.threadId && entry.machine?.coreId === prior.coreId);
        if (!row) throw ctx.notFound('delegated agent', prior.threadId);
        return delegatedAgent(ctx, row, parent.id);
      }
      const config = delegationConfig(ctx, parent.id);
      if (parent.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot start delegation on an archived parent' });
      if (!config.enabled || config.paused) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation is disabled or paused' });
      const rows = ctx.delegationAgents.get(parent.id) ?? [];
      if (machine !== undefined) {
        const base = namedRoute(ctx, parent, config, params.profileId);
        if (!base) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'unknown delegation profile' });
        const row = spawnThere(ctx, parent, config, base, machine, params, task);
        ctx.delegationAgents.set(parent.id, [...rows, row]);
        ctx.delegationRequests.set(requestKey, { fingerprint, threadId: row.threadId, coreId: machine.coreId });
        ctx.emit('delegation.changed', { threadId: parent.id });
        return delegatedAgent(ctx, row, parent.id);
      }
      const profile: ChildRoute | undefined = params.model !== undefined ? pickModel(ctx, parent, config, params.model, params.effort) : namedRoute(ctx, parent, config, params.profileId);
      if (!profile) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'unknown delegation profile' });
      const speed = pickSpeed(ctx, profile, params.speed);
      const contextMode = fakeContextMode(ctx.providers.find(entry => entry.id === profile.providerId) ?? { protocol: 'echo', name: profile.providerId }, params.context);
      const id = childId(ctx, parent.id);
      const at = ctx.now();
      // As the core: a branch and folder of its own, refused outside a project; the fake has no git to make it with.
      const placement = delegationProject(ctx, parent, wantedProject);
      const project = ctx.projects.find(entry => entry.id === placement.projectId);
      if (params.worktree === true && (!project || project.kind === 'drafts')) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `worktree: ${project?.path ?? 'this conversation'} is not a git repository; spawn without --worktree to share the checkout` });
      const worktree = params.worktree === true && project ? { branch: `boite/sub-${id}`, path: `${project.path}/.boite/worktrees/sub-${id}`, base: null, state: 'pending' as const } : null;
      const child: Thread = {
        ...placement,
        ...(worktree ? { cwd: worktree.path, branch: worktree.branch } : {}),
        id,
        parentThreadId: parent.id,
        parentIsBot: parent.agentSessionId ? true : undefined,
        incognitoParent: parent.incognito ? true : undefined,
        agentSessionId: undefined,
        title: params.title?.trim() || task.split('\n')[0]!.slice(0, 80),
        titleSource: 'user',
        providerId: profile.providerId,
        accountId: profile.accountId,
        model: profile.model,
        effort: params.model === undefined && params.effort !== undefined ? params.effort : profile.effort,
        speed,
        contextMode,
        status: 'idle', unread: false, archived: false, pinned: false,
        sessionId: null, sessionGeneration: 0, selectionVersion: 0, load: null, context: null, moveNote: null,
        createdAt: at, updatedAt: at, messagesBefore: null, messages: [], turns: [], commands: []
      };
      delete child.pullRequest;
      delete child.lastUserMessageAt;
      ctx.threads.set(id, child);
      if (worktree) ctx.delegationWorktrees.set(id, worktree);
      const row = { threadId: id, profileId: profile.id, task };
      ctx.delegationAgents.set(parent.id, [...rows, row]);
      ctx.delegationTurns.set(parent.id, (ctx.delegationTurns.get(parent.id) ?? 0) + 1);
      ctx.emit('thread.created', structuredClone(toSummary(child)));
      ctx.startTurn(id, task, [], 'delegation');
      const agent = delegatedAgent(ctx, row, parent.id);
      ctx.delegationRequests.set(requestKey, { fingerprint, threadId: id });
      ctx.emit('delegation.changed', { threadId: parent.id });
      return structuredClone(agent);
    },
    'delegation.send': async (params) => {
      if (params.requestId.startsWith('result:')) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'requestId prefix result: is reserved' });
      const sender = ctx.thread(params.threadId);
      const far = sender.parentThreadId ? undefined : (ctx.delegationAgents.get(sender.id) ?? []).find(row => row.threadId === params.toThreadId && row.machine !== undefined);
      if (far) return sendThere(ctx, sender, far, params);
      const recipient = ctx.thread(params.toThreadId);
      const root = delegationRoot(ctx, sender.id);
      const direct = sender.parentThreadId ? recipient.id === sender.parentThreadId : recipient.parentThreadId === sender.id;
      if (!direct) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'toThreadId must be the parent or a direct child' });
      const body = params.text.trim();
      if (!body || body.length > 4000) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'text must contain 1 to 4000 characters' });
      const key = `${sender.id}:${params.requestId}`;
      const fingerprint = JSON.stringify([recipient.id, body]);
      const prior = ctx.delegationSendRequests.get(key);
      if (prior) {
        if (prior.fingerprint !== fingerprint) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'requestId already used for different content' });
        return structuredClone(prior.letter);
      }
      const config = delegationConfig(ctx, root);
      if (ctx.thread(root).archived || sender.archived || recipient.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation messages require an unarchived parent and threads' });
      if (!config.enabled || config.paused) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation is disabled or paused' });
      // As the core: a parent's message to a child waiting on a question answers it.
      const reply = sender.parentThreadId ? null : delegationReply([...ctx.pendingQuestions.values()].map(entry => entry.request).filter(request => request.threadId === recipient.id), body);
      if (typeof reply === 'string') throw new RpcFailure({ code: RpcErrorCode.Refused, message: reply });
      const question = reply?.question, answer = reply?.answer;
      const letter: AgentLetter = {
        id: `letter-${++ctx.seq}`,
        origin: 'user',
        from: { coreId: 'local', threadId: sender.id, title: sender.title, project: ctx.projects.find(project => project.id === sender.projectId)?.name, machine: 'Boite', resources: '', status: sender.status, mode: 'team' },
        to: { coreId: 'local', threadId: recipient.id }, toTitle: recipient.title, toProject: ctx.projects.find(project => project.id === recipient.projectId)?.name, toMachine: 'Boite',
        text: body, replyTo: null, createdAt: ctx.now(), expiresAt: ctx.now() + 15 * 60_000,
        status: question ? 'delivered' : 'received', error: null, ...(question ? { answered: question.id } : {})
      };
      if (question && answer) {
        ctx.pendingQuestions.get(question.id)?.resolve(answer);
        ctx.pendingQuestions.delete(question.id);
      }
      ctx.delegationLetters.set(root, [...(ctx.delegationLetters.get(root) ?? []), letter]);
      ctx.delegationSendRequests.set(key, { fingerprint, letter });
      ctx.emit('delegation.changed', { threadId: root });
      return structuredClone(letter);
    },
    'delegation.stop': async (params) => {
      const caller = ctx.thread(params.threadId);
      const root = caller.parentThreadId ?? caller.id;
      if (caller.parentThreadId && params.agentId && params.agentId !== caller.id) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'a delegated child can only stop itself' });
      }
      const target = params.agentId ?? (caller.parentThreadId ? caller.id : undefined);
      const stopped = await stopDelegation(ctx, root, target);
      ctx.emit('delegation.changed', { threadId: root });
      return { stopped };
    },
    // The core's resume also hands over held mail and sends stopped children a continuation; the fake lifts the pause.
    'delegation.resume': async (params) => {
      const root = delegationRoot(ctx, params.threadId);
      const { pausedBy: _by, pausedAt: _at, ...config } = delegationConfig(ctx, root);
      const unpaused = config.paused;
      if (unpaused) {
        ctx.delegationConfigs.set(root, { ...config, paused: false });
        ctx.emit('delegation.changed', { threadId: root });
      }
      // A model change a stopped child holds applies before it goes on, as in the core.
      for (const row of ctx.delegationAgents.get(root) ?? []) {
        if (row.machine !== undefined || (params.agentId !== undefined && row.threadId !== params.agentId)) continue;
        const last = ctx.threads.get(row.threadId)?.turns.at(-1)?.status;
        if (last === 'stopped' || last === 'error') ctx.agentModels.resuming(row.threadId, () => {});
      }
      return { unpaused, agents: [], runs: [] };
    },
  } satisfies Partial<FakeMethods>;
}
