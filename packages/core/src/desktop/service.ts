/*
 * `boite desktop`'s core half: one desktop per conversation, where the apps an
 * agent starts outlive its turn. On Linux it is private: Xvfb draws in memory,
 * openbox manages the windows (without a window manager agent-desktop proves
 * no window), a D-Bus session of its own carries the accessibility bus, and
 * the user's screen, session bus and sound are never reached. On Windows it is
 * a hidden desktop of the user's session (platform/windows/hidden-desktop.ts)
 * that no screen shows; on macOS the apps run in the background of the user's
 * session, and the CLI keeps agent-desktop on them (scope.ts).
 * agent-desktop itself runs from the agent's shell with the environment this
 * returns (desktop-cli.ts), from the pinned build Boite installs
 * (agent-desktop.ts). With the owner's `codexComputerUse` setting on and the
 * ChatGPT app's Codex Computer Use on the machine, the commands go to that
 * broker instead (codex-computer-use/), and on Windows the apps start on the
 * user's own desktop, where the broker works. See docs/internals/desktop.md.
 */
import {
  VIRTUAL_DESKTOP_APPS_MAX,
  deviceBound,
  VIRTUAL_DESKTOP_SIZE,
  virtualDesktopCommandError,
  virtualDesktopSizeError,
  type RpcParams,
  type RpcResult,
  type ThreadSummary,
  type VirtualDesktopApp,
  type VirtualDesktopKind,
  type VirtualDesktopSession,
  type VirtualDesktopSupport,
} from '@boite/contracts';
import { randomBytes } from 'node:crypto';
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { basename, isAbsolute, join } from 'node:path';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, refused, unavailable } from '../errors.ts';
import type { SpawnedProcess } from '../process-spawn-types.ts';
import type { Connection } from '../router.ts';
import { processPlatform } from '../platform/index.ts';
import type { HiddenDesktop, HiddenDesktops } from '../platform/types.ts';
import { AgentDesktopTool } from './agent-desktop.ts';
import { CodexComputerUse, type CodexComputerUseOptions } from './codex-computer-use/service.ts';
import { DexterPointer, type DexterPointerOptions } from './pointer/service.ts';
import { DESKTOP_MARK, DESKTOP_XDG_DIRS, desktopEnv, sharedDesktopEnv, withDesktopEnv } from './env.ts';
import { desktopExecCommand } from './launcher.ts';
import { parsePs, type ProcessEntry } from './scope.ts';
import { singleInstanceLaunch } from './single-instance.ts';
import { runCommand } from '../run-command.ts';

const SCOPE = 'system:desktop';
const START_TIMEOUT_MS = 15_000;
/** How long `desktop.run` waits to report a program that exits at once. */
const EARLY_EXIT_MS = 1_000;
const APP_LOG_BYTES = 1024 * 1024;
/** macOS: the variable `open --env` gives each app it opens, which tells the core's copy from the user's. */
const LAUNCH_MARK = 'BOITE_DESKTOP_LAUNCH';
const READY = 'boite-desktop-ready';
/** Where distributions put the accessibility bus launcher, which is not on PATH. */
const ATSPI_LAUNCHERS = ['/usr/libexec/at-spi-bus-launcher', '/usr/lib/at-spi2-core/at-spi-bus-launcher', '/usr/lib/at-spi-bus-launcher', '/usr/lib64/at-spi-bus-launcher'];
export interface DesktopTools {
  xvfb: string;
  dbus: string;
  atspi: string;
  openbox: string;
  /** Optional: the accessibility bus is waited on through it, else for a moment. */
  dbusSend: string | null;
}

/** The programs a Linux desktop needs, or what is missing, by package name. */
export function findDesktopTools(platform = process.platform, which: (name: string) => string | null = name => Bun.which(name), exists: (path: string) => boolean = existsSync): DesktopTools | VirtualDesktopSupport {
  if (platform !== 'linux') return { available: false, reason: 'Xvfb and openbox are Linux programs' };
  const xvfb = which('Xvfb'), dbus = which('dbus-daemon'), openbox = which('openbox');
  const atspi = ATSPI_LAUNCHERS.find(exists) ?? null;
  const missing = [xvfb ? null : 'xvfb', dbus ? null : 'dbus-daemon', atspi ? null : 'at-spi2-core', openbox ? null : 'openbox'].filter((name): name is string => name !== null);
  if (missing.length > 0) return { available: false, reason: `missing ${missing.join(', ')}: install them with the system's package manager (apt install ${missing.join(' ')})`, missing };
  return { xvfb: xvfb!, dbus: dbus!, atspi: atspi!, openbox: openbox!, dbusSend: which('dbus-send') };
}

const isTools = (value: DesktopTools | VirtualDesktopSupport): value is DesktopTools => 'xvfb' in value;

/** How this machine makes a desktop. `session`: Windows with Codex Computer Use, the user's own desktop. */
type Backend = { kind: 'x11'; tools: DesktopTools } | { kind: 'windows' | 'session'; desktops: HiddenDesktops } | { kind: 'macos' };
const isBackend = (value: Backend | VirtualDesktopSupport): value is Backend => 'kind' in value;

/** Why `point` cannot run on a machine without a virtual desktop: the refusal and the status say the same. */
const noDesktop = (support: VirtualDesktopSupport) => `no virtual desktop on this machine: ${support.reason}`;

