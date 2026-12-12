import type { Account, AgentResourceSnapshot, ResourceByteUsage, ThreadId, ThreadLoad, ThreadSummary } from '@boite/contracts';
import type { ProcessPlatform, ProcessSample } from './platform/types.ts';

export const RESOURCE_WATCH_MS = 6000;

/**
 * The core's own peak resident memory when it starts a child, on Linux; 0
 * elsewhere. Linux keeps a process's high-water mark across exec and a child
 * starts as a copy of the core, so its maxRSS reads the core's peak until its
 * own program grows past it (measured with Bun 1.4: `true` and `git --version`
 * read the core's peak to within 128 KiB). Node's unit: KiB.
 */
export function inheritedPeak(): number {
  return process.platform === 'linux' ? process.resourceUsage().maxRSS * 1024 : 0;
}
/** What a child may add to the core's pages before its own program runs. */
const INHERITED_SLACK = 1024 * 1024;

/**
 * A Bun child's own counters, null once Bun has none. Bun reports cpuTime in
 * microseconds, as BigInt on Windows. Its peak memory is null when it is no
 * higher than `inherited`, the core's own (`inheritedPeak`): the child's
 * stayed under it, unmeasured.
 */
export function bunUsage(proc: { resourceUsage(): { cpuTime: { total: number | bigint }; maxRSS: number | bigint } | undefined }, inherited = 0): { cpuMs: number; peakMemoryBytes: number | null } | null {
  const usage = proc.resourceUsage();
  if (!usage) return null;
  const peak = Number(usage.maxRSS);
  return { cpuMs: Math.round(Number(usage.cpuTime.total) / 1000), peakMemoryBytes: inherited > 0 && peak <= inherited + INHERITED_SLACK ? null : peak };
}

/** A just-started child's counters, read against the core's peak at its start (`inheritedPeak`). */
export function bunUsageOf(proc: Parameters<typeof bunUsage>[0]): () => ReturnType<typeof bunUsage> {
  const inherited = inheritedPeak();
  return () => bunUsage(proc, inherited);
}

/** Detailed OS counters are collected only while at least one visible client asks. */
export class ResourceWatches {
  readonly #leases = new Map<string, number>();

  constructor(private readonly now: () => number = Date.now) {}

  set(connectionId: string, watch: boolean | undefined): void {
    if (watch === true) this.#leases.set(connectionId, this.now() + RESOURCE_WATCH_MS);
    else if (watch === false) this.#leases.delete(connectionId);
  }

