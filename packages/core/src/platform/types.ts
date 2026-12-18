import type { MachineGpu, MachineVolume, ResourceByteUsage, Settings, TraceCapability } from '@boite/contracts';
import type { AndroidServerUpdatePlatform, ServerUpdatePlatform } from '../server-update/types.ts';
import type { CgroupMemory } from './linux-cgroup.ts';
import type { NativeExecutionBoundary } from './protected.ts';

export interface NativeProcessInfo {
  exe: string;
  commandLine: string | null;
  parentPid: number | null;
  /** Creation identity read from this event's held handle, never a later open by pid. */
  startedAt?: number | null;
  /** Exact native creation time; Windows uses the decimal FILETIME, including sub-ms precision. */
  incarnation?: string | null;
}

export interface NativeProcessExit {
  exitCode: number | null;
  cpuMs: number | null;
  peakMemoryBytes: number | null;
  ioBytes: number | null;
  /** The same captured creation identity as the corresponding start. */
  startedAt?: number | null;
  incarnation?: string | null;
}

export interface ProcessSample {
  processes: number;
  cpuPercent: number;
  memoryBytes: number;
  /** The first CPU sample has no interval; unsupported or unreadable values are unavailable. */
  cpuMeasured?: boolean;
  memoryMeasured?: boolean;
  /** Working set for the UI; private commit for the Windows governor. */
  workingSets?: {
    pid: number; bytes: number; committedBytes?: number; exe?: string;
    /** In a sandbox its supervisor governs (BoiteOS's osd): shown in the load, never a memory guard victim. */
    sandboxed?: boolean;
  }[];
  /** Collected only while a visible task manager holds a detail lease. */
  resources?: { disk: ResourceByteUsage; network: ResourceByteUsage };
}

/** What the registry wants to hear about. Set once by `ProcRegistry`. */
export interface ProcessEventSink {
  started(threadId: string, pid: number, info: NativeProcessInfo): void;
  exited(threadId: string, pid: number, exit: NativeProcessExit): void;
  note(threadId: string, message: string): void;
  memoryLimit(threadId: string | null, kind: 'thread-cap' | 'budget'): void;
}

export interface ProcessLimits {
  agentCpuCapPercent: number;
  /** Effective MB limits, with auto settings already resolved against physical RAM. */
  budgetMb: number;
  threadMemoryCapMb: number;
  memoryReserveMb: number;
}

/** What the registry wants to hear about. Set once by `ProcRegistry`. */
export interface GuardEventSink {
  pushed(threadId: string, pid: number, title: string, restored: boolean): void;
  muted(threadId: string, pid: number): void;
  note(message: string): void;
}

/** What a test reads to know the hook is really in and what is muted. */
export interface GuardStatus {
  /** True between the first traced pid and the core's own teardown. */
  running: boolean;
  /** The `HWINEVENTHOOK` in decimal, once the Worker answered `ready`. */
  hook: string | null;
  failure: string | null;
  /**
   * `on` while agent audio is being muted, `off` when the setting is off, and
   * `failed` when Core Audio refused: no render endpoint, no COM, no device.
   */
  audio: 'on' | 'off' | 'failed';
  /** Every pid whose audio session this core is holding muted. */
  mutedPids: number[];
}

/** What the firewall's allow command exits with when nobody accepted the administrator prompt. */
export const FIREWALL_PROMPT_REFUSED = 3;

/** A top-level window a person sees on this machine's desktop (docs/internals/windows.md). */
export interface NativeWindow {
  /** The HWND or X11 window id, in decimal. */
  id: string;
  pid: number;
  /** The executable's full path, or '' when the OS will not say: such an app can never be allowed. */
  path: string;
  /** The executable's file name: `Unity.exe`. */
  process: string;
  title: string;
  /** The window class (Windows) or WM_CLASS (X11), to tell the sign-in and lock screens apart. */
  className: string;
  /** Physical pixels, the size a capture comes out at. */
  width: number;
  height: number;
  minimized: boolean;
}

/** One picture of a window: BGRA rows from the top, 4 bytes a pixel, no padding. */
export interface WindowPixels {
  width: number;
  height: number;
  bgra: Uint8Array;
  /** The path that produced it, for the log: `wgc`, `printwindow`, `x11`. */
  via: string;
}

/** Repeated pictures of one window for a clip or the Window panel, keeping what the OS set up between them. */
export interface WindowFrames {
  next(): Promise<WindowPixels>;
  close(): void;
}