/** Where macOS keeps an app a bare name may mean. */
const MACOS_APP_FOLDERS = ['/Applications', '/System/Applications', '/System/Applications/Utilities', '/Applications/Utilities'];

/**
 * macOS: the executable inside an app bundle, which the core starts as its own
 * child so the app stops with the desktop. A bare name that is no program on
 * PATH names an app in the usual folders: `TextEdit`. Anything else as given.
 */
export function macosProgram(program: string, which: (name: string) => string | null = name => Bun.which(name), exists: (path: string) => boolean = existsSync, read: (path: string) => string = path => readFileSync(path, 'utf8')): string {
  let bundle: string | null = null;
  if (/\.app\/?$/.test(program)) bundle = program.replace(/\/$/, '');
  else if (!program.includes('/') && !which(program)) bundle = MACOS_APP_FOLDERS.map(folder => `${folder}/${program}.app`).find(exists) ?? null;
  if (!bundle) return program;
  let name = basename(bundle, '.app');
  try {
    // An XML plist; a binary one keeps the bundle's name, which most apps give their executable.
    const found = /<key>CFBundleExecutable<\/key>\s*<string>([^<]+)<\/string>/.exec(read(`${bundle}/Contents/Info.plist`));
    if (found) name = found[1]!;
  } catch {
    // No Info.plist: the bundle's name.
  }
  return `${bundle}/Contents/MacOS/${name}`;
}

/** The `.app` folder holding a bundle's executable, or null. */
function macosBundle(executable: string): string | null {
  const at = executable.indexOf('.app/Contents/MacOS/');
  return at === -1 ? null : executable.slice(0, at + 4);
}

/**
 * macOS: what the core runs for `executable`. macOS kills an Apple app's
 * executable started by any parent but launchd (its launch constraints), so a
 * bundle goes through LaunchServices: `open -n` makes a new copy beside any the
 * user runs, `-g` leaves the user's front app in front, and `-W` keeps `open`
 * the core's child until the app quits; `--env` marks the copy so the core finds
its pid. Another program runs as given.
 */
export function macosLaunch(executable: string, args: string[], mark: string): string[] {
  const bundle = macosBundle(executable);
  if (!bundle) return [executable, ...args];
  return ['/usr/bin/open', '-n', '-g', '-W', '--env', mark, '-a', bundle, ...(args.length > 0 ? ['--args', ...args] : [])];
}

/**
 * An Xauthority file holding one MIT-MAGIC-COOKIE-1 for any address and
 * display, as libXau reads it: without a cookie any local account could open
 * the display and read or type into its apps.
 */
export function xauthority(cookie: Uint8Array): Buffer {
  const field = (bytes: Uint8Array) => {
    const length = Buffer.alloc(2);
    length.writeUInt16BE(bytes.length);
    return Buffer.concat([length, bytes]);
  };
  const family = Buffer.alloc(2);
  family.writeUInt16BE(0xffff);
  return Buffer.concat([family, field(new Uint8Array()), field(new Uint8Array()), field(Buffer.from('MIT-MAGIC-COOKIE-1')), field(cookie)]);
}

/**
 * The desktop's session bus: the standard session policy, listening in the
 * desktop's folder, with no service directory. Nothing starts on demand, so a
 * keyring that wants a new password, a portal or a notifier never opens a
 * window over the agent's app; the accessibility bus is started by the core.
 */
function busConfig(dir: string): string {
  const escaped = dir.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;');
  return `<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=${escaped}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
`;
}

/** The first line of `stream` that `accept` turns into a value, before the process exits or time runs out. */
async function firstLine<T>(stream: ReadableStream<Uint8Array>, accept: (line: string) => T | null, exited: Promise<number>, what: string, timeoutMs: number): Promise<T> {
  const reader = stream.getReader();
  const decoder = new TextDecoder();
  let text = '', timer: ReturnType<typeof setTimeout> | undefined;
  const lines = (async () => {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) throw new Error(`${what} closed its output before it was ready`);
      text += decoder.decode(value, { stream: true });
      for (let end = text.indexOf('\n'); end !== -1; end = text.indexOf('\n')) {
        const found = accept(text.slice(0, end).trim());
        text = text.slice(end + 1);
        if (found !== null) return found;
      }
    }
  })();
  try {
    return await Promise.race([
      lines,
      exited.then(code => { throw new Error(`${what} exited with code ${code} before it was ready`); }),
      new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(`${what} was not ready after ${timeoutMs / 1000} s`)), timeoutMs); }),
    ]);
  } finally {
    clearTimeout(timer);
    // A read still pending (the process died first) keeps the lock; the stop that follows closes the pipe.
    try { reader.releaseLock(); } catch { /* still reading */ }
  }
}

/** Reads a pipe to its end so the program never blocks on it, keeping the first `APP_LOG_BYTES` in `path`. */
function drainTo(stream: ReadableStream<Uint8Array>, path: string | null, budget: { left: number }): void {
  void (async () => {
    const reader = stream.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) return;
        if (path && budget.left > 0) {
          const kept = value.subarray(0, budget.left);
          budget.left -= kept.length;
          try { appendFileSync(path, kept); } catch { budget.left = 0; }
        }
      }
    } catch {
      // The process is gone.
    }
  })();
}

