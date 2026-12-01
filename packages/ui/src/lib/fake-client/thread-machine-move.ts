import { threadActive, type Project, type RpcParams, type Thread, type ThreadMoveMachine } from '@boite/contracts';
import type { FakeContext, FakeMethods } from './context';
import { fakeCore } from './coordination';
import { createFakeThread, publishFakeThread } from './create-thread';
import { refusal } from './shared';

const basename = (path: string) => path.split(/[/\\]/).filter(Boolean).at(-1)?.toLowerCase();

export function assertFakeMachineWritable(thread: Thread): void {
  const status = thread.machineMove?.status;
  if (status === 'moved') throw refusal('This thread moved and is read-only here');
  if (status === 'moving' || status === 'confirming') throw refusal('This thread is moving to another machine');
}

export function cancelFakeMachineMoveForInput(ctx: FakeContext, thread: Thread): void {
  if (thread.machineMove?.status !== 'waiting') return;
  thread.machineMove = null;
  ctx.touch(thread);
}

function source(ctx: FakeContext, thread: Thread): Project {
  assertFakeMachineWritable(thread);
  const project = ctx.projects.find(project => project.id === thread.projectId && project.kind !== 'drafts' && !project.missing);
  if (!project || thread.archived || thread.incognito || thread.agentSessionId || thread.parentThreadId || thread.teamId || thread.councilId) {
    throw refusal('Only an active project conversation can move between machines');
  }
  return project;
}

function targets(ctx: FakeContext, project: Project): ThreadMoveMachine[] {
  return (ctx.roster?.cores ?? []).flatMap(({ coreId, name }) => {
    const peer = fakeCore(coreId);
    if (!peer || peer === ctx || peer.roster !== ctx.roster || !peer.settings.groupThreads) return [];
    return peer.projects.filter(entry => entry.kind !== 'drafts' && !entry.missing
      && !!entry.repository === !!project.repository && basename(entry.path) === basename(project.path))
      .map(entry => ({ coreId, machine: name, projectId: entry.id, project: entry.name }));
  });
}

async function transfer(ctx: FakeContext, thread: Thread, target: ThreadMoveMachine) {
  const project = source(ctx, thread);
  thread.machineMove = { status: 'moving', target };
  ctx.touch(thread);
  try {
    const peer = fakeCore(target.coreId);
    if (!peer || !targets(ctx, project).some(entry => entry.coreId === target.coreId && entry.projectId === target.projectId)) {
      throw refusal('The destination no longer has a matching project');
    }
    const accounts = peer.accounts.filter(account => account.status !== 'unauthenticated' && peer.providers.some(provider => provider.id === account.providerId && provider.available));
    const account = accounts.find(account => account.providerId === thread.providerId) ?? accounts[0];
    if (!account) throw refusal('No agent is signed in on the destination machine');
    const same = account.providerId === thread.providerId;
    const arrived = await createFakeThread(peer, {
      projectId: target.projectId, title: thread.title, providerId: account.providerId, accountId: account.id,
      ...(same ? { model: thread.model ?? undefined, effort: thread.effort, speed: thread.speed ?? null } : {}),
      ...(project.repository ? { worktree: {} } : {}),
    });
    arrived.titleSource = 'user';
    arrived.sessionGeneration = 1;
    let remaining = 48_000;
    const turns = new Map<string, Thread['turns'][number]>();
    for (const message of thread.messages.slice(-200).reverse()) {
      const text = message.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('\n').slice(0, 4000);
      if (!text) continue;
      if (text.length > remaining) break;
      remaining -= text.length;
      let turn = turns.get(message.turnId);
      if (!turn) {
        turn = { id: `turn-${++peer.seq}`, threadId: arrived.id, queuedAt: message.createdAt, startedAt: message.createdAt, finishedAt: message.createdAt, status: 'done', usage: null, error: null };
        turns.set(message.turnId, turn);
        arrived.turns.unshift(turn);
      }
      turn.queuedAt = turn.startedAt = message.createdAt;
      arrived.messages.unshift({ id: `m-${++peer.seq}`, threadId: arrived.id, turnId: turn.id, role: message.role, state: 'complete', createdAt: message.createdAt, parts: [{ type: 'text', text }] });
    }
    const link = { threadId: arrived.id, title: arrived.title, projectId: target.projectId, project: target.project, machine: target.machine };
    thread.machineMove = { status: 'moved', target, thread: link };
    publishFakeThread(peer, arrived);
  } catch (error) {
    thread.machineMove = { status: 'failed', target, reason: error instanceof Error ? error.message : String(error) };
  }
  return ctx.touch(thread);
}

