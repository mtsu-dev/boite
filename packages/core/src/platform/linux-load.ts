/**
 * A thread's load on Linux, read from procfs: CPU time from `/proc/<pid>/stat`
 * and resident memory from `/proc/<pid>/status`, summed over the thread's
 * registered processes and their descendants. The same stat line also
 * says when a process started, which the data directory lock asks.
 *
 * No native code: the reader and the clock are given, so
 * `test/linux-load.test.ts` runs every case on fake files, on any platform.
 */
import { readFileSync, readdirSync, readlinkSync } from 'node:fs';
import type { ProcessPlatform, ProcessSample } from './types.ts';
import { LinuxResources, type LinuxResourceProcess } from './linux-resources.ts';
import { captureSignals } from './posix-kill.ts';
import { cpuPercentForInterval } from './cpu.ts';

/**
 * The unit of the stat file's CPU fields. The kernel fixes the value it exports
 * to user space at 100 on every architecture Boite runs on, whatever its own tick.
 */
export const USER_HZ = 100;

/** File text or newline-separated directory entries; null when gone or unreadable. */
export type ProcRead = (path: string) => string | null;

/**
 * BoiteOS's agent tier: one `agents-<thread>.slice` per sandbox, one
 * `boiteos-agent-<thread>-<id>.scope` per agent CLI in it.
 */
export const BOITEOS_AGENT_SLICES = '/sys/fs/cgroup/agents.slice';

function readProc(path: string): string | null {
  try {
    if (path === '/proc' || path.endsWith('/task') || path.endsWith('/fd') || path === BOITEOS_AGENT_SLICES || (path.startsWith(`${BOITEOS_AGENT_SLICES}/`) && path.endsWith('.slice'))) {
      return readdirSync(path).join('\n');
    }
    if (path.endsWith('/cwd')) return readlinkSync(path);
    return readFileSync(path, 'utf8');
  } catch {
    return null;
  }
}

/** MemAvailable includes reclaimable pages; MemFree alone understates what agents can use. */
export function linuxMachineMemory(read: ProcRead = readProc): ReturnType<ProcessPlatform['machineMemory']> {
  const info = read('/proc/meminfo') ?? '';
  const total = /^MemTotal:\s+(\d+)\s+kB$/m.exec(info);
  const available = /^MemAvailable:\s+(\d+)\s+kB$/m.exec(info);
  if (total === null || available === null) return null;
  return { totalBytes: Number(total[1]) * 1024, availableBytes: Number(available[1]) * 1024 };
}

/**
 * The numbered field of a stat line. The command name (field 2) sits in
 * parentheses and may hold spaces or a `)`, so the fields are counted from the
 * last `)`.
 */
function statField(stat: string, field: number): number | null {
  const close = stat.lastIndexOf(')');
  if (close < 0) return null;
  // After ") ": field 3 (state) is index 0, so field n is index n - 3.
  const value = Number(stat.slice(close + 2).split(' ')[field - 3]);
  return Number.isFinite(value) ? value : null;
}

/** utime plus stime, fields 14 and 15 of the stat line, in clock ticks. */
export function cpuTicks(stat: string): number | null {
  const user = statField(stat, 14);
  const system = statField(stat, 15);
  if (user === null || system === null) return null;
  return user + system;
}

/** The command name, field 2 of a stat line: from the first `(` to the last `)`. */
function statComm(stat: string): string {
  return stat.slice(stat.indexOf('(') + 1, stat.lastIndexOf(')'));
}

/**
 * The boot time, per reader: fixed until reboot, and `/proc/stat` is several
 * KB on a machine with many cores, read at every spawn otherwise.
 */
const boots = new WeakMap<ProcRead, number>();

function bootSeconds(read: ProcRead): number | null {
  const known = boots.get(read);
  if (known !== undefined) return known;
  const boot = /^btime\s+(\d+)$/m.exec(read('/proc/stat') ?? '');
  if (boot === null) return null;
  boots.set(read, Number(boot[1]));
  return Number(boot[1]);
}

/**
 * When the process that holds `pid` started, in ms since the epoch: its stat
 * line's field 22, in clock ticks after boot, plus the boot time `/proc/stat`
 * gives in whole seconds. Null when the process is gone.
 */
