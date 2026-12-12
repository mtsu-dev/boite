import type { ServerConnection } from './connection.ts';

const SLICE_MS = 4;
const MAX_PENDING_FRAMES = 4096;
const MAX_PENDING_BYTES = 64 * 1024 * 1024;
const MAX_CONNECTION_FRAMES = 1024;
const MAX_CONNECTION_BYTES = 32 * 1024 * 1024;
const MAX_ACTIVE = 64;
/** Long agent waits must leave 16 slots for the UI, paired devices and new hellos. */
const MAX_AGENT_ACTIVE = MAX_ACTIVE - 16;
const MAX_ACTIVE_PER_CONNECTION = 8;
/** Slow reads leave two of a connection's slots to everything else: a tap is answered while pull requests load. */
const MAX_BACKGROUND_PER_CONNECTION = MAX_ACTIVE_PER_CONNECTION - 2;
/**
 * The background lane: methods that wait on a subprocess or the network,
 * often for one to five seconds. Everything else is interactive.
 */
export const BACKGROUND_METHODS: ReadonlySet<string> = new Set([
  'providers.probe', // May start an agent and wait for its model list.
  'delegation.models', // Reads model lists locally or from another machine.
  'quotas.list', // A refresh waits for the providers' usage reports.
  'threads.pullRequest', // The branch's pull request and its checks, read from the forge.
  'threads.pullRequests', // The linked pull requests; a refresh reads each from the forge.
  'threads.pullRequestFiles', // A page of a pull request's files and patches, from the forge.
  'threads.pullRequestReview', // A pull request's reviews and comments, from the forge.
  'git.status', // Runs git status, and git diff for the counts, in the thread's checkout.
  'git.diff', // Runs git to read both sides of a file.
  'worktrees.list', // Runs git worktree list, then git status in each worktree.
]);
/**
 * Requests of closed connections whose handlers still run. A handler that
 * ignores its signal keeps running after its slot came back: past these caps
 * new requests are refused, so reconnecting clients cannot pile them up.
 */
const MAX_DETACHED = MAX_ACTIVE;
const MAX_AGENT_DETACHED = MAX_AGENT_ACTIVE;

function fromAgent(connection: ServerConnection): boolean {
  return connection.authenticated && connection.identity.principal === 'agent';
}

interface Frame {
  raw: string;
  /** Its place among the connection's frames, both lanes together. */
  seq: number;
  background: boolean;
  resolve(): void;
  reject(error: unknown): void;
}
/** A started request: `detach` gives its slot back when its client leaves, `free` its budget once at its end. */
interface Started {
  controller: AbortController;
  detach(): void;
  free(): void;
}
export interface FrameQueueOptions {
  /** Answers a request refused while closed connections' requests still run. */
  refuse(connection: ServerConnection, raw: string, message: string): void;
  /** Reports the first refusal of each episode. */
  warn(message: string): void;
}
export interface FrameQueueCounts {
  active: number;
  activeAgents: number;
  detached: number;
  detachedAgents: number;
}

/** The method a frame names, read without parsing it. */
export function methodOf(raw: string): string {
  return /"method"\s*:\s*"([^"\\]{1,100})"/.exec(raw)?.[1] ?? '(unnamed)';
}
/** One lane of a connection's queued frames, in arrival order. */
interface Lane {
  frames: Frame[];
  head: number;
}
interface Pending {
  interactive: Lane;
  background: Lane;
  /** Frames queued in both lanes. */
  size: number;
  bytes: number;
  seq: number;
}

/**
 * Round-robin requests leave time for HTTP, streamed replies and other clients.
 * Each connection has two lanes, interactive and background (`BACKGROUND_METHODS`):
 * its frames start in arrival order, but once background requests hold
 * `MAX_BACKGROUND_PER_CONNECTION` of its slots, its first queued interactive
 * frame goes ahead of the background ones that wait.
 */