/**
 * Why a capture failed, as `WindowCaptureError.code`: the service turns each
 * into the sentence an agent reads.
 */
export type WindowCaptureFailure = 'minimized' | 'gone' | 'black' | 'failed';

/**
 * The OS half of `boite window`. Never restores, raises or focuses a window,
 * sends it no input and draws no cursor. Loaded on first use.
 */
export interface WindowCapture {
  list(): Promise<NativeWindow[]>;
  /** Throws `WindowCaptureError` (`platform/window-pixels.ts`). */
  capture(id: string): Promise<WindowPixels>;
  frames(id: string): WindowFrames;
}

/** Delete-only access to vaults used by older Boite releases. Never read or store a value. */
export interface SecretVault {
  readonly kind: 'dpapi' | 'keychain' | 'libsecret' | 'memory';
  readonly persistent: boolean;
  delete(id: string): Promise<void>;
  /** Every id stored where the backend supports enumeration; null elsewhere. */
  ids?(): Promise<string[] | null>;
}

/**
 * An exclusive lock the OS holds on one file for this process until `release`
 * or the process's death, whichever comes first. Never stale, never shared.
 */
export interface HeldFileLock {
  /** Is the locked file still the one `path` names? False once released, moved away or deleted. */
  stillAt(path: string): boolean;
  /** Replaces the locked file's content through the held handle, whatever the path names by then. */
  write(text: string): void;
  release(): void;
}

/** Locks `file`, created if missing, or answers null while another holder has it, one in this process included. */
export type FileLocker = (file: string) => HeldFileLock | null;

/**
 * What the registry recorded under a root: the root's incarnation, and the
 * `pid:incarnation` of each process whose captured parent chain reaches it,
 * through intermediates that may have exited since.
 */
export interface SubtreeLineage {
  root: string | null;
  descendants: ReadonlySet<string>;
}

/** A verified snapshot whose members can still be stopped after its root leaves. */
export interface CapturedProcessTree {
  stop(): Promise<void> | void;
  release(): void;
}

/** OS services used by the shared process registry. No native imports here. */
/**
 * A mount another process holds on data this core moved aside: a sandbox bound
 * `live` before a server update rollback renamed it to `source`. `thread` is the
 * BoiteOS thread whose sandbox it is, when its cgroup names one.
 */
export interface StaleDataBind { pid: number; unit: string | null; thread: string | null; mountPoint: string; source: string; live: string }