export function linuxStartedAt(pid: number, read: ProcRead = readProc): number | null {
  if (!Number.isInteger(pid) || pid <= 0) return null;
  const stat = read(`/proc/${pid}/stat`);
  const ticks = stat === null ? null : statField(stat, 22);
  if (ticks === null) return null;
  const boot = bootSeconds(read);
  if (boot === null) return null;
  return boot * 1000 + Math.round((ticks * 1000) / USER_HZ);
}

/**
 * How Linux names one run of a process: the boot it runs in and its start in
 * clock ticks since that boot, `<boot_id>:<ticks>`. Unlike `linuxStartedAt`,
 * whose `btime` moves with every step of the wall clock, neither part ever
 * changes, so two readings are compared for equality. The shell reads the
 * same string (`start_key` in platform/posix_process.rs).
 */
export function linuxStartKey(pid: number, read: ProcRead = readProc): string | null {
  if (!Number.isInteger(pid) || pid <= 0) return null;
  const stat = read(`/proc/${pid}/stat`);
  const ticks = stat === null ? null : statField(stat, 22);
  const boot = read('/proc/sys/kernel/random/boot_id')?.trim() ?? '';
  if (ticks === null || boot === '') return null;
  return `${boot}:${ticks}`;
}

/**
 * The memory a process holds for itself, in bytes: its anonymous and shared
 * memory pages, RssAnon plus RssShmem. VmRSS also counts the file pages every
 * process maps, so sixteen rustc workers each counted the same compiler
 * library and a build crossed the memory guard's cap with a fraction of it in
 * use. VmRSS remains the fallback for kernels older than 4.5. Null when the
 * lines are missing (a zombie has none).
 */
export function residentBytes(status: string): number | null {
  const kb = (field: string) => {
    const match = new RegExp(`^${field}:\\s+(\\d+)\\s+kB$`, 'm').exec(status);
    return match === null ? null : Number(match[1]) * 1024;
  };
  const anonymous = kb('RssAnon');
  if (anonymous !== null) return anonymous + (kb('RssShmem') ?? 0);
  return kb('VmRSS');
}

function pidsIn(text: string): number[] {
  return text.split(/\s+/).filter(value => /^\d+$/.test(value)).map(Number)
    .filter(pid => Number.isSafeInteger(pid) && pid > 0);
}

interface ProcSnapshot {
  at: number;
  children: Map<number, number[]>;
  /** Only the stat lines this walk read. */
  stats: Map<number, string>;
  parents: Map<number, number>;
  available: boolean;
}

/**
 * Parent links and raw stat lines from the same procfs walk. A pid in `known`
 * keeps the parent it had there and its stat file is not read.
 */
function scanProc(read: ProcRead, known?: Map<number, number>): Omit<ProcSnapshot, 'at'> {
  const children = new Map<number, number[]>();
  const stats = new Map<number, string>();
  const parents = new Map<number, number>();
  const directory = read('/proc');
  for (const pid of pidsIn(directory ?? '')) {
    let parent = known?.get(pid) ?? null;
    if (parent === null) {
      const stat = read(`/proc/${pid}/stat`);
      if (stat !== null) stats.set(pid, stat);
      parent = stat === null ? null : statField(stat, 4);
    }
    if (parent === null) continue;
    parents.set(pid, parent);
    const siblings = children.get(parent) ?? [];
    siblings.push(pid);
    children.set(parent, siblings);
  }
  return { children, stats, parents, available: directory !== null };
}

/**
 * Where the kernel has `children` files, they can still leave a live child
 * out, so `/proc` is listed on every tick as before, but only a pid new to
 * the listing has its stat file read. Every stat file is read again this
 * often, for a parent that changed under a pid the listing already knew.
 */
export const BACKSTOP_SCAN_MS = 5000;

/** An unmatched BoiteOS shim lists the agent slices again after this, doubling up to the cap. */
const AGENT_RETRY_MS = 1000;
const AGENT_RETRY_MAX_MS = 30_000;

/** A registered root as a BoiteOS agent shim, and the sandboxed agent found for it. */
interface AgentLink {
  birth: number;
  /** The program and arguments after `--`, NUL-joined; null when the root is no shim. */
  command: string | null;
  cwd: string | null;
  enter: { pid: number; birth: number } | null;
  retryAt: number;
  wait: number;
}

function lines(text: string | null): string[] {
  return (text ?? '').split('\n').filter(Boolean);
}