export class FrameQueue {
  readonly #pending = new Map<ServerConnection, Pending>();
  readonly #disconnected = new WeakSet<ServerConnection>();
  readonly #activeByConnection = new Map<ServerConnection, number>();
  readonly #backgroundByConnection = new Map<ServerConnection, number>();
  readonly #started = new Map<ServerConnection, Set<Started>>();
  readonly #retained = new Map<ServerConnection, { count: number; bytes: number }>();
  #active = 0;
  #activeAgents = 0;
  #detached = 0;
  #detachedAgents = 0;
  /** Detached requests by method: every one, and those of agents. */
  readonly #detachedMethods = new Map<string, { all: number; agents: number }>();
  #warned = false;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #queued = false;
  #sliceStart: number | null = null;
  #sliceReset: ReturnType<typeof setImmediate> | null = null;
  private count = 0;
  private bytes = 0;
  #closed = false;

  /**
   * `signal` aborts when the request's connection closes: its slot is free
   * again by then, and the handler stops what waits only for that caller.
   */
  constructor(
    private readonly handle: (connection: ServerConnection, raw: string, signal: AbortSignal) => Promise<void>,
    private readonly options: FrameQueueOptions = { refuse: () => {}, warn: () => {} },
  ) {}

  get counts(): FrameQueueCounts {
    return { active: this.#active, activeAgents: this.#activeAgents, detached: this.#detached, detachedAgents: this.#detachedAgents };
  }

  enqueue(connection: ServerConnection, raw: string): Promise<void> {
    if (this.#closed || this.#disconnected.has(connection)) return Promise.resolve();
    if (this.#saturated(connection)) {
      this.#refuseDetached(connection, raw);
      return Promise.resolve();
    }
    // UTF-16 size bounds the retained strings, including frames full of non-ASCII text.
    const bytes = raw.length * 2;
    const retained = this.#retained.get(connection) ?? { count: 0, bytes: 0 };
    if (retained.count >= MAX_CONNECTION_FRAMES || retained.bytes + bytes > MAX_CONNECTION_BYTES) {
      this.#refuse(connection, `RPC connection queue exceeds ${MAX_CONNECTION_FRAMES} frames or ${MAX_CONNECTION_BYTES} bytes; reconnect`);
      return Promise.resolve();
    }
    while (this.count >= MAX_PENDING_FRAMES || this.bytes + bytes > MAX_PENDING_BYTES) {
      // Reclaim the largest queued contribution, rather than disconnecting the
      // next reader because another connection spent the shared capacity.
      const byBytes = this.bytes + bytes > MAX_PENDING_BYTES;
      let victim: ServerConnection | undefined, largest = 0;
      for (const [candidate, queue] of this.#pending) {
        const size = byBytes ? queue.bytes : queue.size;
        if (size > largest) { largest = size; victim = candidate; }
      }
      // Active and detached handlers retain their budget until completion and cannot be dropped.
      this.#refuse(victim ?? connection, `RPC queue exceeds ${MAX_PENDING_FRAMES} frames or ${MAX_PENDING_BYTES} bytes; reconnect`);
      if (victim === undefined || victim === connection) return Promise.resolve();
    }
    const queue = this.#pending.get(connection) ?? { interactive: { frames: [], head: 0 }, background: { frames: [], head: 0 }, size: 0, bytes: 0, seq: 0 };
    this.#pending.set(connection, queue);
    const background = BACKGROUND_METHODS.has(methodOf(raw));
    const seq = queue.seq++;
    queue.size++;
    this.count++;
    this.bytes += bytes;
    queue.bytes += bytes;
    retained.count++;
    retained.bytes += bytes;
    this.#retained.set(connection, retained);
    const lane = background ? queue.background : queue.interactive;
    const result = new Promise<void>((resolve, reject) => lane.frames.push({ raw, seq, background, resolve, reject }));
    this.#schedule();
    return result;
  }

  drop(connection: ServerConnection): void {
    this.#disconnected.add(connection);
    // A started handler nobody waits for gives its slot back now, not when it resolves:
    // handlers stuck on a gone client must not starve the next ones. It counts as
    // detached, and keeps its byte budget, until it really ends.
    const started = this.#started.get(connection);
    this.#started.delete(connection);
    for (const request of started ?? []) {
      request.detach();
      request.controller.abort(new Error('the client closed its connection'));
    }
    const queue = this.#pending.get(connection);
    if (!queue) return;
    this.#pending.delete(connection);
    const frames = [...queue.interactive.frames.slice(queue.interactive.head), ...queue.background.frames.slice(queue.background.head)].sort((a, b) => a.seq - b.seq);
    for (const frame of frames) {
      this.#release(connection, frame);
      frame.resolve();
    }
  }

  close(): void {
    this.#closed = true;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#clearSliceReset();
    this.#sliceStart = null;
    for (const connection of this.#pending.keys()) this.drop(connection);
  }

  #pump(): void {
    this.#timer = null;
    if (this.#sliceStart === null) {
      this.#sliceStart = performance.now();
      this.#armSliceReset();
    }
    const deadline = this.#sliceStart + SLICE_MS;
    let yielded = false;
    while (this.#pending.size > 0 && this.#active < MAX_ACTIVE) {
      if (performance.now() >= deadline) { yielded = true; break; }
      let available: [ServerConnection, Pending, Lane] | undefined;
      for (const [connection, queue] of this.#pending) {
        if ((this.#activeByConnection.get(connection) ?? 0) >= MAX_ACTIVE_PER_CONNECTION
          || (fromAgent(connection) && this.#activeAgents >= MAX_AGENT_ACTIVE)) continue;
        const lane = this.#nextLane(connection, queue);
        if (lane !== null) { available = [connection, queue, lane]; break; }
      }
      if (!available) return;
      const [connection, queue, lane] = available;
      const frame = lane.frames[lane.head++]!;
      const refused = this.#saturated(connection);
      queue.bytes -= frame.raw.length * 2;
      queue.size--;
      delete lane.frames[lane.head - 1];
      if (lane.head >= 128 && lane.head * 2 >= lane.frames.length) {
        lane.frames = lane.frames.slice(lane.head);
        lane.head = 0;
      }
      this.#pending.delete(connection);
      if (queue.size > 0) this.#pending.set(connection, queue);
      if (refused) {
        // Queued before the cap filled: refused now, never left waiting.
        this.#release(connection, frame);
        this.#refuseDetached(connection, frame.raw);
        frame.resolve();
        continue;
      }
      this.#active++;
      const agent = fromAgent(connection);
      if (agent) this.#activeAgents++;
      this.#activeByConnection.set(connection, (this.#activeByConnection.get(connection) ?? 0) + 1);
      const background = frame.background;
      if (background) this.#backgroundByConnection.set(connection, (this.#backgroundByConnection.get(connection) ?? 0) + 1);
      let state: 'active' | 'detached' | 'freed' = 'active', method = '';
      const leaveActive = () => {
        this.#active--;
        if (agent) this.#activeAgents--;
        const remaining = (this.#activeByConnection.get(connection) ?? 1) - 1;
        if (remaining === 0) this.#activeByConnection.delete(connection);
        else this.#activeByConnection.set(connection, remaining);
        if (!background) return;
        const slow = (this.#backgroundByConnection.get(connection) ?? 1) - 1;
        if (slow === 0) this.#backgroundByConnection.delete(connection);
        else this.#backgroundByConnection.set(connection, slow);
      };
      const request: Started = {
        controller: new AbortController(),
        detach: () => {
          if (state !== 'active') return;
          state = 'detached';
          leaveActive();
          method = methodOf(frame.raw);
          this.#detached++;
          if (agent) this.#detachedAgents++;
          const counted = this.#detachedMethods.get(method) ?? { all: 0, agents: 0 };
          counted.all++;
          if (agent) counted.agents++;
          this.#detachedMethods.set(method, counted);
          this.#schedule();
        },
        free: () => {
          if (state === 'freed') return;
          if (state === 'active') leaveActive();
          else {
            this.#detached--;
            if (agent) this.#detachedAgents--;
            const counted = this.#detachedMethods.get(method)!;
            counted.all--;
            if (agent) counted.agents--;
            if (counted.all === 0) this.#detachedMethods.delete(method);
          }
          state = 'freed';
          this.#release(connection, frame);
          if (!this.#saturated(null)) this.#warned = false;
          this.#schedule();
        },
      };
      const started = this.#started.get(connection) ?? new Set<Started>();
      started.add(request);
      this.#started.set(connection, started);
      const complete = () => {
        request.free();
        const own = this.#started.get(connection);
        own?.delete(request);
        if (own?.size === 0) this.#started.delete(connection);
      };
      try { void this.handle(connection, frame.raw, request.controller.signal).then(() => { complete(); frame.resolve(); }, error => { complete(); frame.reject(error); }); }
      catch (error) { complete(); frame.reject(error); }
    }
    if (this.#active < MAX_ACTIVE) this.#schedule(yielded);
  }

  /**
   * The lane whose first frame this connection starts next, or null when it
   * starts none now: the earlier of the two heads, unless that one is
   * background and the connection already runs its share of those.
   */
  #nextLane(connection: ServerConnection, queue: Pending): Lane | null {
    const interactive = queue.interactive.frames[queue.interactive.head];
    const background = queue.background.frames[queue.background.head];
    if (background !== undefined && (interactive === undefined || background.seq < interactive.seq)
      && (this.#backgroundByConnection.get(connection) ?? 0) < MAX_BACKGROUND_PER_CONNECTION) return queue.background;
    return interactive === undefined ? null : queue.interactive;
  }

  #armSliceReset(): void {
    if (this.#sliceReset !== null) return;
    this.#sliceReset = setImmediate(() => {
      this.#sliceReset = null;
      this.#sliceStart = null;
    });
    this.#sliceReset.unref?.();
  }

  #clearSliceReset(): void {
    if (this.#sliceReset !== null) clearImmediate(this.#sliceReset);
    this.#sliceReset = null;
  }

  #schedule(yieldMacro = false): void {
    if (this.#closed || this.#pending.size === 0 || this.#timer !== null) return;
    const spent = this.#sliceStart === null ? 0 : performance.now() - this.#sliceStart;
    if (yieldMacro || spent >= SLICE_MS) {
      this.#clearSliceReset();
      this.#timer = setTimeout(() => { this.#sliceStart = null; this.#pump(); }, 0);
      return;
    }
    if (this.#queued) return;
    this.#queued = true;
    queueMicrotask(() => {
      this.#queued = false;
      if (!this.#closed && this.#timer === null) this.#pump();
    });
  }

  /** Whether detached requests fill a cap this connection's request falls under; `null` asks for an agent. */
  #saturated(connection: ServerConnection | null): boolean {
    if (this.#detached >= MAX_DETACHED) return true;
    return (connection === null || fromAgent(connection)) && this.#detachedAgents >= MAX_AGENT_DETACHED;
  }

  #refuseDetached(connection: ServerConnection, raw: string): void {
    const all = this.#detached >= MAX_DETACHED;
    const counted = [...this.#detachedMethods]
      .map(([method, count]) => [method, all ? count.all : count.agents] as const)
      .filter(([, count]) => count > 0)
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    const running = all ? this.#detached : this.#detachedAgents;
    const whose = all ? 'closed connections' : 'closed agent connections';
    const list = counted.map(([method, count]) => `${method} x${count}`).join(', ');
    const message = `${running} requests of ${whose} still run (${list}); this request is refused until they end`;
    this.options.refuse(connection, raw, message);
    if (this.#warned) return;
    this.#warned = true;
    this.options.warn(`RPC refused new requests: ${running} requests of ${whose} still run after their clients left (${list})`);
  }

  #refuse(connection: ServerConnection, reason: string): void {
    connection.close(1013, reason);
    this.drop(connection);
  }

  #release(connection: ServerConnection, frame: Frame): void {
    const bytes = frame.raw.length * 2;
    this.count--;
    this.bytes -= bytes;
    const retained = this.#retained.get(connection)!;
    retained.count--;
    retained.bytes -= bytes;
    if (retained.count === 0) this.#retained.delete(connection);
  }
}
