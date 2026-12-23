/*
 * Codex Computer Use for `boite desktop`: OpenAI's official broker from the
 * ChatGPT desktop app, which the core runs for a conversation while the
 * owner's `codexComputerUse` setting is on and the machine has it (detect.ts).
 * No model runs in the broker: each `boite desktop` command is one tool call,
 * chosen by the agent. macOS speaks to the app's `codex app-server`
 * (app-server.ts); Windows to a child process holding the `@oai/sky` client
 * (sky-host.ts, sky.ts). The broker's requests to use an app become the
 * conversation's permission card, never answered for the owner. Images are
 * written as files in the conversation's temporary folder (results.ts).
 *
 * One broker per conversation, started by its first call. Its turn ends
 * `TURN_IDLE_MS` after the last call or when the agent's turn ends, which
 * takes the overlay away and gives the user the mouse and keyboard back on
 * Windows. A stop, an archive, the policy, the setting turned off or the core
 * stopping close it; its processes go through the registry's stop.
 * See docs/internals/desktop.md#codex-computer-use.
 */
import {
  codexComputerUseCallError,
  type CodexComputerUseResult,
  type CodexComputerUseStatus,
  type CodexComputerUseSupport,
  type Settings,
  type ThreadSummary,
  type Turn,
} from '@boite/contracts';
import { lstatSync, mkdirSync, realpathSync, rmSync, symlinkSync, writeFileSync, type Stats } from 'node:fs';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir, userInfo } from 'node:os';
import { join } from 'node:path';
import type { Core } from '../../core.ts';
import { invalidParams, messageOf, refused, unavailable } from '../../errors.ts';
import { processPlatform } from '../../platform/index.ts';
import { runCommand } from '../../run-command.ts';
import { codexHostCommand } from '../launcher.ts';
import { appServerConfig, appServerEnv, startAppServer, type Approve, type Broker, type BrokerProcess } from './app-server.ts';
import { CodexComputerUseDetector, MACOS_APP, nodeDetectFs, type CodexComputerUseDetection, type CodexComputerUseInstall } from './detect.ts';
import { brokerResult } from './results.ts';
import { startSkyHost } from './sky.ts';

const SCOPE = 'system:desktop';
/** The broker's turn ends this long after the last command: on Windows the user has the mouse and keyboard back. */
export const TURN_IDLE_MS = 15_000;
/** How long an approval card waits for the owner before the command fails. */
export const APPROVAL_TIMEOUT_MS = 5 * 60_000;
/** The longest one command runs, an approval card included. */
export const CALL_TIMEOUT_MS = 10 * 60_000;
export const POLICY_REASON = 'the machine policy turns it off (key agentDesktop)';
export const SETTING_OFF = 'Codex Computer Use is off: the owner turns it on in Settings > Experiments, or an agent asks with `boite settings request codexComputerUse true --why "..."`';

interface Session {
  broker: Broker | null;
  starting: Promise<Broker> | null;
  startedAt: number;
  calls: number;
  inFlight: number;
  idle: ReturnType<typeof setTimeout> | undefined;
  /** Approval cards still open, withdrawn by a close. */
  tickets: Set<{ withdraw(): void }>;
  closing: Promise<void> | null;
}

export interface CodexComputerUseOptions {
  /** Detection; tests give a fixed answer. */
  detect?: () => Promise<CodexComputerUseDetection>;
  /** Starts the broker for an install; tests give a fake one. */
  launch?: (install: CodexComputerUseInstall, threadId: string) => Promise<Broker>;
  /** Where each conversation's folder of images goes. */
  tempRoot?: string;
  turnIdleMs?: number;
  approvalTimeoutMs?: number;
  callTimeoutMs?: number;
}

export class CodexComputerUse {
  readonly #core: Core;
  readonly #detect: () => Promise<CodexComputerUseDetection>;
  readonly #launch: (install: CodexComputerUseInstall, threadId: string) => Promise<Broker>;
  readonly #tempRoot: string;
  readonly #turnIdleMs: number;
  readonly #approvalTimeoutMs: number;
  readonly #callTimeoutMs: number;
  readonly #sessions = new Map<string, Session>();
  readonly #closes = new Set<Promise<void>>();
  #unsubscribe: (() => void) | null = null;
  #closed = false;

