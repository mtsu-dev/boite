import { threadActive, threadBusy, type DelegatedAgent } from '@boite/contracts';
import type { Store } from './store.svelte';
import { effortName } from './format';

/** The model a subagent runs on and its reasoning level, as its last turn ran them, else as its thread holds them: one wording in the dock, the chat card and the panel. */
export function agentModel(store: Pick<Store, 'modelOf'>, agent: DelegatedAgent): { provider: string; model: string | null; effort: string | null } {
  const choice = agent.lastTurn?.execution ?? agent.thread;
  const model = store.modelOf(choice);
  const effort = choice.effort ?? model?.effort?.default;
  return { provider: choice.providerId, model: model?.name ?? choice.model ?? null, effort: effort ? effortName(model, effort) : null };
}

/**
 * An idle thread alone is not evidence that its task completed. `background`:
 * its turn ended on its own background work, which wakes it, so it is still at
 * work. `interrupted`: that work ended without waking it.
 */
export function agentProgress(agent: DelegatedAgent) {
  const active = threadBusy(agent.thread);
  const wait = agent.thread.backgroundWait ?? null;
  const status = threadActive(agent.thread.status) ? agent.thread.status
    : wait?.state === 'waiting' ? 'background' as const
    : wait?.state === 'interrupted' ? 'interrupted' as const
    : agent.lastTurn?.status ?? agent.thread.status;
  return {
    active,
    status,
    // Its current or last turn, as the header and the sidebar count it (`runningSince`): a turn a restart resumed starts again.
    startedAt: agent.lastTurn?.startedAt ?? agent.lastTurn?.queuedAt ?? agent.thread.createdAt,
    finishedAt: active ? null : wait?.state === 'interrupted' ? wait.at : agent.lastTurn?.finishedAt ?? null
  };
}

/** The subagents that asked something of the user: a question or a permission open in their conversation, or one their core reports by name. */
export function askingAgents(store: Pick<Store, 'pendingQuestions' | 'pendingPermissions' | 'subagentQuestions'>, agents: readonly DelegatedAgent[]): Set<string> {
  return new Set([
    ...agents.filter(agent => agent.needsInput?.length).map(agent => agent.thread.id),
    ...store.pendingQuestions.map(ask => ask.threadId),
    ...store.pendingPermissions.map(ask => ask.threadId),
    ...(agents[0]?.thread.parentThreadId ? store.subagentQuestions(agents[0].thread.parentThreadId).map(child => child.threadId) : [])
  ]);
}

export function teamProgress(agents: DelegatedAgent[]) {
  const states = agents.map(agentProgress);
  return {
    active: states.some(state => state.active),
    completed: states.filter(state => state.status === 'done').length,
    failed: states.filter(state => state.status === 'error').length,
    stopped: states.filter(state => state.status === 'stopped').length,
    interrupted: states.filter(state => state.status === 'interrupted').length,
    startedAt: states.length ? Math.min(...states.map(state => state.startedAt)) : null,
    finishedAt: states.length && states.every(state => state.finishedAt !== null)
      ? Math.max(...states.map(state => state.finishedAt!)) : null
  };
}

export interface TeamLaunch {
  /** The timeline row's id: the message the launch followed, or the thread's start. */
  id: string;
  createdAt: number;
  agents: DelegatedAgent[];
}

/**
 * The subagents a timeline shows, one card per launch: the children started
 * after the same message share a card, placed where the first of them started,
 * and it stays there once they finish. A child older than every held message
 * belongs to history not loaded yet (`olderUnloaded`); it shows when that page
 * arrives, never at the top of the newer one. Likewise a child newer than every
 * held message waits for the newer page when the window stops short of the end
 * (`newerUnloaded`).
 */
export function teamLaunches(agents: readonly DelegatedAgent[], messages: readonly { id: string; createdAt: number }[], olderUnloaded: boolean, newerUnloaded = false): TeamLaunch[] {
  const launches = new Map<string, TeamLaunch>();
  for (const agent of [...agents].sort((a, b) => a.thread.createdAt - b.thread.createdAt)) {
    const at = agent.thread.createdAt;
    let low = 0;
    let high = messages.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (messages[middle]!.createdAt <= at) low = middle + 1;
      else high = middle;
    }
    const anchor = messages[low - 1];
    if (!anchor && olderUnloaded) continue;
    if (low === messages.length && newerUnloaded) continue;
    const id = `delegation:${anchor?.id ?? 'start'}`;
    const launch = launches.get(id);
    if (launch) launch.agents.push(agent);
    else launches.set(id, { id, createdAt: at, agents: [agent] });
  }
  return [...launches.values()];
}