/** Linux: the processes whose environment carries `mark`, which left the group a stop reaches. */
export function markedProcesses(mark: string, proc = '/proc'): number[] {
  const needle = Buffer.from(`\0${DESKTOP_MARK}=${mark}\0`);
  const found: number[] = [];
  let entries: string[];
  try { entries = readdirSync(proc); } catch { return found; }
  for (const entry of entries) {
    if (!/^\d+$/.test(entry) || Number(entry) === process.pid) continue;
    try {
      const environ = Buffer.concat([Buffer.from([0]), readFileSync(join(proc, entry, 'environ'))]);
      if (environ.includes(needle)) found.push(Number(entry));
    } catch {
      // Gone, or another account's.
    }
  }
  return found;
}

interface Running {
  app: VirtualDesktopApp;
  spawned: SpawnedProcess;
  /** macOS: the app `open` asked LaunchServices for, outside the core's tree, the executable it runs, its launch mark and the pid of that `open`. */
  opened?: Opened;
}

interface Opened { pid: number; executable: string; mark: string; opener: number }

interface Session {
  id: string;
  kind: VirtualDesktopKind;
  dir: string;
  display: string;
  width: number;
  height: number;
  startedAt: number;
  env: Record<string, string>;
  /** Linux: the stack in start order, Xvfb, D-Bus, the accessibility bus, openbox. */
  stack: SpawnedProcess[];
  /** Windows: the hidden desktop, its handle held until the stop, and the module that made it. */
  hidden?: HiddenDesktop;
  desktops?: HiddenDesktops;
  apps: Running[];
  /** macOS: the searches for the pid of an app just opened, which a stop waits for. */
  launches: Set<Promise<void>>;
  stopping: boolean;
  /** The one teardown every stop of this desktop waits for. */
  stopped?: Promise<void>;
}

/** A desktop being started: an archive or the core stopping meanwhile cancels it before it is published. */
interface Starting {
  promise: Promise<Session>;
  cancelled: boolean;
  /** What it launched so far, stopped at once on a cancel so no wait for readiness holds it up. */
  stack: SpawnedProcess[];
}

const CANCELLED = 'its conversation was archived or Boite is stopping';

export interface VirtualDesktopsOptions {
  /** Linux tools; given, the desktop is an X11 one whatever the platform (tests). */
  tools?: () => DesktopTools | VirtualDesktopSupport;
  tempRoot?: string;
  agentDesktop?: AgentDesktopTool;
  platform?: NodeJS.Platform;
  hiddenDesktops?: () => Promise<HiddenDesktops>;
  /** Codex Computer Use, or what its service is built with (tests). */
  computerUse?: CodexComputerUse | CodexComputerUseOptions;
  /** What the Dexter pointer is built with (tests). */
  pointer?: DexterPointerOptions;
}

export class VirtualDesktops {
  readonly #core: Core;
  readonly #tools: () => DesktopTools | VirtualDesktopSupport;
  readonly #toolsGiven: boolean;
  readonly #platform: NodeJS.Platform;
  readonly #hiddenDesktops: (() => Promise<HiddenDesktops>) | undefined;
  readonly #tempRoot: string;
  #agentDesktopTool: AgentDesktopTool | undefined;
  /** The other backend: OpenAI's Codex Computer Use broker, when the owner turned it on and the machine has it. */
  readonly computerUse: CodexComputerUse;
  /** `boite desktop point`: a Dexter-1 server moves the mouse of the Linux desktop, with the owner's setting on. */
  readonly pointer: DexterPointer;
  readonly #sessions = new Map<string, Session>();
  /** One start per conversation, shared by the calls that arrive meanwhile. */
  readonly #starting = new Map<string, Starting>();
  readonly #stops = new Set<Promise<void>>();
  /** The core is stopping: no desktop starts any more. */
  #closed = false;