/** The arguments after the first `--` of a NUL-separated command line, and its position. */
function afterDashes(args: string[]): { at: number; command: string } | null {
  const at = args.indexOf('--');
  return at < 0 ? null : { at, command: args.slice(at + 1).join('\0') };
}

export class LinuxLoad {
  readonly #pids = new Map<string, Set<number>>();
  /** Rebuilt in registry insertion order, so duplicate roots retain the same winner. */
  #owners: Map<number, string> | null = null;
  readonly #births = new Map<string, Map<number, number | null>>();
  /** Per registered root named `os`: whether it is a BoiteOS agent shim, and its agent. */
  readonly #agents = new Map<number, AgentLink>();
  /** The thread's CPU ticks at its previous sample, per pid, and when that was. */
  readonly #last = new Map<string, { ticks: Map<number, number>; births: Map<number, number | null>; at: number }>();
  /** One parent scan serves every thread sampled in the same tick. */
  #scan: ProcSnapshot | null = null;
  /** The listing of `/proc` beside the children files, and when it last read every stat file. */
  #listing: ProcSnapshot | null = null;
  #listingFullAt = -Infinity;
  /**
   * Each sampled process's name, per thread, while it stays in the sample.
   * `/proc/<pid>/comm` is read again only for a new birth or when the stat
   * line's own name changes, as an `exec` does.
   */
  readonly #names = new Map<string, Map<number, { birth: number | null; comm: string; exe: string | undefined }>>();
  readonly #resources: LinuxResources;