export function applyFakeMachineMove(ctx: FakeContext, thread: Thread): void {
  if (thread.machineMove?.status === 'waiting' && !threadActive(thread.status) && !ctx.inFlight.has(thread.id)) {
    const { target } = thread.machineMove;
    void transfer(ctx, thread, target).catch(error => {
      thread.machineMove = { status: 'failed', target, reason: error instanceof Error ? error.message : String(error) };
      ctx.touch(thread);
    });
  }
}

type Managed = Pick<FakeMethods, 'threads.archive' | 'threads.remove' | 'threads.pin'>;

/**
 * As the core's `assertManageable`: archive, pin and delete wait only for a
 * transfer in flight. A moved source is managed like any thread and keeps its link.
 */
function manageable(ctx: FakeContext, methods: Managed): Managed {
  const fence = (threadId: string) => {
    const status = ctx.thread(threadId).machineMove?.status;
    if (status === 'moving' || status === 'confirming') throw refusal('This thread is moving to another machine');
  };
  return {
    'threads.archive': async params => { fence(params.threadId); return methods['threads.archive'](params); },
    'threads.remove': async params => { fence(params.threadId); return methods['threads.remove'](params); },
    'threads.pin': async params => { fence(params.threadId); return methods['threads.pin'](params); },
  };
}

export function fakeMachineMoveMethods(ctx: FakeContext, threads: Managed) {
  return {
    ...manageable(ctx, threads),
    'threads.moveMachines': async ({ threadId }) => targets(ctx, source(ctx, ctx.thread(threadId))),
    'threads.moveToMachine': async ({ threadId, coreId, projectId }) => {
      const thread = ctx.thread(threadId);
      const target = targets(ctx, source(ctx, thread)).find(entry => entry.coreId === coreId && entry.projectId === projectId);
      if (!target) throw refusal('The destination has no matching project');
      // As the core: a queued message would stay paused on a source that can no longer send it.
      if (ctx.composer.records.get(JSON.stringify(['inputs', thread.id]))?.value?.input.queued.length) {
        throw refusal('Send or clear the queued messages before moving this thread');
      }
      if (threadActive(thread.status) || ctx.inFlight.has(thread.id)) {
        thread.machineMove = { status: 'waiting', target };
        return ctx.touch(thread);
      }
      return transfer(ctx, thread, target);
    },
    'threads.moveMachineCancel': async ({ threadId }) => {
      const thread = ctx.thread(threadId);
      assertFakeMachineWritable(thread);
      thread.machineMove = null;
      return ctx.touch(thread);
    },
    'agent.proposeMachineMove': async ({ threadId, reason }: RpcParams<'agent.proposeMachineMove'>) => {
      const thread = ctx.thread(threadId);
      source(ctx, thread);
      if (!reason.trim() || reason.length > 500) throw refusal('reason: expected 1 to 500 characters');
      if (thread.machineMove?.status === 'waiting') throw refusal('The owner already chose a destination');
      thread.machineMove = { status: 'proposed', reason };
      ctx.touch(thread);
      return { ok: true };
    },
  } satisfies Pick<FakeMethods, keyof Managed | 'threads.moveMachines' | 'threads.moveToMachine' | 'threads.moveMachineCancel' | 'agent.proposeMachineMove'>;
}