  constructor(core: Core, options: CodexComputerUseOptions = {}) {
    this.#core = core;
    if (options.detect) this.#detect = options.detect;
    else {
      const run = (command: string, args: string[]) => runCommand(core.procs, SCOPE, command, args, 20_000)
        .then(result => ({ code: result.code, stdout: new TextDecoder().decode(result.stdout), stderr: result.stderr }));
      const detector = new CodexComputerUseDetector({
        platform: process.platform,
        arch: process.arch,
        home: userInfo().homedir,
        fs: nodeDetectFs,
        signature: processPlatform.codeSignature ? (path, signer) => processPlatform.codeSignature!(path, signer, run) : null,
        run,
      });
      this.#detect = () => detector.get();
    }
    this.#launch = options.launch ?? ((install, threadId) => this.#start(install, threadId));
    this.#tempRoot = join(options.tempRoot ?? tmpdir(), 'boite-computer-use');
    this.#turnIdleMs = options.turnIdleMs ?? TURN_IDLE_MS;
    this.#approvalTimeoutMs = options.approvalTimeoutMs ?? APPROVAL_TIMEOUT_MS;
    this.#callTimeoutMs = options.callTimeoutMs ?? CALL_TIMEOUT_MS;
  }

  /** The owner's setting, held off in a build below the experiment's tag. */
  enabled(): boolean {
    return this.#core.settings.get().codexComputerUse === true;
  }