  constructor(core: Core, options: VirtualDesktopsOptions = {}) {
    this.#core = core;
    this.#tools = options.tools ?? (() => findDesktopTools());
    this.#toolsGiven = options.tools !== undefined;
    this.#platform = options.platform ?? process.platform;
    this.#hiddenDesktops = options.hiddenDesktops ?? (processPlatform.hiddenDesktops ? () => processPlatform.hiddenDesktops!() : undefined);
    this.#tempRoot = options.tempRoot ?? tmpdir();
    this.#agentDesktopTool = options.agentDesktop;
    this.pointer = new DexterPointer(core, { platform: this.#platform, ...options.pointer });
    this.computerUse = options.computerUse instanceof CodexComputerUse ? options.computerUse : new CodexComputerUse(core, { tempRoot: this.#tempRoot, ...options.computerUse });
  }

  // Made on first use: the core sets its data folder after it builds this service.
  get #agentDesktop(): AgentDesktopTool {
    return this.#agentDesktopTool ??= new AgentDesktopTool(join(this.#core.dataDir, 'tools'), this.#core.procs);
  }

  async status({ threadId }: RpcParams<'desktop.status'>, connection?: Connection): Promise<RpcResult<'desktop.status'>> {
    this.#thread(threadId, connection, true);
    const support = await this.#support();
    await this.#dropStale(threadId);
    // Only while the setting is on: off, nothing of the ChatGPT app is looked at.
    const computerUse = this.computerUse.enabled() ? await this.computerUse.status(threadId) : undefined;
    const backend = computerUse?.support.available ? 'codex-computer-use' : 'agent-desktop';
    // On Windows never hand agent-desktop the user's own desktop. Elsewhere status
    // keeps reporting the desktop until its processes and folder are gone.
    const open = this.#sessions.get(threadId);
    const windows = open?.kind === 'windows' || open?.kind === 'session';
    const session = windows && (open.stopping || (open.kind === 'session' && backend !== 'codex-computer-use')) ? null : open;
    const pointer = this.pointer.enabled() ? this.pointer.status(session?.kind ?? null, support.available ? null : noDesktop(support)) : null;
    if (pointer && connection?.identity.principal !== 'owner') pointer.url = null;
    return {
      support,
      session: session ? this.#describe(session) : null,
      backend,
      ...(computerUse ? { computerUse } : {}),
      ...(pointer ? { pointer } : {}),
    };
  }

  /** One `boite desktop point` instruction on the conversation's Linux desktop. */
  async point(params: RpcParams<'desktop.point'>, connection?: Connection): Promise<RpcResult<'desktop.point'>> {
    this.pointer.check(params);
    const thread = this.#thread(params.threadId, connection);
    // Input on a desktop whose programs would run outside the protection: refused like the rest of the desktop.
    if (this.#core.procs.protection.policy(thread.id)) {
      throw refused('this conversation runs under execution protection: what its desktop starts would run outside it', { threadId: thread.id });
    }
    const support = await this.#support();
    if (this.#closed) throw refused('Boite is stopping', { threadId: thread.id });
    if (!support.available) throw refused(noDesktop(support), { threadId: thread.id });
    const session = this.#sessions.get(thread.id);
    return this.pointer.point(thread.id, session && !session.stopping ? session : null, params);
  }

  /** One Codex Computer Use command, refused unless it is the backend. */
  async computerUseCall({ threadId, tool, arguments: args }: RpcParams<'desktop.computerUse'>, connection?: Connection): Promise<RpcResult<'desktop.computerUse'>> {
    if (typeof tool !== 'string' || tool.length === 0 || tool.length > 64) throw invalidParams('tool: expected the name of a Codex Computer Use tool', { field: 'tool' });
    if (typeof args !== 'object' || args === null || Array.isArray(args)) throw invalidParams('arguments: expected a JSON object', { field: 'arguments' });
    const thread = this.#thread(threadId, connection);
    return this.computerUse.call(thread, tool, args);
  }

  /** The agent-desktop to run, installed on the first call that needs it. */
  async tool({ threadId }: RpcParams<'desktop.tool'>, connection?: Connection): Promise<RpcResult<'desktop.tool'>> {
    this.#thread(threadId, connection);
    const support = await this.#support();
    if (!support.available) throw refused(`no virtual desktop on this machine: ${support.reason}`, { threadId });
    try {
      return { path: await this.#agentDesktop.path(), version: this.#agentDesktop.version };
    } catch (error) {
      // Unavailable, not refused: the CLI may then run an agent-desktop of the agent's own.
      throw unavailable(messageOf(error), { threadId });
    }
  }

  async #support(): Promise<VirtualDesktopSupport> {
    if (this.#core.policy.agentDesktopOff()) return { available: false, reason: 'the machine policy turns it off (key agentDesktop)' };
    const backend = await this.#backend();
    return isBackend(backend) ? { available: true } : backend;
  }

  async #backend(): Promise<Backend | VirtualDesktopSupport> {
    if (this.#toolsGiven || this.#platform === 'linux') {
      const tools = this.#tools();
      return isTools(tools) ? { kind: 'x11', tools } : tools;
    }
    if (this.#platform === 'win32') {
      // Codex Computer Use sends real input to the user's own desktop: its apps start there.
      const codex = await this.computerUse.active();
      let desktops: HiddenDesktops | undefined;
      try {
        desktops = await this.#hiddenDesktops?.();
      } catch (error) {
        return { available: false, reason: `hidden desktops did not load: ${messageOf(error)}` };
      }
      if (!desktops) return { available: false, reason: 'this build has no hidden desktops' };
      if (codex) return { kind: 'session', desktops };
      const problem = desktops.unsupported();
      return problem ? { available: false, reason: problem } : { kind: 'windows', desktops };
    }
    if (this.#platform === 'darwin') return { kind: 'macos' };
    return { available: false, reason: `Boite has no desktop for ${this.#platform}` };
  }

  async start({ threadId, width, height }: RpcParams<'desktop.start'>, connection?: Connection): Promise<RpcResult<'desktop.start'>> {
    const problem = virtualDesktopSizeError(width, height);
    if (problem) throw invalidParams(problem, { width, height });
    const thread = this.#thread(threadId, connection);
    if ((width !== undefined || height !== undefined) && !this.#toolsGiven && this.#platform !== 'linux') {
      throw invalidParams('a size is for a Linux desktop; this one has the size of the screen', { width, height });
    }
    const session = await this.#session(thread, width, height);
    return { session: this.#describe(session) };
  }

  async run({ threadId, command, cwd }: RpcParams<'desktop.run'>, connection?: Connection): Promise<RpcResult<'desktop.run'>> {
    const problem = virtualDesktopCommandError(command);
    if (problem) throw invalidParams(problem, { field: 'command' });
    if (typeof cwd !== 'string' || !isAbsolute(cwd) || !isDirectory(cwd)) throw invalidParams('cwd: expected the absolute path of an existing folder', { field: 'cwd' });
    const session = await this.#session(this.#thread(threadId, connection));
    if (session.stopping) throw refused('the desktop is stopping', { threadId });
    const [program, ...given] = command;
    const executable = session.kind === 'macos' ? macosProgram(program!) : program!;
    const args = session.kind === 'x11' ? given : await this.#ownCopy(session, executable, given, threadId);
    // A unique name, made before the spawn: a program on the desktop can remove the folder, and a failed write must not leave a started app untracked.
    const log = join(session.dir, 'logs', `${Date.now()}-${randomBytes(4).toString('hex')}.log`);
    mkdirSync(join(session.dir, 'logs'), { recursive: true, mode: 0o700 });
    writeFileSync(log, '', { mode: 0o600 });
    const bundled = session.kind === 'macos' && macosBundle(executable) !== null;
    const before = bundled ? await this.#running(session, executable) : [];
    // A stop may have come during the waits above: nothing starts on a desktop that is going.
    if (session.stopping) throw refused('the desktop is stopping', { threadId });
    const mark = `${LAUNCH_MARK}=${randomBytes(8).toString('hex')}`;
    let spawned: SpawnedProcess;
    try {
      const [command, ...words] = session.kind === 'windows' ? desktopExecCommand(session.hidden!.path, [executable, ...args])
        : session.kind === 'macos' ? macosLaunch(executable, args, mark) : [executable, ...args];
      spawned = this.#core.procs.spawn(SCOPE, command!, words, { agentRoot: false, cwd, env: withDesktopEnv(process.env, session.env), ...(session.kind === 'session' ? { showWindow: true } : {}) });
    } catch (error) {
      throw refused(`${program} did not start: ${messageOf(error)}`, { threadId });
    }
    const budget = { left: APP_LOG_BYTES };
    drainTo(spawned.proc.stdout, log, budget);
    drainTo(spawned.proc.stderr, log, budget);
    const app: VirtualDesktopApp = { pid: spawned.record.pid, command: command.join(' ').slice(0, 200), startedAt: Date.now(), exitCode: null, log };
    // Tracked before any wait, so a stop meanwhile ends it.
    const running: Running = { app, spawned };
    session.apps.push(running);
    void spawned.exited.then(code => { app.exitCode = code; });
    this.#forgetOldApps(session);
    if (bundled) {
      // An app LaunchServices opened is launchd's child, not `open`'s: the scope and the stop go by its own pid.
      const found = (async () => {
        const opener = spawned.record.pid;
        const opened = await this.#launched(session, executable, before, mark, opener, spawned.exited);
        if (opened === null) return;
        running.opened = { pid: opened, executable, mark, opener };
        app.pid = opened;
        // A stop that came meanwhile could not see this pid yet.
        if (session.stopping) await this.#stopOpened(session, [running]);
      })();
      session.launches.add(found);
      try { await found; } finally { session.launches.delete(found); }
    }
    this.#core.logs.info(`Started a program on virtual desktop ${session.display}`, { source: 'desktop', event: 'desktop.run', threadId, data: { display: session.display, pid: app.pid } });
    await Promise.race([spawned.exited, Bun.sleep(EARLY_EXIT_MS)]);
    return { app: { ...app }, session: this.#describe(session) };
  }

  async stop({ threadId }: RpcParams<'desktop.stop'>, connection?: Connection): Promise<RpcResult<'desktop.stop'>> {
    this.#thread(threadId, connection, true);
    this.pointer.stop(threadId);
    const broker = this.computerUse.close(threadId, 'asked');
    await this.#starting.get(threadId)?.promise.catch(() => {});
    const session = this.#sessions.get(threadId);
    const hadBroker = await broker;
    if (!session) return { stopped: hadBroker };
    await this.#teardown(threadId, session, 'asked');
    return { stopped: true };
  }

  /**
   * Windows and macOS: the arguments that start a copy of the app of its own,
   * a browser's profile in the desktop's folder, or a refusal when the app
   * would hand its window to the user's running copy (single-instance.ts).
   */
  async #ownCopy(session: Session, executable: string, args: string[], threadId: string): Promise<string[]> {
    const roots = session.apps.filter(({ app }) => app.exitCode === null).map(({ app }) => app.pid);
    const launch = singleInstanceLaunch(executable, args, session.dir, await this.#processes(session), roots);
    if ('refused' in launch) throw refused(launch.refused, { threadId });
    if (session.stopping) throw refused('the desktop is stopping', { threadId });
    if (launch.profile) mkdirSync(launch.profile, { recursive: true, mode: 0o700 });
    return launch.args;
  }

  /** Every process of the machine, with its parent and executable. */
  async #processes(session: Session): Promise<ProcessEntry[]> {
    if (session.desktops) return session.desktops.processes();
    const run = await runCommand(this.#core.procs, SCOPE, 'ps', ['-axo', 'pid=,ppid=,comm='], 5_000);
    if (run.code !== 0) throw refused(`ps did not list the processes: ${run.stderr.trim() || `exit code ${run.code}`}`);
    return parsePs(new TextDecoder().decode(run.stdout));
  }

  /** macOS: the pids running `executable`, which `ps` names by its full path. */
  async #running(session: Session, executable: string): Promise<number[]> {
    return (await this.#processes(session)).filter(entry => entry.name === executable).map(entry => entry.pid);
  }

  /** macOS: the pid of the copy `open` just started, or null when none shows within 5 s or `open` ends first. */
  async #launched(session: Session, executable: string, before: number[], mark: string, opener: number, exited: Promise<number>): Promise<number | null> {
    let done = false;
    void exited.then(() => { done = true; });
    // `open` ending on its own means the app is gone; a stop ends it too, while LaunchServices may still be starting the app.
    for (const deadline = Date.now() + 5_000; Date.now() < deadline && !(done && !session.stopping); await Bun.sleep(100)) {
      const fresh = (await this.#running(session, executable).catch(() => [])).filter(pid => !before.includes(pid));
      for (const pid of fresh) if (await this.#ours({ pid, executable, mark, opener })) return pid;
    }
    return null;
  }

  /**
   * macOS: whether `app.pid` is the copy this `open` started, not one the user
   * or another conversation opened at the same time: a third-party app shows
   * the mark `open --env` gave it, and for an Apple app, whose environment SIP
   * hides even from its own account, LaunchServices names the `open` that
   * asked for it.
   */
  async #ours(app: Opened): Promise<boolean> {
    if ((await this.#environment(app.pid)).includes(` ${app.mark}`)) return true;
    const run = await runCommand(this.#core.procs, SCOPE, 'lsappinfo', ['info', '-only', 'LSParentASN', String(app.pid)], 5_000).catch(() => null);
    // `"LSParentASN"=ASN:0x1-0xd1e:` names the launcher by its pid in hex.
    return run?.code === 0 && new TextDecoder().decode(run.stdout).trim().endsWith(`-0x${app.opener.toString(16)}:`);
  }

  /** macOS: a process's command line and environment, as `ps -E` shows them to its own account, or ''. */
  async #environment(pid: number): Promise<string> {
    const run = await runCommand(this.#core.procs, SCOPE, 'ps', ['-E', '-ww', '-o', 'command=', '-p', String(pid)], 5_000).catch(() => null);
    return run?.code === 0 ? new TextDecoder().decode(run.stdout).trim() : '';
  }

  /**
   * macOS: SIGTERM, then SIGKILL after 3 s, to each app LaunchServices opened
   * that is still the copy its `open` started (#ours), whatever that `open` did
   * since: a pid reused by another process is never signalled.
   */
  async #stopOpened(session: Session, apps: Running[]): Promise<void> {
    const opened: Opened[] = [];
    for (const { opened: app } of apps) if (app && await this.#ours(app)) opened.push(app);
    if (opened.length === 0) return;
    const alive = async () => {
      const now = await this.#processes(session).catch(() => []);
      return opened.filter(({ pid, executable }) => now.some(entry => entry.pid === pid && entry.name === executable)).map(({ pid }) => pid);
    };
    const signal = (pids: number[], name: NodeJS.Signals) => { for (const pid of pids) { try { process.kill(pid, name); } catch { /* gone */ } } };
    signal(await alive(), 'SIGTERM');
    let left = await alive();
    for (const deadline = Date.now() + 3_000; left.length > 0 && Date.now() < deadline; left = await alive()) await Bun.sleep(100);
    signal(left, 'SIGKILL');
  }

  /** An archived or removed conversation: its desktop goes, and one still starting never opens, without waiting. */
  release(threadId: string): void {
    this.pointer.stop(threadId);
    const starting = this.#starting.get(threadId);
    if (starting) this.#cancel(starting);
    const session = this.#sessions.get(threadId);
    if (session) this.#track(this.#teardown(threadId, session, 'its conversation was archived'));
    this.#track(this.computerUse.release(threadId));
  }

  /** The core stops: every desktop with it, those still starting included. */
  async stopAll(): Promise<void> {
    this.#closed = true;
    this.pointer.stopAll();
    const starting = [...this.#starting.values()];
    for (const start of starting) this.#cancel(start);
    await Promise.allSettled(starting.map(start => start.promise));
    for (const [threadId, session] of this.#sessions) this.#track(this.#teardown(threadId, session, 'Boite stopped'));
    this.#track(this.computerUse.closeAll());
    await Promise.allSettled(this.#stops);
  }

  /** The start fails as soon as the part it waits on exits; its catch then clears what remains. */
  #cancel(starting: Starting): void {
    starting.cancelled = true;
    for (const part of starting.stack) void part.stop().catch(() => {});
  }

  #track(stop: Promise<void>): void {
    this.#stops.add(stop);
    void stop.finally(() => this.#stops.delete(stop));
  }

  #thread(threadId: string, connection?: Connection, allowArchived = false): ThreadSummary {
    const thread = this.#core.threads.require(threadId);
    if (thread.archived && !allowArchived) throw refused('a virtual desktop needs an active conversation', { threadId });
    if (connection && deviceBound(connection.identity.principal) && !connection.subscriptions.has(threadId)) {
      throw refused('subscribe to the conversation before using its desktop', { threadId });
    }
    return thread;
  }

  #describe(session: Session): VirtualDesktopSession {
    return {
      kind: session.kind,
      display: session.display,
      width: session.width,
      height: session.height,
      startedAt: session.startedAt,
      env: { ...session.env },
      apps: session.apps.map(({ app }) => ({ ...app })),
    };
  }

  #forgetOldApps(session: Session): void {
    while (session.apps.length > VIRTUAL_DESKTOP_APPS_MAX) {
      const at = session.apps.findIndex(({ app }) => app.exitCode !== null);
      if (at === -1) return;
      session.apps.splice(at, 1);
    }
  }

  /**
   * Windows: a desktop made for the other backend goes before anything uses it.
   * The user's own desktop must never outlive Codex Computer Use, or agent-desktop
   * would act on it without an approval card; a hidden desktop is out of the
   * broker's sight once Codex Computer Use takes over.
   */
  async #dropStale(threadId: string): Promise<void> {
    const session = this.#sessions.get(threadId);
    if (!session || (session.kind !== 'windows' && session.kind !== 'session')) return;
    // A teardown already running: wait for it, so no caller meanwhile sees the old desktop.
    if (session.stopping) { await session.stopped?.catch(() => {}); return; }
    if ((session.kind === 'session') === await this.computerUse.active()) return;
    if (this.#sessions.get(threadId) === session && !session.stopping) await this.#teardown(threadId, session, 'its desktop backend changed');
  }

  async #session(thread: ThreadSummary, width?: number, height?: number): Promise<Session> {
    // Before an open desktop is reused: one started before the protection came on would run programs outside it.
    if (this.#core.procs.protection.policy(thread.id)) {
      throw refused('this conversation runs under execution protection: what its desktop starts would run outside it', { threadId: thread.id });
    }
    await this.#dropStale(thread.id);
    const open = this.#sessions.get(thread.id);
    if (open && !open.stopping) return open;
    if (this.#closed) throw refused('Boite is stopping', { threadId: thread.id });
    const pending = this.#starting.get(thread.id);
    if (pending) return pending.promise;
    const starting = { cancelled: false, stack: [] } as unknown as Starting;
    starting.promise = (async () => {
      const backend = await this.#backend();
      if (!isBackend(backend)) throw refused(`no virtual desktop on this machine: ${backend.reason}`, { threadId: thread.id, missing: backend.missing });
      // Fetched while the desktop starts, so the first snapshot does not wait for it.
      void this.#agentDesktop.path().catch(() => {});
      if (backend.kind === 'x11') return this.#launch(thread.id, backend.tools, width ?? VIRTUAL_DESKTOP_SIZE.defaultWidth, height ?? VIRTUAL_DESKTOP_SIZE.defaultHeight, starting);
      return this.#open(thread.id, backend, starting);
    })()
      .finally(() => { if (this.#starting.get(thread.id) === starting) this.#starting.delete(thread.id); });
    this.#starting.set(thread.id, starting);
    return starting.promise;
  }

  async #launch(threadId: string, tools: DesktopTools, width: number, height: number, starting: Starting): Promise<Session> {
    const dir = await mkdtemp(join(this.#tempRoot, 'boite-desktop-'));
    const id = randomBytes(12).toString('hex');
    const stack = starting.stack;
    const spawn = (command: string, args: string[], env: Record<string, string | undefined>) => {
      if (starting.cancelled) throw new Error(CANCELLED);
      const spawned = this.#core.procs.spawn(SCOPE, command, args, { agentRoot: false, cwd: dir, env });
      stack.push(spawned);
      return spawned;
    };
    try {
      for (const sub of ['agent-desktop', 'logs', ...DESKTOP_XDG_DIRS]) mkdirSync(join(dir, sub), { mode: 0o700 });
      writeFileSync(join(dir, 'Xauthority'), xauthority(randomBytes(16)), { mode: 0o600 });
      writeFileSync(join(dir, 'bus.conf'), busConfig(dir), { mode: 0o600 });
      const base = withDesktopEnv(process.env, { ...desktopEnv(dir, '', '', id), DISPLAY: '', DBUS_SESSION_BUS_ADDRESS: '' });

      // -displayfd picks a free display and prints its number once it accepts clients.
      const xvfb = spawn(tools.xvfb, ['-displayfd', '1', '-screen', '0', `${width}x${height}x24`, '-nolisten', 'tcp', '-auth', join(dir, 'Xauthority')], base);
      drainTo(xvfb.proc.stderr, null, { left: 0 });
      const display = `:${await firstLine(xvfb.proc.stdout, line => /^\d+$/.test(line) ? line : null, xvfb.exited, 'Xvfb', START_TIMEOUT_MS)}`;
      drainTo(xvfb.proc.stdout, null, { left: 0 });

      const bus = spawn(tools.dbus, [`--config-file=${join(dir, 'bus.conf')}`, '--nofork', '--print-address=1'], { ...base, DISPLAY: display });
      drainTo(bus.proc.stderr, null, { left: 0 });
      const address = await firstLine(bus.proc.stdout, line => line.startsWith('unix:') ? line : null, bus.exited, 'dbus-daemon', START_TIMEOUT_MS);
      drainTo(bus.proc.stdout, null, { left: 0 });

      const env = desktopEnv(dir, display, address, id);
      const full = withDesktopEnv(process.env, env);
      const atspi = spawn(tools.atspi, ['--launch-immediately'], full);
      drainTo(atspi.proc.stdout, null, { left: 0 });
      drainTo(atspi.proc.stderr, null, { left: 0 });
      await this.#accessibilityBus(tools, full, starting);

      // openbox runs its --startup command once it manages the screen.
      const openbox = spawn(tools.openbox, ['--sm-disable', '--startup', `echo ${READY}`], full);
      drainTo(openbox.proc.stderr, null, { left: 0 });
      await firstLine(openbox.proc.stdout, line => line === READY ? true : null, openbox.exited, 'openbox', START_TIMEOUT_MS);
      drainTo(openbox.proc.stdout, null, { left: 0 });

      // Archived, removed or the core stopping while it started: it is not published, and the catch below stops it.
      if (starting.cancelled || this.#closed || this.#core.threads.require(threadId).archived) throw new Error(CANCELLED);
      const session: Session = { id, kind: 'x11', dir, display, width, height, startedAt: Date.now(), env, stack, apps: [], launches: new Set(), stopping: false };
      this.#sessions.set(threadId, session);
      // The display, the bus or the window manager gone takes the desktop with it.
      for (const part of stack) void part.exited.then(() => { if (this.#sessions.get(threadId) === session && !session.stopping) this.#track(this.#teardown(threadId, session, 'a part of it exited')); });
      this.#core.logs.info(`Started virtual desktop ${display} at ${width}x${height}`, { source: 'desktop', event: 'desktop.start', threadId, data: { display, width, height } });
      return session;
    } catch (error) {
      await this.#kill(stack, [], id, dir);
      // A cancel shows up as a part that exited before it was ready: say why it really stopped.
      throw refused(`the virtual desktop did not start: ${starting.cancelled || this.#closed ? CANCELLED : messageOf(error)}`, { threadId });
    }
  }

  /**
   * A Windows or macOS desktop: nothing runs until an app does. Windows makes
   * the hidden desktop the apps start on; macOS has the user's session.
   */
  async #open(threadId: string, backend: Exclude<Backend, { kind: 'x11' }>, starting: Starting): Promise<Session> {
    const dir = await mkdtemp(join(this.#tempRoot, 'boite-desktop-'));
    const id = randomBytes(12).toString('hex');
    let hidden: HiddenDesktop | undefined;
    try {
      // Before its folders, so they inherit it.
      if (backend.kind === 'windows' || backend.kind === 'session') backend.desktops.privateFolder(dir);
      for (const sub of ['agent-desktop', 'logs']) mkdirSync(join(dir, sub), { mode: 0o700 });
      hidden = backend.kind === 'windows' ? backend.desktops.create(`boite-${id.slice(0, 16)}`) : undefined;
      if (starting.cancelled || this.#closed || this.#core.threads.require(threadId).archived) throw new Error(CANCELLED);
      const display = hidden?.name ?? (backend.kind === 'session' ? 'session' : 'background');
      const session: Session = {
        id, kind: backend.kind, dir, display, width: hidden?.width ?? 0, height: hidden?.height ?? 0, startedAt: Date.now(),
        env: sharedDesktopEnv(dir, id), stack: [], ...(hidden ? { hidden } : {}), ...(backend.kind === 'windows' || backend.kind === 'session' ? { desktops: backend.desktops } : {}), apps: [], launches: new Set(), stopping: false,
      };
      this.#sessions.set(threadId, session);
      this.#core.logs.info(backend.kind === 'windows' ? `Started hidden desktop ${display}` : backend.kind === 'session' ? 'Started a desktop on the user\'s session' : 'Started a background desktop', { source: 'desktop', event: 'desktop.start', threadId, data: { display, kind: backend.kind } });
      return session;
    } catch (error) {
      hidden?.close();
      await rm(dir, { recursive: true, force: true }).catch(() => {});
      throw refused(`the desktop did not start: ${starting.cancelled || this.#closed ? CANCELLED : messageOf(error)}`, { threadId });
    }
  }

  /** Waits until the accessibility bus answers on the session bus, so the first app finds it. */
  async #accessibilityBus(tools: DesktopTools, env: Record<string, string | undefined>, starting: Starting): Promise<void> {
    if (!tools.dbusSend) { await Bun.sleep(500); return; }
    const deadline = Date.now() + 5_000;
    while (Date.now() < deadline) {
      if (starting.cancelled) throw new Error(CANCELLED);
      const run = await runCommand(this.#core.procs, SCOPE, tools.dbusSend, [
        '--session', '--print-reply', '--dest=org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus.NameHasOwner', 'string:org.a11y.Bus',
      ], 2_000, { env });
      if (new TextDecoder().decode(run.stdout).includes('boolean true')) return;
      await Bun.sleep(100);
    }
    throw new Error('the accessibility bus did not answer within 5 s');
  }

  #teardown(threadId: string, session: Session, why: string): Promise<void> {
    session.stopping = true;
    session.stopped ??= (async () => {
      await Promise.allSettled(session.launches);
      await this.#stopOpened(session, session.apps);
      await this.#kill(session.stack, session.apps.map(({ spawned }) => spawned), session.id, session.dir, session.hidden);
      if (this.#sessions.get(threadId) === session) this.#sessions.delete(threadId);
      this.#core.logs.info(`Stopped virtual desktop ${session.display}: ${why}`, { source: 'desktop', event: 'desktop.stop', threadId, data: { display: session.display } });
    })();
    return session.stopped;
  }

  /**
   * Apps first, then the stack from the top, then what left their trees: on
   * Linux whatever carries the mark, on Windows whatever still owns a window
   * on the hidden desktop, which then goes. Then the folder.
   */
  async #kill(stack: SpawnedProcess[], apps: SpawnedProcess[], id: string, dir: string, hidden?: HiddenDesktop): Promise<void> {
    await Promise.allSettled(apps.map(app => app.stop()));
    for (const part of [...stack].reverse()) await part.stop().catch(() => {});
    const strays = process.platform === 'linux' ? markedProcesses(id) : hidden?.windowPids().filter(pid => pid !== process.pid) ?? [];
    for (const pid of strays) {
      try { process.kill(pid, 'SIGKILL'); } catch { /* already gone */ }
    }
    hidden?.close();
    await rm(dir, { recursive: true, force: true }).catch(() => {});
  }
}

function isDirectory(path: string): boolean {
  try { return statSync(path).isDirectory(); } catch { return false; }
}