  constructor(
    private readonly logicalCpus: number,
    private readonly read: ProcRead = readProc,
    private readonly now: () => number = Date.now,
    private readonly signal: (pid: number, name: NodeJS.Signals) => void = (pid, name) => { process.kill(pid, name); },
  ) { this.#resources = new LinuxResources(read, now); }

  watchResources(active: boolean): void { this.#resources.watch(active); }

  finishResources(): void { this.#resources.finish(); }

  closeResources(): Promise<void> { return this.#resources.close(); }

  forget(threadId: string): void { this.#resources.forget(threadId); this.#names.delete(threadId); }

  #snapshot(fresh = false): ProcSnapshot {
    const at = this.now();
    if (fresh || this.#scan === null || at - this.#scan.at >= 500) this.#scan = { at, ...scanProc(this.read) };
    return this.#scan;
  }

  /** `/proc` listed at the scan's 500 ms pace, its stat files read only for new pids between full reads. */
  #listed(): ProcSnapshot {
    const at = this.now();
    if (this.#listing !== null && at - this.#listing.at < 500) return this.#listing;
    const full = at - this.#listingFullAt >= BACKSTOP_SCAN_MS;
    if (full) this.#listingFullAt = at;
    return this.#listing = { at, ...scanProc(this.read, full ? undefined : this.#listing?.parents) };
  }

  /**
   * A process's children from each of its tasks' `children` files, without
   * listing `/proc`. Null when the kernel has none (built without
   * CONFIG_PROC_CHILDREN) or the process is gone: the parent scan answers alone then.
   */
  #taskChildren(pid: number): number[] | null {
    const found: number[] = [];
    for (const tid of pidsIn(this.read(`/proc/${pid}/task`) ?? String(pid))) {
      const text = this.read(`/proc/${pid}/task/${tid}/children`);
      if (text === null && tid === pid) return null;
      found.push(...pidsIn(text ?? ''));
    }
    return found;
  }

  /** Killing always adds each task's current children to the fresh parent scan. */
  #children(pid: number, scan: ProcSnapshot, tasks = false): number[] {
    const found = new Set(scan.children.get(pid) ?? []);
    if (scan.available && !tasks) return [...found];
    for (const tid of pidsIn(this.read(`/proc/${pid}/task`) ?? String(pid))) {
      for (const child of pidsIn(this.read(`/proc/${pid}/task/${tid}/children`) ?? '')) found.add(child);
    }
    return [...found];
  }

  /** Each registered root's thread, shared until membership changes. */
  #ownerMap(): Map<number, string> {
    if (this.#owners !== null) return this.#owners;
    const owners = new Map<number, string>();
    for (const [owner, roots] of this.#pids) for (const root of roots) owners.set(root, owner);
    return this.#owners = owners;
  }

  /**
   * Capture one process and everything under it. Its children would be reparented
   * away from the thread's roots and drop out of the next sample while still
   * holding their memory. Only a registered or sampled birth can authorize a
   * signal: a pid may have been given to an unrelated process in the meantime.
   * No capture when the root cannot be identified.
   */
  #captureTree(pid: number, threadId: string, order: 'root-first' | 'leaves-first', startedAt?: number | null, includeSession = false) {
    const registered = this.#births.get(threadId);
    const birth = registered?.has(pid) ? registered.get(pid) : this.#last.get(threadId)?.births.get(pid);
    if (birth == null || !Number.isSafeInteger(birth)) return null;
    if (startedAt !== undefined && (startedAt === null || linuxStartedAt(pid, this.read) !== startedAt)) return null;
    const scan = this.#snapshot(true);
    const root = scan.stats.get(pid) ?? this.read(`/proc/${pid}/stat`);
    if (root === null || statField(root, 22) !== birth) return null;
    const tree = new Map([[pid, birth]]);
    const owners = this.#ownerMap();
    // A detached agent's orphaned tools can still be in its session after their parents exit.
    if (includeSession && statField(root, 6) === pid && statField(this.read(`/proc/${pid}/stat`) ?? '', 22) === birth) {
      for (const [member, stat] of scan.stats) {
        const memberBirth = statField(stat, 22);
        if (!owners.has(member) && statField(stat, 6) === pid && memberBirth !== null && memberBirth >= birth) tree.set(member, memberBirth);
      }
    }
    for (const [member] of tree) {
      for (const child of this.#children(member, scan, true)) {
        // Sampling's rule: a root registered to another thread owns its whole branch.
        if (owners.has(child) && owners.get(child) !== threadId) continue;
        const stat = scan.stats.get(child) ?? this.read(`/proc/${child}/stat`);
        const childBirth = stat === null ? null : statField(stat, 22);
        if (stat === null || childBirth === null || !Number.isSafeInteger(childBirth) || statField(stat, 4) !== member) continue;
        if (!tree.has(child)) tree.set(child, childBirth);
      }
    }
    const members = order === 'leaves-first' ? [...tree].reverse() : tree;
    return captureSignals(members, member => {
      const stat = this.read(`/proc/${member}/stat`);
      return stat === null || stat[stat.lastIndexOf(')') + 2] === 'Z' ? null : statField(stat, 22);
    }, this.signal);
  }

  captureTree(pid: number, threadId: string) {
    return this.#captureTree(pid, threadId, 'leaves-first');
  }

  captureSessionTree(pid: number, threadId: string) {
    return this.#captureTree(pid, threadId, 'leaves-first', undefined, true);
  }

  killTree(pid: number, threadId: string, startedAt?: number | null): boolean {
    return this.#captureTree(pid, threadId, 'root-first', startedAt)?.('SIGKILL').includes(pid) ?? false;
  }

  add(threadId: string, pid: number): void {
    if (!Number.isInteger(pid) || pid <= 0) return;
    let pids = this.#pids.get(threadId);
    if (pids === undefined) {
      pids = new Set();
      this.#pids.set(threadId, pids);
    }
    pids.add(pid);
    this.#owners = null;
    let births = this.#births.get(threadId);
    if (births === undefined) { births = new Map(); this.#births.set(threadId, births); }
    const stat = this.read(`/proc/${pid}/stat`);
    births.set(pid, stat === null ? null : statField(stat, 22));
  }

  remove(threadId: string, pid: number): void {
    const pids = this.#pids.get(threadId);
    if (pids === undefined) return;
    pids.delete(pid);
    this.#owners = null;
    this.#births.get(threadId)?.delete(pid);
    this.#agents.delete(pid);
    if (pids.size > 0) return;
    this.#pids.delete(threadId);
    this.#births.delete(threadId);
    this.#last.delete(threadId);
    this.#names.delete(threadId);
    this.#resources.forget(threadId);
  }

  /**
   * BoiteOS's agent shim (`/usr/lib/boiteos/agents/shim`) starts an agent CLI
   * as `os agent exec -- <argv>`: that process hands the program to osd and
   * stays as a relay of a few hundred kB. The agent runs under osd's
   * `thread-enter`, in a scope of its sandbox's agent slice, and descends
   * from osd, not from the core, so the thread's load would leave it out.
   * The scope's `thread-enter` names the cwd and argv the shim passed and
   * starts after it; the earliest such one no other shim holds is this
   * shim's agent. Null when `pid` is no shim or its agent is not found yet.
   */
  #agentOf(pid: number, birth: number | null, comm: string): { pid: number; birth: number } | null {
    if (comm !== 'os' || birth === null) return null;
    let link = this.#agents.get(pid);
    if (link === undefined || link.birth !== birth) {
      const args = (this.read(`/proc/${pid}/cmdline`) ?? '').split('\0');
      const rest = afterDashes(args);
      const shim = rest !== null && rest.at === 3 && args[1] === 'agent' && args[2] === 'exec';
      link = { birth, command: shim ? rest.command : null, cwd: shim ? this.read(`/proc/${pid}/cwd`) : null, enter: null, retryAt: 0, wait: AGENT_RETRY_MS };
      this.#agents.set(pid, link);
    }
    if (link.command === null) return null;
    if (link.enter !== null) {
      const stat = this.read(`/proc/${link.enter.pid}/stat`);
      if (stat !== null && statField(stat, 22) === link.enter.birth) return link.enter;
      link.enter = null;
    }
    const now = this.now();
    if (now < link.retryAt) return null;
    link.enter = this.#findAgent(link);
    link.wait = link.enter === null ? Math.min(link.wait * 2, AGENT_RETRY_MAX_MS) : AGENT_RETRY_MS;
    link.retryAt = now + link.wait;
    return link.enter;
  }

  #findAgent(link: AgentLink): { pid: number; birth: number } | null {
    const held = new Set<number>();
    for (const other of this.#agents.values()) if (other.enter !== null) held.add(other.enter.pid);
    let found: { pid: number; birth: number } | null = null;
    for (const slice of lines(this.read(BOITEOS_AGENT_SLICES))) {
      if (!slice.startsWith('agents-') || !slice.endsWith('.slice')) continue;
      const dir = `${BOITEOS_AGENT_SLICES}/${slice}`;
      for (const scope of lines(this.read(dir))) {
        if (!scope.startsWith('boiteos-agent-') || !scope.endsWith('.scope')) continue;
        for (const pid of pidsIn(this.read(`${dir}/${scope}/cgroup.procs`) ?? '')) {
          if (held.has(pid)) continue;
          const args = (this.read(`/proc/${pid}/cmdline`) ?? '').split('\0');
          const rest = afterDashes(args);
          if (args[1] !== 'thread-enter' || rest === null || rest.command !== link.command) continue;
          const cwd = args.indexOf('--cwd');
          if (link.cwd !== null && (cwd < 0 || cwd > rest.at || args[cwd + 1] !== link.cwd)) continue;
          const stat = this.read(`/proc/${pid}/stat`);
          const birth = stat === null ? null : statField(stat, 22);
          if (birth === null || birth < link.birth || (found !== null && birth >= found.birth)) continue;
          found = { pid, birth };
        }
      }
    }
    return found;
  }

  /**
   * CPU as a share of the whole machine since the previous sample, and resident
   * memory now. Null when no process of the thread could be read at all. The
   * first sample of a thread has no interval yet, so its CPU reads 0.
   */
  sample(threadId: string): ProcessSample | null {
    const pids = this.#pids.get(threadId);
    if (pids === undefined) return null;
    const ticks = new Map<number, number>();
    const sampledBirths = new Map<number, number | null>();
    let memoryBytes = 0;
    const workingSets: NonNullable<ProcessSample['workingSets']> = [];
    let processes = 0;
    // Without `children` files, a stat read per process on the host every 500 ms;
    // with them, the listing only reads the stat files of new pids.
    let scan: ProcSnapshot | null = null;
    /** Descendants only the listing named: a parent it remembers may be stale, so their own stat line must name a counted parent. */
    const scanOnly = new Set<number>();
    const counted = new Set<number>();
    /** A BoiteOS agent and what descends from it: osd's pressure loop, not the core, stops them. */
    const sandboxed = new Set<number>();
    /** Pids skipped because only the listing named them under a parent that was not counted. */
    const staleEdge = new Set<number>();
    const at = this.now();
    const pending = new Set(pids);
    const owners = this.#ownerMap();
    const members: LinuxResourceProcess[] = [];
    const names = this.#names.get(threadId);
    const sampledNames = new Map<number, { birth: number | null; comm: string; exe: string | undefined }>();
    for (const pid of pending) {
      const status = this.read(`/proc/${pid}/status`);
      // Topology can be shared for 500 ms, but CPU ticks must describe this
      // sample's time. Reuse scan reads only at that same time, and confirm a
      // process whose status vanished instead of counting its cached stat.
      const stat = scan?.at === at && status !== null
        ? scan.stats.get(pid) ?? this.read(`/proc/${pid}/stat`)
        : this.read(`/proc/${pid}/stat`);
      const used = stat === null ? null : cpuTicks(stat);
      if (used === null) continue;
      if (scanOnly.has(pid) && !counted.has(statField(stat ?? '', 4) ?? -1)) { staleEdge.add(pid); continue; }
      const birth = stat === null ? null : statField(stat, 22);
      const expectedBirth = this.#births.get(threadId)?.get(pid);
      if (pids.has(pid) && expectedBirth != null && birth !== expectedBirth) continue;
      if (birth !== null && Number.isSafeInteger(birth) && (!pids.has(pid) || expectedBirth === birth)) members.push({ pid, birth });
      processes += 1;
      counted.add(pid);
      ticks.set(pid, used);
      sampledBirths.set(pid, birth);
      const bytes = status === null ? null : residentBytes(status);
      const comm = stat === null ? '' : statComm(stat);
      const named = names?.get(pid);
      const exe = named !== undefined && named.birth === birth && named.comm === comm ? named.exe : this.read(`/proc/${pid}/comm`)?.trim();
      sampledNames.set(pid, { birth, comm, exe });
      if (bytes !== null) workingSets.push({ pid, bytes, ...(exe ? { exe } : {}), ...(sandboxed.has(pid) ? { sandboxed: true } : {}) });
      memoryBytes += bytes ?? 0;
      // A BoiteOS shim's agent and its tools run in a sandbox osd started, outside the shim's tree.
      const agent = pids.has(pid) ? this.#agentOf(pid, birth, comm) : null;
      if (agent !== null && !owners.has(agent.pid)) { pending.add(agent.pid); sandboxed.add(agent.pid); }
      // A separately registered agent owns its own subtree, even when nested.
      const listed = this.#taskChildren(pid);
      scan ??= listed === null ? this.#snapshot() : this.#listed();
      for (const child of [...listed ?? [], ...scan.children.get(pid) ?? []]) {
        if (owners.has(child) && owners.get(child) !== threadId) continue;
        if (sandboxed.has(pid)) sandboxed.add(child);
        if (listed?.includes(child)) scanOnly.delete(child); else if (!pending.has(child)) scanOnly.add(child);
        // A pid already turned away for a stale listing edge is visited again,
        // once, now that a current children file confirms it.
        if (listed?.includes(child) && staleEdge.delete(child)) pending.delete(child);
        pending.add(child);
      }
    }
    if (processes === 0) { this.#resources.forget(threadId); this.#names.delete(threadId); return null; }
    this.#names.set(threadId, sampledNames);

    const previous = this.#last.get(threadId);
    this.#last.set(threadId, { ticks, births: sampledBirths, at });
    let cpuPercent = 0;
    let cpuMeasured = false;
    const elapsedMs = previous === undefined ? 0 : at - previous.at;
    if (previous !== undefined && elapsedMs > 0) {
      // Per pid, so a process that exited or started in between moves nothing.
      let spent = 0;
      for (const [pid, now] of ticks) {
        const before = previous.ticks.get(pid);
        if (before !== undefined && sampledBirths.get(pid) === previous.births.get(pid) && now >= before) {
          spent += now - before; cpuMeasured = sampledBirths.get(pid) !== null || cpuMeasured;
        }
      }
      const cpuMs = (spent * 1000) / USER_HZ;
      cpuPercent = cpuPercentForInterval(cpuMs, elapsedMs, this.logicalCpus);
    }
    const resources = this.#resources.sample(threadId, members);
    const trustedRoots = [...pids].every(pid => this.#births.get(threadId)?.get(pid) != null);
    return { processes, cpuPercent, memoryBytes, workingSets,
      cpuMeasured: cpuMeasured && trustedRoots,
      memoryMeasured: workingSets.length > 0 && trustedRoots, ...(resources ? { resources } : {}) };
  }
}