export interface ProcessPlatform {
  /** Mandatory filesystem confinement for agents that must never read the core's credential storage. */
  isolateAgent?(input: import('./isolated-agent.ts').IsolatedAgent): { command: string; args: string[]; env?: Record<string, string> };
  /** A restricted Bun CLI needs its own process-local read rule on Linux. */
  isolateCli?: ProcessPlatform['isolateAgent'];
  /** Model tool execution only. Trusted account/control processes never gain authority from this descriptor. */
  protectedExecution?: NativeExecutionBoundary;
  /** Resolve a stdin-only recipient into the OS route of the core-owned thread checkout. */
  secretPipeRecipient?(command: string, args: string[], env: Record<string, string | undefined>, threadCwd: string, cwd: string): {
    command: string; args: string[]; env: Record<string, string | undefined>;
    /** The launcher's folder when it differs from the recipient's `cwd`; the gate moves to that one. */
    cwd?: string;
    /** Interpret the launcher's private report on fd 3, which the recipient cannot inherit. */
    versionRefusal?: (reportFd: number, exitCode: number, stderr: string) => 'os' | 'osd' | null;
    /** A refusal from this component left the value undelivered and the next route avoids it: run the use again once. */
    retryOn?: 'os' | 'osd';
    /**
     * The recipient starts behind a gate that prints `<gate> ready <thread>` (an
     * empty thread on the host) as its first stdout line, then waits for
     * `go <nonce>` on stdin; an exec that fails after it prints only
     * `<gate> <nonce> unstarted` (linux-secret-pipe.ts).
     */
    gate?: string;
    /** The launcher cannot confirm a host landing is allowed: the gate must name a thread, or nothing is sent. */
    needsThread?: boolean;
  };
  serverUpdates?: ServerUpdatePlatform;
  /** Mounts of other processes still on the data directory moved aside or deleted; Linux only (`linux-mounts.ts`). */
  staleDataBinds?(dataDir: string): Promise<StaleDataBind[]>;
  androidServerUpdates?: AndroidServerUpdatePlatform;
  /** Absolute path of the tailscale CLI, or null when it is not installed. */
  tailscaleCli?(): string | null;
  /** The command lines that read and fix the OS firewall for `program`; Windows only (`windows/firewall.ts`). */
  firewall?: { query(program: string): string[]; allow(program: string): string[] };
  /**
   * Native window capture, loaded on first call, or why this machine has none:
   * Wayland, no display, macOS. Absent reads as unavailable.
   */
  windowCapture?(): Promise<WindowCapture | { unavailable: string }>;
  /**
   * The mouse and frames of a private X display for `boite desktop point`,
   * reached with its own Xauthority (`x11-pointer.ts`). Linux only; loaded on
   * the first call.
   */
  x11Pointer?(target: { display: string; xauthority: string }): Promise<import('./x11-pointer.ts').X11PointerDesktop>;
  /** Hidden desktops of the user's session for `boite desktop`, loaded on first call; Windows only (`windows/hidden-desktop.ts`). */
  hiddenDesktops?(): Promise<HiddenDesktops>;
  /**
   * Whether `path` is signed by `signer`: a Team ID on macOS (`codesign`), an
   * organization on Windows (Authenticode). The commands go through `run`.
   * macOS and Windows only (`code-signature.ts`); Codex Computer Use reads it.
   */
  codeSignature?(path: string, signer: string, run: SignatureRun): Promise<CodeSignatureCheck>;
  /**
   * Holds the OS sleep inhibitor until the returned function is called, so the
   * machine stays awake while agents work (`keep-awake.ts`). Null when this
   * machine has none; `onLost` hears when a hold taken ends by itself.
   */
  keepAwake?(onLost: (reason: string) => void): (() => void) | null;
  /** Whether `keepAwake` has an inhibitor to hold here, asked before any turn needs one. True when missing. */
  keepAwakeAvailable?(): boolean;
  retain(jobs: ProcessEventSink, guards: GuardEventSink): void;
  /** Resolves once nothing native is left holding the user's state: hooks, muted sessions. */
  release(): Promise<void>;
  capability(): TraceCapability;
  applySettings(settings: Settings): void;
  attach(threadId: string, pid: number): boolean;
  /** True when spawned children should lead a separate POSIX session. */
  readonly detachedChildren: boolean;
  /** Stop the child itself, and its process group when this platform uses them. */
  stopChild(pid: number, running: () => boolean, signal: () => void): Promise<void> | undefined;
  /** Native membership reports descendants before the memory governor can stop them. */
  readonly memoryVictimsMustBeRegistered?: boolean;
  /** Reconcile captured exits when the native job is empty; true if occupied or unreadable. */
  hasProcesses?(threadId: string): boolean;
  /** Normal priority during agent initialization; platform CPU and memory caps still apply. */
  startup?(threadId: string, active: boolean): void;
  terminate(threadId: string): boolean;
  /** A held Windows handle, or a matching registered/sampled POSIX birth. */
  terminateProcess(threadId: string, pid: number, startedAt?: number | null): boolean;
  /** Stop this assigned root and its live descendants using handles in the same job. */
  terminateSubtree?(threadId: string, pid: number, lineage?: SubtreeLineage): void;
  captureProcessTree?(threadId: string, pid: number, lineage?: SubtreeLineage): CapturedProcessTree | undefined;
  /** Stop descendants that may have left a POSIX process group, while their root can still identify them. */
  stopDescendants?(threadId: string, pid: number): Promise<void> | undefined;
  /**
   * Windows' fallback tree kill, for a pid outside the job: `killAll` waits for a returned promise.
   * Call it in the tick that saw the root running: it holds the root by a handle of its own from
   * then until the kill ended, so the pid cannot pass to another process meanwhile.
   */
  terminateUnassigned(pid: number): void | Promise<unknown>;
  sample(threadId: string): ProcessSample | null;
  /** Toggle optional detailed counters without changing protection sampling. */
  watchResources?(active: boolean): void;
  /** Finish a shared detail tick after every thread supplied its observed members. */
  finishResources?(): void;
  /** Null `availableBytes` when the OS gives no honest reading; the reserve check then sits out. */
  machineMemory(): { totalBytes: number; availableBytes: number | null } | null;
  /** Fixed volumes with their size and free space; removable, network and virtual ones are left out. */
  machineVolumes?(): MachineVolume[];
  /**
   * Every GPU and its load, and on Windows each listed pid's share of its
   * busiest engine. Null when this OS has no reader. Readers open lazily and
   * close themselves once nobody has asked for a while.
   */
  machineGpus?(pids: ReadonlySet<number>): Promise<{ gpus: MachineGpu[]; pids: Map<number, number> | null } | null>;
  /** The system's display name, such as "Windows 11 Pro". */
  osLabel?(): string | null;
  /**
   * The memory readings of the cgroup holding `pid`, or null when the OS has no
   * such group, it has no throttling limit or its files cannot be read. Linux only.
   */
  cgroupMemory?(pid: number): CgroupMemory | null;
  /**
   * A traced process started or ended. `guarded` is false for a process whose
   * windows the user is meant to see, a desktop-app plugin's: the focus guard
   * leaves its windows in place and the audio guard leaves its sound on.
   */
  pidAdded(threadId: string, pid: number, guarded: boolean): void;
  pidRemoved(threadId: string, pid: number, guarded: boolean): void;
  /**
   * Linux and macOS; on Windows the thread's job does it. `readyGroups` runs
   * before a spawn and says, once, why groups cannot be tied. `tieGroup`: the
   * registry spawned `pid` as the leader of a process group of its own, which
   * then ends with the core, even a core that dies without stopping it.
   * `untieGroup` after the leader's exit (`leaderExited`: the group stays tied
   * until it is empty) or when the keeper takes it over; false when the group
   * could not be let go of and still ends with the core.
   */
  readyGroups?(): string | null;
  tieGroup?(pid: number): void;
  untieGroup?(pid: number, leaderExited: boolean): boolean;
  /**
   * Linux: why `spawnTied` cannot tie groups before the agent runs, or null
   * (linux-launcher.ts). `spawnTied` is then `Bun.spawn` through the launcher,
   * and null when it cannot, for a plain `Bun.spawn` that `tieGroup` ties after.
   */
  readyLaunch?(): string | null;
  /** Each time agent groups stay held by the core alone or cannot be let go of, why; unsubscribes. */
  onLaunchTrouble?(listener: (message: string) => void): () => void;
  spawnTied?(options: { cmd: string[]; cwd?: string; env: Record<string, string | undefined>; stdio: Array<'ignore' | 'pipe' | 'inherit' | number> }): import('bun').Subprocess | null;
  /** SIGKILL to every tied group at once, for a shutdown out of time. */
  killTiedGroups?(): void;
  /** A turn is starting: have the process drain and the protections ready before its first process. */
  warm(): void;
  /** The registry forgot an idle thread: drop what the platform keeps for it. */
  forget(threadId: string): void;
  guardStatus(): GuardStatus;
  /**
   * When the process that holds `pid` now started, in ms since the epoch, or
   * null when none does or the OS will not say. A pid given back is handed out
   * again, so this is what tells the process that wrote a pid down from the one
   * wearing it today.
   */
  startedAt(pid: number): number | null;
  /**
   * How the OS names one run of the process holding `pid`, where `startedAt`
   * is not absolute: Linux rebuilds it from a boot time that moves with every
   * step of the wall clock. Two equal keys are the same run. Absent where
   * `startedAt` is enough.
   */
  startKey?(pid: number): string | null;
  /**
   * The same reading for a process that is still running: null too once it has
   * exited, even while something keeps a handle on it. The orphan sweep asks
   * this before it stops a process whose parent the registry does not hold.
   */
  runningSince(pid: number): number | null;
}

