import type { MemoryKillReason, MemoryState } from '@boite/contracts';

export interface MemoryProcess {
  threadId: string;
  pid: number;
  exe: string;
  bytes: number;
  root: boolean;
}

/**
 * What a scope stopped instead of the process the guard picked
 * (`ProcRegistry.memoryRelief`): the agent browser unloads a sleeping tab's
 * page rather than lose a process by its pid.
 */
export interface MemoryShed {
  exe: string;
  pid?: number;
  bytes?: number;
}

export interface MemorySample {
  availableBytes: number | null;
  reserveBytes: number;
  budgetBytes: number;
  quotaBytes: number;
  agentBytes: number;
  processes: MemoryProcess[];
  at: number;
}

export interface MemoryPolicy {
  state: MemoryState;
  recoverySamples: number;
  nextKillAt: Map<string, number>;
  reportedEmpty: Set<string>;
  /** Per thread, the program last stopped, how many times in a row and when it last counted. */
  repeats: Map<string, { exe: string; count: number; at: number }>;
}

export function initialMemoryPolicy(): MemoryPolicy {
  return { state: 'ok', recoverySamples: 0, nextKillAt: new Map(), reportedEmpty: new Set(), repeats: new Map() };
}

/**
 * Stops of one program in a row after which the guard leaves it running: a
 * program that comes straight back (a browser the panel reopens) only turns
 * each stop into one more notice.
 */
export const REPEATED_STOPS = 3;
/** How long a thread's program must leave the guard alone before its stops count afresh. */
export const REPEAT_WINDOW_MS = 60_000;

/**
 * Whether the per-conversation quota applies to a thread. A plugin's desktop
 * app runs under `plugin:<id>:app` (`plugins/apps.ts`): an app of its own with
 * a web view, not a conversation, so only the shared budget and the machine
 * reserve can stop it.
 */
export function holdsConversationQuota(threadId: string): boolean {
  return !/^plugin:[^:]+:app$/.test(threadId);
}

/** The most a machine-reserve floor asks of a thread, whatever the reserve. */
const MACHINE_KILL_FLOOR_BYTES = 256 * 1024 * 1024;

/**
 * What a thread must hold before the machine reserve stops one of its
 * processes: an eighth of the reserve, at most 256 MiB. Below it the shortage
 * comes from other programs and the kill frees too little to restore anything.
 */
function machineKillFloor(reserveBytes: number): number {
  return Math.min(MACHINE_KILL_FLOOR_BYTES, reserveBytes / 8);
}

/**
 * A sign-in the user is answering, in its terminal or over ACP (`accounts.ts`,
 * `loginThreadId`): stopping it fails the sign-in and the next try costs the
 * same, so the guard looks past it to the conversations.
 */
function signingIn(threadId: string): boolean {
  return threadId.startsWith('login:');
}

/** Pure decisions. Each offending thread gets at most one victim per sample. */
export function decideMemory(previous: MemoryPolicy, sample: MemorySample): {
  policy: MemoryPolicy;
  kills: { process: MemoryProcess; reason: MemoryKillReason; limitBytes: number }[];
  nothingKillable: string[];
  /** Programs left running from this sample on, each reported once. */
  leftRunning: MemoryProcess[];
} {
  const totals = new Map<string, number>();
  for (const process of sample.processes) {
    if (!signingIn(process.threadId)) totals.set(process.threadId, (totals.get(process.threadId) ?? 0) + process.bytes);
  }
  const targets = new Map<string, { reason: MemoryKillReason; limitBytes: number }>();
  for (const [threadId, bytes] of totals) {
    if (bytes > sample.quotaBytes && holdsConversationQuota(threadId)) targets.set(threadId, { reason: 'thread-quota', limitBytes: sample.quotaBytes });
  }
  const overBudget = sample.agentBytes > sample.budgetBytes;
  const underReserve = sample.availableBytes !== null && sample.availableBytes < sample.reserveBytes;
  const machineFloor = machineKillFloor(sample.reserveBytes);
  if (overBudget || underReserve) {
    const [heaviest, heaviestBytes = 0] = [...totals].sort((a, b) => b[1] - a[1])[0] ?? [];
    // Under the reserve alone, other programs may hold the memory: a thread
    // lighter than the floor is not the cause and stopping it frees nothing.
    const counts = overBudget || heaviestBytes >= machineFloor;
    if (heaviest !== undefined && counts && !targets.has(heaviest)) targets.set(heaviest, {
      reason: overBudget ? 'budget' : 'machine',
      limitBytes: overBudget ? sample.budgetBytes : sample.reserveBytes,
    });
  }
  const policy: MemoryPolicy = {
    ...previous, nextKillAt: new Map(previous.nextKillAt), reportedEmpty: new Set(previous.reportedEmpty),
    repeats: new Map(previous.repeats),
  };
  if (targets.size || overBudget || underReserve) {
    policy.state = 'critical';
    policy.recoverySamples = 0;
  } else if (sample.availableBytes === null) {
    policy.recoverySamples = 0;
  } else if (++policy.recoverySamples >= 2) {
    policy.state = 'ok';
    policy.recoverySamples = 0;
  }
  for (const threadId of policy.reportedEmpty) if (!targets.has(threadId)) policy.reportedEmpty.delete(threadId);
  for (const [threadId, until] of policy.nextKillAt) if (sample.at >= until) policy.nextKillAt.delete(threadId);
  for (const [threadId, repeat] of policy.repeats) if (sample.at - repeat.at >= REPEAT_WINDOW_MS) policy.repeats.delete(threadId);
  const kills: ReturnType<typeof decideMemory>['kills'] = [];
  const nothingKillable: string[] = [];
  const leftRunning: MemoryProcess[] = [];
  for (const [threadId, limit] of targets) {
    const killable = sample.processes.filter(process => process.threadId === threadId && !process.root && process.pid > 0)
      .sort((a, b) => b.bytes - a.bytes);
    // A helper of a few MB beside a heavy protected root (an agent's sign-in
    // process) is not what fills the machine: stopping it only breaks the agent.
    const worthStopping = limit.reason !== 'machine' || killable.reduce((sum, process) => sum + process.bytes, 0) >= machineFloor;
    const victim = worthStopping ? killable[0] : undefined;
    const repeat = policy.repeats.get(threadId);
    const same = victim !== undefined && repeat?.exe === victim.exe;
    if (victim === undefined) {
      if (!policy.reportedEmpty.has(threadId)) nothingKillable.push(threadId);
      policy.reportedEmpty.add(threadId);
    } else if (same && repeat.count >= REPEATED_STOPS) {
      // Left running for as long as it keeps the thread over: the window restarts.
      policy.repeats.set(threadId, { ...repeat, at: sample.at });
      if (!policy.reportedEmpty.has(threadId)) leftRunning.push(victim);
      policy.reportedEmpty.add(threadId);
    } else if (!policy.nextKillAt.has(threadId)) {
      policy.reportedEmpty.delete(threadId);
      kills.push({ process: victim, ...limit });
      policy.nextKillAt.set(threadId, sample.at + 3000);
      policy.repeats.set(threadId, { exe: victim.exe, count: same ? repeat.count + 1 : 1, at: sample.at });
    }
  }
  return { policy, kills, nothingKillable, leftRunning };
}