  remove(connectionId: string): void { this.#leases.delete(connectionId); }

  active(): boolean {
    const now = this.now();
    for (const [id, until] of this.#leases) if (until <= now) this.#leases.delete(id);
    return this.#leases.size > 0;
  }

  clear(): void { this.#leases.clear(); }
}

export function unavailableResourceBytes(note = 'No supported per-agent counter'): ResourceByteUsage {
  return { readBytes: null, writeBytes: null, readBytesPerSecond: null, writeBytesPerSecond: null,
    sampledAt: null, since: null, coverage: 'unavailable', source: 'unavailable', note };
}

/** What a row of the snapshot names: a thread, or a sign-in (`resourceOwners`). */
type ResourceOwner = Pick<ThreadSummary, 'id' | 'title' | 'providerId' | 'model' | 'status' | 'projectId' | 'parentThreadId'>;

/**
 * The thread each live id belongs to. A sign-in runs under `login:<accountId>`
 * (accounts.ts, `loginThreadId`) and has no thread: its row is named after its
 * provider, `login:<providerId>`, so the account's id stays out of the
 * snapshot; a second sign-in of the same provider takes `:2`.
 */
export function resourceOwners(journal: { getThread(id: ThreadId): ThreadSummary | null; getAccount(id: string): Account | null }): (threadId: ThreadId) => ResourceOwner | null {
  const signIns = new Map<string, number>();
  return threadId => {
    const thread = journal.getThread(threadId);
    if (thread !== null || !threadId.startsWith('login:')) return thread;
    const account = journal.getAccount(threadId.slice('login:'.length));
    if (account === null) return null;
    const count = (signIns.get(account.providerId) ?? 0) + 1;
    signIns.set(account.providerId, count);
    return { id: count === 1 ? `login:${account.providerId}` : `login:${account.providerId}:${count}`, title: 'Sign-in',
      providerId: account.providerId, model: null, status: 'running', projectId: null, parentThreadId: null };
  };
}

/** A safe projection of thread identity and current measurements for phones. */
function resourceSnapshot(
  sampledAt: number,
  live: ThreadId[],
  threadOf: (threadId: ThreadId) => ResourceOwner | null,
  loadOf: (threadId: ThreadId) => ThreadLoad | null,
  details: ReadonlyMap<ThreadId, { disk: ResourceByteUsage; network: ResourceByteUsage }>,
  availability: ReadonlyMap<ThreadId, { cpu: boolean; memory: boolean }>,
): AgentResourceSnapshot {
  return { sampledAt, agents: live.flatMap(threadId => {
    const thread = threadOf(threadId);
    if (thread === null) return [];
    const load = loadOf(threadId) ?? { processes: 0, cpuPercent: 0, memoryBytes: 0 };
    const measured = details.get(threadId);
    return [{ threadId: thread.id, title: thread.title, providerId: thread.providerId, model: thread.model,
      status: thread.status, projectId: thread.projectId, parentThreadId: thread.parentThreadId ?? null,
      load, loadAvailable: availability.get(threadId) ?? { cpu: false, memory: false },
      disk: measured?.disk ?? unavailableResourceBytes('No current per-agent storage sample'),
      network: measured?.network ?? unavailableResourceBytes('No current per-agent network sample') }];
  }) };
}

/** Connection demand and measured DTO state remain separate from process ownership. */
export class ResourceCollection {
  readonly #watches = new ResourceWatches();
  readonly #details = new Map<ThreadId, { disk: ResourceByteUsage; network: ResourceByteUsage }>();
  readonly #availability = new Map<ThreadId, { cpu: boolean; memory: boolean }>();
  active = false;
  sampledAt = Date.now();

  readonly #platform: ProcessPlatform;

  constructor(platform: ProcessPlatform) {
    this.#platform = platform;}

  watch(connectionId: string, watch: boolean | undefined): void { this.#watches.set(connectionId, watch); this.sync(); }
  unwatch(connectionId: string): void { this.#watches.remove(connectionId); this.sync(); }

  sync(): void {
    const active = this.#watches.active();
    if (active === this.active) return;
    this.active = active;
    this.#details.clear();
    this.#platform.watchResources?.(active);
  }

  sample(threadId: ThreadId, sample: ProcessSample | null): void {
    this.#availability.set(threadId, {
      cpu: sample !== null && (sample.cpuMeasured ?? this.#platform.capability().os !== 'macos'),
      memory: sample !== null && (sample.memoryMeasured ?? true),
    });
    if (this.active && sample?.resources) this.#details.set(threadId, sample.resources);
    else this.#details.delete(threadId);
  }

  snapshot(live: ThreadId[], threadOf: (threadId: ThreadId) => ResourceOwner | null, loadOf: (threadId: ThreadId) => ThreadLoad | null): AgentResourceSnapshot {
    return resourceSnapshot(this.sampledAt, live, threadOf, loadOf, this.#details, this.#availability);
  }

  availability(threadId: ThreadId): { cpu: boolean; memory: boolean } {
    return this.#availability.get(threadId) ?? { cpu: false, memory: false };
  }

  forget(threadId: ThreadId): void { this.#details.delete(threadId); this.#availability.delete(threadId); }
  close(): void { this.#watches.clear(); this.sync(); }
}

export interface ByteCounter { identity: string; readBytes: number; writeBytes: number }

/** Totals describe only observed deltas, never unobserved execution lifetime. */
export class ObservedBytes {
  #previous = new Map<string, ByteCounter>();
  #at: number | null = null;
  #since: number | null = null;
  private readBytes = 0;
  private writeBytes = 0;

  sample(counters: ByteCounter[], at: number, source: ResourceByteUsage['source'], note: string): ResourceByteUsage {
    const elapsed = this.#at === null ? 0 : at - this.#at;
    let read = 0;
    let write = 0;
    const next = new Map<string, ByteCounter>();
    for (const counter of counters) {
      // One socket or task appears once even when multiple descriptors reference it.
      if (next.has(counter.identity)) continue;
      next.set(counter.identity, counter);
      const before = this.#previous.get(counter.identity);
      if (before === undefined || elapsed <= 0) continue;
      if (counter.readBytes >= before.readBytes) read += counter.readBytes - before.readBytes;
      if (counter.writeBytes >= before.writeBytes) write += counter.writeBytes - before.writeBytes;
    }
    this.#previous = next;
    this.#since ??= at;
    this.#at = at;
    this.readBytes += read;
    this.writeBytes += write;
    return { readBytes: this.readBytes, writeBytes: this.writeBytes,
      readBytesPerSecond: elapsed > 0 ? read * 1000 / elapsed : null,
      writeBytesPerSecond: elapsed > 0 ? write * 1000 / elapsed : null,
      sampledAt: at, since: this.#since, coverage: 'partial', source, note };
  }
}