/** A desktop of the user's session that no screen shows (docs/internals/desktop.md). */
export interface HiddenDesktop {
  name: string;
  /** What `STARTUPINFO.lpDesktop` takes: `WinSta0\<name>`. */
  path: string;
  width: number;
  height: number;
  /** The processes owning a window on it, for a stop to end what left the helper's tree. */
  windowPids(): number[];
  /** Releases the core's handle; Windows frees the desktop with its last window. */
  close(): void;
}

export interface HiddenDesktops {
  /** Why this process cannot make one, or null. */
  unsupported(): string | null;
  create(name: string): HiddenDesktop;
  /** Leaves a folder, and what it will hold, to the user's account alone. */
  privateFolder(path: string): void;
  /** Every process of the machine, with its parent and executable file name. */
  processes(): { pid: number; ppid: number; name: string }[];
  /** Runs `argv` on the desktop `path` (`WinSta0\name`) and waits: the `--desktop-exec` launcher. */
  run(path: string, argv: string[]): number;
}

/** One command a signature check runs, through the process registry; its output as text. */
export type SignatureRun = (command: string, args: string[]) => Promise<{ code: number | null; stdout: string; stderr: string }>;

/** Who signed a file, or why it does not pass. */
export type CodeSignatureCheck = { valid: true; signer: string } | { valid: false; reason: string };