  /** Whether the broker can run here, policy first. */
  async support(): Promise<CodexComputerUseSupport> {
    if (this.#core.policy.agentDesktopOff()) return { available: false, reason: POLICY_REASON };
    const found = await this.#detect();
    return found.available ? { available: true, platform: found.platform, version: found.version } : found;
  }

  /** What `desktop.status` shows while the setting is on. */
  async status(threadId: string): Promise<CodexComputerUseStatus> {
    const session = this.#sessions.get(threadId);
    return { support: await this.support(), broker: session?.broker ? { startedAt: session.startedAt, calls: session.calls } : null };
  }

  /** Whether the next command of a conversation goes to the broker: the setting on, and the broker here. */
  async active(): Promise<boolean> {
    return this.enabled() && (await this.support()).available;
  }

  /** The setting, the policy, execution protection and the core stopping, checked again after every wait. */
  #allowed(thread: ThreadSummary): void {
    if (!this.enabled()) throw refused(SETTING_OFF, { threadId: thread.id });
    if (this.#core.policy.agentDesktopOff()) throw refused(`no Codex Computer Use: ${POLICY_REASON}`, { threadId: thread.id });
    if (this.#core.procs.protection.policy(thread.id)) {
      throw refused('this conversation runs under execution protection: Codex Computer Use would act outside it', { threadId: thread.id });
    }
    if (this.#closed) throw refused('Boite is stopping', { threadId: thread.id });
  }

  async call(thread: ThreadSummary, tool: string, args: Record<string, unknown>): Promise<CodexComputerUseResult> {
    this.#allowed(thread);
    // Followed before detection, and the session registered before it: a stop, the setting
    // turned off or the core stopping while detection runs closes it, and nothing starts.
    this.#subscribe();
    let session = this.#sessions.get(thread.id);
    if (session?.closing) await session.closing;
    this.#allowed(thread);
    session = this.#sessions.get(thread.id);
    if (!session) {
      session = { broker: null, starting: null, startedAt: Date.now(), calls: 0, inFlight: 0, idle: undefined, tickets: new Set(), closing: null };
      this.#sessions.set(thread.id, session);
    }
    const current = session;
    const unused = () => { if (!current.broker && !current.starting && this.#sessions.get(thread.id) === current) this.#sessions.delete(thread.id); };
    let found: CodexComputerUseDetection;
    try {
      found = await this.#detect();
      if (this.#sessions.get(thread.id) !== current || current.closing) throw refused('Codex Computer Use was stopped while it started', { threadId: thread.id });
      this.#allowed(thread);
      if (!found.available) throw refused(`no Codex Computer Use on this machine: ${found.reason}`, { threadId: thread.id });
      const problem = codexComputerUseCallError(found.platform, tool, args);
      if (problem) throw invalidParams(problem, { tool });
    } catch (error) {
      unused();
      throw error;
    }
    const broker = await this.#broker(thread.id, session, found);
    const dir = this.#temp(thread.id);
    let approvals = 0;
    const approve: Approve = async (request) => {
      approvals++;
      return this.#approve(thread, session, request.message, request.toolTitle, request.toolParams);
    };
    clearTimeout(session.idle);
    session.inFlight++;
    try {
      const result = await broker.call(tool, args, approve, this.#callTimeoutMs);
      session.calls++;
      return brokerResult(tool, found.platform, result, dir, approvals);
    } catch (error) {
      throw refused(`Codex Computer Use ${tool} failed: ${messageOf(error)}`, { threadId: thread.id, tool });
    } finally {
      session.inFlight--;
      if (session.inFlight === 0 && this.#sessions.get(thread.id) === session && !session.closing) {
        session.idle = setTimeout(() => { void broker.endTurn(); }, this.#turnIdleMs);
        session.idle.unref?.();
      }
    }
  }

  /** The broker of a session, started once; a broker that ended takes the session with it. */
  async #broker(threadId: string, session: Session, install: CodexComputerUseInstall): Promise<Broker> {
    if (session.broker) return session.broker;
    session.starting ??= (async () => {
      try {
        const broker = await this.#launch(install, threadId);
        if (this.#sessions.get(threadId) !== session || session.closing) {
          await broker.close().catch(() => {});
          throw new Error('the broker was stopped while it started');
        }
        session.broker = broker;
        session.startedAt = Date.now();
        void broker.ended.then((reason) => {
          if (this.#sessions.get(threadId) !== session) return;
          clearTimeout(session.idle);
          this.#sessions.delete(threadId);
          this.#core.logs.info(`Codex Computer Use ended: ${reason}`, { source: 'desktop', event: 'desktop.computer-use.end', threadId });
        });
        this.#core.logs.info(`Started Codex Computer Use (${install.version})`, { source: 'desktop', event: 'desktop.computer-use.start', threadId, data: { platform: install.platform, version: install.version } });
        return broker;
      } catch (error) {
        if (this.#sessions.get(threadId) === session) this.#sessions.delete(threadId);
        throw unavailable(messageOf(error), { threadId });
      } finally {
        session.starting = null;
      }
    })();
    return session.starting;
  }

  /** One approval: the conversation's permission card, bounded; never answered for the owner. */
  async #approve(thread: ThreadSummary, session: Session, message: string, toolTitle: string | null, toolParams: unknown): Promise<true | string> {
    const turn: Turn | null = this.#core.journal.runningTurn(thread.id);
    if (!turn) return 'Codex Computer Use asked to use an app, and no turn of this conversation runs to show the approval card on';
    const ticket = this.#core.threads.cards.requestPermission(
      this.#core.threads.require(thread.id), turn, 'mcp:computer-use',
      { message, tool_title: toolTitle, tool_params: toolParams },
      'Codex Computer Use asks to use an app for this conversation until its desktop stops',
    );
    session.tickets.add(ticket);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const decision = await Promise.race([
        ticket,
        new Promise<'timeout'>((resolve) => { timer = setTimeout(() => resolve('timeout'), this.#approvalTimeoutMs); }),
      ]);
      if (decision === 'timeout') {
        ticket.withdraw();
        return `no one answered the approval card within ${Math.round(this.#approvalTimeoutMs / 60_000)} min`;
      }
      return decision === 'allow' ? true : 'the owner declined the approval card';
    } finally {
      clearTimeout(timer);
      session.tickets.delete(ticket);
    }
  }

  /** Ends a conversation's broker: its turn, its cards and its processes. True when one ran. */
  async close(threadId: string, why: string): Promise<boolean> {
    const session = this.#sessions.get(threadId);
    if (!session) return false;
    session.closing ??= (async () => {
      clearTimeout(session.idle);
      for (const ticket of [...session.tickets]) ticket.withdraw();
      const broker = session.broker ?? await session.starting?.catch(() => null) ?? null;
      await broker?.close().catch(() => {});
      if (this.#sessions.get(threadId) === session) this.#sessions.delete(threadId);
      if (broker) this.#core.logs.info(`Stopped Codex Computer Use: ${why}`, { source: 'desktop', event: 'desktop.computer-use.stop', threadId });
    })();
    const closing = session.closing;
    this.#closes.add(closing);
    void closing.finally(() => this.#closes.delete(closing));
    await closing;
    return true;
  }

  /** An archived or removed conversation: the broker goes, and its images with it. */
  release(threadId: string): Promise<void> {
    return this.close(threadId, 'its conversation was archived').then(() => {}, () => {}).finally(() => {
      try { rmSync(join(this.#tempRoot, threadId), { recursive: true, force: true }); } catch { /* not there */ }
    });
  }

  /** The core stops: every broker with it. */
  async closeAll(why = 'Boite stopped'): Promise<void> {
    this.#closed = true;
    this.#unsubscribe?.();
    this.#unsubscribe = null;
    await this.#closeEvery(why);
  }

  async #closeEvery(why: string): Promise<void> {
    for (const threadId of [...this.#sessions.keys()]) void this.close(threadId, why);
    await Promise.allSettled([...this.#closes]);
  }

  /** The policy, the setting and the agent's turns, followed once a broker may run. */
  #subscribe(): void {
    if (this.#unsubscribe) return;
    const offPolicy = this.#core.policy.onChange(() => {
      if (this.#core.policy.agentDesktopOff()) void this.#closeEvery('the machine policy turned it off');
    });
    const offBus = this.#core.bus.onAny((name, payload) => {
      if (name === 'settings.updated' && (payload as Settings).codexComputerUse !== true) void this.#closeEvery('Codex Computer Use was turned off in Settings');
      if (name === 'turn.finished') {
        // The agent's turn is over: the user has the screen back until its next command.
        const session = this.#sessions.get((payload as Turn).threadId);
        if (session?.broker && !session.closing) {
          clearTimeout(session.idle);
          void session.broker.endTurn();
        }
      }
    });
    this.#unsubscribe = () => { offPolicy(); offBus(); };
  }

  /**
   * The conversation's folder of images, real path. On a shared temporary
   * folder another account could create it first or put a link there: both
   * are refused.
   */
  #temp(threadId: string): string {
    const dir = join(this.#tempRoot, threadId);
    try { mkdirSync(dir, { recursive: true, mode: 0o700 }); } catch { /* checked below */ }
    for (const folder of [this.#tempRoot, dir]) {
      let stat: Stats | undefined;
      try { stat = lstatSync(folder); } catch { /* missing: refused below */ }
      if (!stat?.isDirectory() || (process.getuid !== undefined && stat.uid !== process.getuid())) {
        throw refused(`${folder} is not a folder of this user's: remove it and try again`, { threadId });
      }
    }
    return realpathSync(dir);
  }

  /** The real broker: the app-server on macOS, the `@oai/sky` host on Windows, both through the registry. */
  async #start(install: CodexComputerUseInstall, _threadId: string): Promise<Broker> {
    if (install.platform === 'macos') {
      const temp = await mkdtemp(join(tmpdir(), 'boite-codex-cu-'));
      const codexHome = join(temp, 'codex-home'), workDir = join(temp, 'work');
      mkdirSync(codexHome, { mode: 0o700 });
      mkdirSync(workDir, { mode: 0o700 });
      writeFileSync(join(codexHome, 'config.toml'), appServerConfig(workDir, install.clientPath, install.codexPath), { mode: 0o600 });
      const componentHome = install.componentHome ?? legacyComponentHome(temp, install.appPath);
      const spawned = this.#core.procs.spawnPiped(SCOPE, install.codexPath, ['app-server', '--stdio'], {
        agentRoot: false, cwd: workDir, env: appServerEnv(codexHome, temp),
      });
      return startAppServer({
        process: pipedProcess(spawned, () => rm(temp, { recursive: true, force: true })),
        workDir,
        clientPath: install.clientPath,
        componentHome,
        clientName: 'boite_desktop',
        version: this.#core.version,
      });
    }
    const [command, ...args] = codexHostCommand([install.packagePath, install.helperPath, install.codexPath]);
    const spawned = this.#core.procs.spawnPiped(SCOPE, command!, args, { agentRoot: false });
    return startSkyHost(pipedProcess(spawned, async () => {}));
  }
}

/**
 * Older ChatGPT builds keep the app inside their bundle, where the client's
 * `turn-ended` does not look: a private CODEX_HOME whose `computer-use/`
 * links to the verified app lets it find it, as codex-computer-use-mcp does
 * (`src/direct-broker.ts`, MIT, Thomas Mustier). It goes with `temp`.
 */
export function legacyComponentHome(temp: string, appPath: string): string {
  const home = join(temp, 'turn-ended-home');
  mkdirSync(join(home, 'computer-use'), { recursive: true, mode: 0o700 });
  symlinkSync(appPath, join(home, 'computer-use', MACOS_APP));
  return home;
}

/** A registry process as the brokers read it; its stop also removes what `cleanup` names. */
export function pipedProcess(spawned: ReturnType<Core['procs']['spawnPiped']>, cleanup: () => Promise<void>): BrokerProcess {
  const { proc } = spawned;
  let stopped: Promise<void> | null = null;
  return {
    write(line) { proc.stdin.write(line); void proc.stdin.flush(); },
    closeInput() { void proc.stdin.end(); },
    stdout: proc.stdout,
    stderr: proc.stderr,
    exited: spawned.exited,
    stop() {
      stopped ??= spawned.stop().catch(() => {}).then(() => cleanup().catch(() => {}));
      return stopped;
    },
  };
}
