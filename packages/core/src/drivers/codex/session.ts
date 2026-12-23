import { logMessageOf, withLogDiagnostic } from '../../log-errors.ts';
import type { ModelInfo, QuestionAnswer } from '@boite/contracts';
import pkg from '../../../package.json';
import { messageOf, unavailable } from '../../errors.ts';
import { tildePath } from '../../paths.ts';
import { openAiCacheLife } from '../../prompt-cache.ts';
import type { SpawnedChild } from '../../procs.ts';
import { profileFor, resolveExecutable } from '../../providers/resolve.ts';
import { subscriptionProxyCodexArgs } from '../../subscription-proxy.ts';
import type { LiveTurnSettings, ProbeContext, QuestionAsk, SessionContext, TurnContext } from '../types.ts';
import { noteOpening, preparedModels } from './models.ts';
import { afterProcessExit, afterReport, type ExitReport, exitSentence, exitWithin, settleWithin } from '../exit.ts';
import { answerTextOf, imageInputsOf, mediaInputsOf, modelOf, optionsOf, planTasksOf, questionTextOf, servedOf, textOf, toolViewOf } from './mapping.ts';
import type { CodexHookRun, CodexHooksListed, CodexInitialized, CodexItem, CodexQuestion, CodexThreadOpened, CodexTurnRecord, Timer } from './protocol.ts';
import {
  CLIENT_NAME, codexMinor,
  COMMAND_TOOL_NAME,
  EXIT_GRACE_MS,
  FILE_CHANGE_TOOL_NAME,
  HOOK_OUTCOMES,
  contextArgs,
  MODE_POLICY, overUserEnables,
  PERMISSIONS_TOOL_NAME, readOnlyEnv,
  STDERR_MAX,
} from './protocol.ts';
import { CodexRpc } from './rpc.ts';
import { CodexSkillCommands } from './skills.ts';
import { resumeThread, ThreadLostError } from './resume.ts';
import { conversationConfig, threadConfig } from './config.ts';
import { takesAsyncThreshold } from './async-compaction.ts';
import { sessionMcp } from '../mcp.ts';
import { updateTurnSettings } from './live-settings.ts';
import { CodexTurn } from './turn.ts';
import { CodexUsageReports } from './usage-report.ts';
import { IdleTimer } from '../idle-timer.ts';
import { SessionTurns } from '../session-turns.ts';
import { CodexPrediction } from './prediction.ts';
import { CodexRateLimits } from './rate-limits.ts';
import { SpentWindows, turnError } from './availability.ts';
import { SessionRetention } from '../session-retention.ts';
import { endOnClose, releaseChild } from '../session-close.ts';
import { noteReady } from '../driver-log.ts';
import { CodexWriter } from './writer.ts';
import { CodexBackground } from './background.ts';
import {PROTECTED_CODEX_ARGS, protectedCodexConfig, protectedCodexThread} from './protected.ts';
import {PROTECTED_TOOL, protectedTool, PROTECTED_COMMIT, protectedCommit} from '../protected.ts';

/** How long a stopped turn waits for the agent to end it before its process is stopped. */
const STOP_GRACE_MS = 3_000;
const SQLITE_INIT_ATTEMPTS = 3;
const SQLITE_INIT_BACKOFF_MS = 500;
const SQLITE_INIT_CLOSE_MS = 2_000;
/**
 * How long the writer waits for `close` after `exit`. A tool the agent started
 * can inherit its pipes and outlive it, and `close` waits for that tool; the
 * rollout writer ended with the app-server process.
 */
const WRITER_CLOSE_GRACE_MS = 2_000;

/**
 * One app-server per thread, initialized and opened once. Warm retention reuses
 * it between turns until idle expiry, a stop, an archive, shutdown or new setup.
 */
export class CodexSession {
  readonly #retention = new SessionRetention();
  #child: SpawnedChild | null = null;
  #rpc: CodexRpc | null = null;
  #starting: Promise<void> | null = null;

  /** The Codex thread id: what `ctx.sessionId` stores and `thread/resume` takes. */
  #threadId: string | null = null;
  /** What `thread/start` or `thread/resume` said it runs on, for the prompt cache lifetime. */
  #served: { model: string | null; provider: string | null } = { model: null, provider: null };
  #lastStderr = '';
  #exitCode: number | null = null;
  #exited: Promise<number | null> | null = null;
  #processClosed: Promise<void> = Promise.resolve();
  #exitReport: ExitReport | null = null;
  readonly #writer: CodexWriter;
  #mcp: ReturnType<typeof sessionMcp> = null;
  readonly #idle = new IdleTimer(() => afterReport(this.exiting(), () => this.#drop()));
  /** The turn whose `turn/start` is in flight. Context updates also arrive while idle. */
  #current: CodexTurn | null = null;
  readonly #usage = new CodexUsageReports();
  #drainingUsage = false;
  /** The account's spent windows, from `account/rateLimits/updated`. */
  readonly #spentWindows = new SpentWindows();
  /** The turn this session is running, from its process start to its settle. */
  #active: CodexTurn | null = null;
  /** Armed by a stop: an agent that has not ended the turn by then loses its process. */
  #stopTimer: Timer | null = null;
  #contextSink: CodexTurn['ctx']['context'] | null = null;
  /** The context the process was opened with, for a hook that runs while no turn is. */
  #opener: SessionContext | null = null;
  readonly #turns = new SessionTurns<CodexTurn>(turn => this.#runTurn(turn), (turn, error) => {
    turn.fail(messageOf(error));
    this.#endTurn(turn, true);
  });
  /** The composer prediction asked after each completed turn (`prediction.ts`). */
  readonly #prediction = new CodexPrediction();
  /** `agentMessage` items that are asynchronous questions: drawn as cards, their text deltas dropped. */
  readonly #asyncItems = new Set<string>();
  readonly #background = new CodexBackground();
  /** Codex's skills as the thread's commands: a leading `/name` sends one as a skill item. */
  private readonly skills = new CodexSkillCommands(() => this.#rpc);
  #closing = false;
  #ended = false;
  /** This app-server has no `turn/settings/update`: an older codex, or the feature refused. */
  #liveSettingsRefused = false;
  /** The app-server's version (`codexMinor`), once it answered `initialize`. */
  #codex = 0;
  #initializing = false;
  #sqliteInitFailed = false;
  #startupStderr = '';
  /** Rolling rate-limit updates, forwarded as quota readings of this session's account. */
  readonly #rateLimits = new CodexRateLimits(() => this.#rpc, () => this.#current?.ctx ?? this.#opener);

  constructor(
    readonly key: string,
    private readonly asyncPercent: number | null,
    private warmMs: number,
    private readonly onEnded: (session: CodexSession) => void,
    previousClosed: Promise<void> = Promise.resolve(),
  ) { this.#writer = new CodexWriter(previousClosed); }

  ownsBackgroundCompaction(): boolean {
    return this.asyncPercent !== null && takesAsyncThreshold(this.#codex) && this.#served.provider === 'openai' && !this.#closing && !this.#ended && !this.#drainingUsage;
  }

  /** Reusable only while the process is up and the turn asks for the very same setup. */
  usable(key: string, warmMs: number): boolean {
    return !this.#ended && !this.#closing && !this.#drainingUsage && this.key === key && this.#retention.reusable(warmMs, this.warmMs);
  }

  setViewed(viewed: boolean): void {
    this.#retention.setViewed(viewed);
    if (this.#drainingUsage) return;
    this.#idle.clear();
    if (!viewed && !this.busy() && !this.#ended) this.#armIdle();
  }

  async prepare(ctx: SessionContext, forTurn = false): Promise<void> {
    this.#retention.prepare(forTurn);
    try { await this.#start(ctx); }
    catch (error) { this.#drop(); throw error; }
    finally { ctx.finishStartup?.(); }
  }

  /** Read-only account discovery on a ready host in the explicitly selected workspace. */
  async catalog(ctx: ProbeContext): Promise<ModelInfo[] | null> {
    if (!this.#threadId || this.#ended || this.#closing || this.#initializing || this.busy()) return null;
    return preparedModels(ctx, this.#opener, this.#rpc);
  }

  exiting(): Promise<void> | null { return this.#ended ? null : this.#exitReport?.pending ?? null; }

  busy(): boolean { return this.#turns.busy; }

  attach(turn: CodexTurn, warmMs: number): void {
    this.#retention.beginTurn();
    this.warmMs = warmMs;
    this.#idle.clear();
    this.#turns.enqueue(turn);
  }

  /** `turn/interrupt` is the only stop Codex has; `turn/completed` ends the turn. */
  stopTurn(turn: CodexTurn): void {
    if (turn.settled) return;
    // A stop that lands before `turn/start` answered is replayed the moment the
    // turn id arrives, so the order of the two never decides the outcome.
    turn.markStopped();
    // A turn still queued behind another reads the stop when its own run begins.
    if (this.#active !== turn) return;
    turn.ctx.finishStartup?.();
    if (this.#current === turn) this.#interrupt(turn);
    this.#armStopGrace(turn);
  }

  /**
   * `turn/interrupt` is a request the agent may never act on: a wedged
   * app-server, or a `turn/start` or `thread/start` that never answers. The
   * stop is the user's, so it wins after the grace: the turn ends stopped and
   * the process goes, and the next turn resumes the Codex thread on a new one.
   */
  #armStopGrace(turn: CodexTurn): void {
    if (this.#stopTimer !== null) return;
    this.#stopTimer = setTimeout(() => {
      this.#stopTimer = null;
      if (turn.decided || this.#active !== turn) return;
      turn.ctx.log('warn', `codex: the agent did not end the stopped turn within ${STOP_GRACE_MS} ms; its process is stopped`);
      turn.endStopped();
      this.#drop();
    }, STOP_GRACE_MS);
    this.#stopTimer.unref?.();
  }

  #clearStopGrace(): void {
    if (this.#stopTimer === null) return;
    clearTimeout(this.#stopTimer);
    this.#stopTimer = null;
  }

  #interrupt(turn: CodexTurn): void {
    const rpc = this.#rpc;
    const threadId = this.#threadId;
    if (rpc === null || threadId === null || turn.turnId === null) return;
    void rpc.request('turn/interrupt', { threadId, turnId: turn.turnId }, { writeKind: 'stop' }).catch(() => undefined);
  }

  async steer(turn: CodexTurn, text: string, attachments: TurnContext['attachments'] = [], onAccepted?: () => void, signal?: AbortSignal, media?: TurnContext['media']): Promise<boolean> {
    if (this.#current !== turn || turn.settled || turn.isStopped || !this.#rpc || !this.#threadId || !turn.turnId) return false;
    await this.#rpc.request('turn/steer', { threadId: this.#threadId, expectedTurnId: turn.turnId, input: [...this.skills.steer(text), ...imageInputsOf(attachments), ...mediaInputsOf(media)] }, { onAccepted, signal, writeKind: 'steer' });
    return true;
  }

  /** Effort and service tier for the requests the running turn has not sent yet; see `updateTurnSettings`. */
  async applySettings(turn: CodexTurn, change: LiveTurnSettings): Promise<LiveTurnSettings> {
    if (this.#current !== turn || turn.settled || turn.isStopped || !this.#rpc || !this.#threadId || !turn.turnId || this.#liveSettingsRefused) return {};
    try {
      const taken = await updateTurnSettings(this.#rpc, this.#threadId, turn.turnId, change);
      Object.assign(turn.ctx.thread, taken);
      return taken;
    } catch (error) {
      this.#liveSettingsRefused = true;
      turn.ctx.log('info', `codex: no effort or speed change on a running turn (${messageOf(error)}); it applies to the next turn`);
      return {};
    }
  }

  /** Archive, shutdown, an idle window, a changed setup: the process goes. */
  close(reason: string | null, ctx?: SessionContext): Promise<void> {
    if (this.#ended) return this.#writer.closed;
    if (reason !== null && ctx !== undefined) ctx.log('warn', `codex session: ${reason}`);
    if (ctx && !this.busy()) this.release();
    else this.#drop();
    return this.#writer.closed;
  }

  /** A cold turn or retired step can still be receiving its final usage report. */
  release(): void {
    if (this.#ended || this.#drainingUsage) return;
    const remaining = this.#usage.drainMs;
    if (remaining === 0 || this.#closing) return this.#drop();
    this.#drainingUsage = true;
    this.#idle.arm(remaining);
  }

  async #runTurn(turn: CodexTurn): Promise<void> {
    this.#active = turn;
    try {
      await this.#start(turn.ctx);
    } catch (error) {
      if (error instanceof ThreadLostError) turn.loseSession(error.message);
      else if (turn.isStopped) turn.endStopped();
      else turn.fail(messageOf(error));
      this.#endTurn(turn, true);
      return;
    } finally {
      turn.ctx.finishStartup?.();
    }

    const rpc = this.#rpc;
    const threadId = this.#threadId;
    if (rpc === null || threadId === null) {
      turn.fail('the codex session went away before the turn');
      this.#endTurn(turn, true);
      return;
    }

    turn.noteSession(threadId);
    const input = await this.skills.turn(turn.ctx.prompt);
    // Stopped while the process, the thread or its skills were opening: the prompt never goes out.
    if (turn.isStopped) {
      turn.endStopped();
      this.#endTurn(turn, false);
      return;
    }
    this.#current = turn;
    turn.spentWindowResetsAt = this.#spentReset(turn);
    this.#contextSink = turn.ctx.context;
    const ctx = turn.ctx;
    try {
      // The thread as it stands for this turn, not as it stood when the
      // app-server thread opened: that is what carries a changed model or
      // effort to a process that stayed up.
      const model = modelOf(ctx);
      if (ctx.turn.execution?.operation === 'compact') {
        await rpc.request('thread/compact/start', { threadId });
      } else {
        const started = await rpc.request<{ turn: CodexTurnRecord }>('turn/start', {
          threadId,
          input: [...input, ...imageInputsOf(ctx.attachments), ...mediaInputsOf(ctx.media)],
          ...(model === null ? {} : { model }),
          ...(ctx.thread.effort === null ? {} : { effort: ctx.thread.effort }),
          serviceTier: ctx.thread.speed ?? "default",
        });
        turn.turnId = started.turn.id;
        ctx.sessionAccepted?.(threadId);
        ctx.inputReady?.();
        if (turn.isStopped) this.#interrupt(turn);
        // A server that answers with a turn already finished settles it here;
        // the one that answers `inProgress` settles on `turn/completed`.
        turn.spentWindowResetsAt = this.#spentReset(turn);
        turn.finish(started.turn);
      }
    } catch (error) {
      // A child that died takes the connection with it, and its exit says more
      // than "the request failed": give it a moment to be reported.
      const code = await exitWithin(this.#exited, EXIT_GRACE_MS, this.#processClosed);
      if (turn.isStopped) turn.endStopped();
      else {
        if (code === undefined) {
          turn.spentWindowResetsAt = this.#spentReset(turn);
          turn.noteRefusal(turn.lastErrorInfo, messageOf(error));
        }
        turn.fail(code === undefined ? messageOf(error) : this.#exitSentence(code), code === undefined ? logMessageOf(error) : this.#exitSentence(code, true));
      }
      this.#current = null;
      this.#endTurn(turn, true);
      return;
    }

    await turn.finished;
    if (!this.#ended) this.#usage.finish(turn);
    this.#current = null;
    this.#prediction.ask(this.#rpc, this.#threadId, turn);
    // Only OpenAI's own endpoint has a published lifetime; Codex never sends a
    // retention option, so the default for the model applies.
    if (this.#served.provider === 'openai') turn.cacheLife = openAiCacheLife(modelOf(ctx) ?? this.#served.model);
    this.#endTurn(turn, false);
  }

  /** The reset of the spent window that blocks the turn: that of the bucket of the model it runs, every bucket's when that model is unknown. */
  #spentReset(turn: CodexTurn): number | null {
    turn.servedModel = modelOf(turn.ctx) ?? this.#served.model;
    return this.#spentWindows.latest(Date.now(), turn.servedModel);
  }

  #endTurn(turn: CodexTurn, drop: boolean): void {
    if (this.#active === turn) this.#active = null;
    this.#clearStopGrace();
    this.#turns.end();
    // A process that exited on its own reports the work it lost before it is let go; a Stop still ends it at once.
    const exiting = turn.isStopped ? null : this.exiting();
    if (exiting !== null) { this.#closing = true; afterReport(exiting, () => this.#drop()); }
    else if (drop || this.#closing) this.#drop();
    else if (turn.isStopped || this.#retention.idleMs(this.warmMs) <= 0) this.release();
    else if (!this.busy() && !this.#retention.viewed) this.#armIdle();
    turn.settle();
  }

  // -- the process ----------------------------------------------------------

  #start(ctx: SessionContext): Promise<void> {
    if (this.#starting === null) this.#starting = noteReady(ctx, 'Codex app-server', () => this.#open(ctx), () => ({ text: this.#served.model ? `, on ${this.#served.model}` : '', data: { model: this.#served.model } }), () => this.#active?.isStopped === true || this.#closing || this.#ended);
    return this.#starting;
  }

  async #open(ctx: SessionContext): Promise<void> {
    // A closing app-server still owns its rollout writer until its pipes close.
    await this.#writer.wait(this.#active?.stopped);
    if (this.#closing || this.#active?.isStopped) throw new Error('the codex startup was stopped');
    // thread/resume cannot replace dynamicTools. Replaying through the core's existing session-loss retry installs them on thread/start before any prompt.
    if (ctx.protectedExecution && ctx.sessionId !== null) throw new ThreadLostError('Protected Codex tools require thread/start; replay the captured conversation');
    noteOpening(ctx);
    const profile = profileFor(ctx.provider);
    const executable = profile === undefined ? null : resolveExecutable(profile);
    if (executable === null) {
      throw unavailable(`no ${ctx.provider.id} executable on this machine`, { providerId: ctx.provider.id });
    }

    const rpc = await this.#initialize(ctx, executable, profile?.launch?.args ?? []);
    rpc.notify('initialized', {});
    void this.#reportSkippedHooks(rpc, ctx);
    this.skills.opened(rpc, ctx);
    const policy = MODE_POLICY[ctx.thread.permissionMode];
    const model = modelOf(ctx);
    this.#mcp = sessionMcp(ctx);
    const config: Record<string, unknown> = {...await threadConfig(rpc, ctx.thread.cwd, (level, message) => ctx.log(level, message), !!ctx.protectedExecution || ctx.thread.contextMode?.mcp === false, !!ctx.protectedExecution, this.#mcp), ...conversationConfig(ctx, this.#codex, this.asyncPercent), ...protectedCodexConfig(ctx)};
    const sandbox = ctx.protectedExecution ? protectedCodexThread(ctx) : {sandbox: policy.sandbox};
    // Codex checks this at its own model/tool boundaries. Its live settings
    // RPC does not accept it; the session key reopens changed limits between turns.
    const tokens = ctx.autoCompactTokens?.() ?? null;
    if (tokens !== null) config.model_auto_compact_token_limit = tokens;
    if (ctx.sessionId !== null) {
      const resumed = await resumeThread(rpc, ctx, {
        threadId: ctx.sessionId,
        cwd: ctx.thread.cwd,
        approvalPolicy: policy.approvalPolicy,
        ...sandbox,
        ...(model === null ? {} : { model }),
        config,
        excludeTurns: true,
      });
      this.#threadId = resumed.thread.id;
      this.#served = servedOf(resumed);
      // Before any turn: Codex may send token info as soon as the thread is back.
      this.#usage.opened(ctx);
      return;
    }

    const created = await rpc.request<CodexThreadOpened>('thread/start', {
      config,
      cwd: ctx.thread.cwd,
      approvalPolicy: policy.approvalPolicy,
      ...sandbox,
      ...(model === null ? {} : { model }),
    });
    this.#threadId = created.thread.id;
    this.#served = servedOf(created);
  }

  /** Only restart a failed SQLite initialization, before any thread or prompt is sent. */
  async #initialize(ctx: SessionContext, executable: string, args: string[]): Promise<CodexRpc> {
    this.#initializing = true;
    try {
      args = await subscriptionProxyCodexArgs(args, ctx.accountEnv);
      for (let attempt = 1; ; attempt += 1) {
        if (this.#closing || this.#active?.isStopped) throw new Error('the codex startup was stopped');
        this.#exitCode = null;
        this.#lastStderr = '';
        this.#sqliteInitFailed = false;
        this.#startupStderr = '';
        const rpc = this.#spawn(ctx, executable, args);
        try {
          this.#codex = codexMinor(await rpc.request<CodexInitialized>('initialize', {
            clientInfo: { name: CLIENT_NAME, title: null, version: pkg.version },
            // Opens `turn/settings/update` and nothing else this session calls.
            capabilities: { experimentalApi: true },
          }));
          return rpc;
        } catch (error) {
          // An RPC error can arrive before the child exits and drains stderr.
          await settleWithin(SQLITE_INIT_CLOSE_MS, this.#processClosed, ...(this.#active === null ? [] : [this.#active.stopped]));
          if (this.#closing || this.#active?.isStopped || !this.#exitCode) throw error;
          if (this.#exitCode !== 1 || !this.#sqliteInitFailed || attempt >= SQLITE_INIT_ATTEMPTS) throw withLogDiagnostic(new Error(this.#exitSentence(this.#exitCode)), this.#exitSentence(this.#exitCode, true));
          const delay = SQLITE_INIT_BACKOFF_MS * attempt;
          ctx.log('warn', `codex: retrying SQLite initialization in ${delay} ms (attempt ${attempt + 1}/${SQLITE_INIT_ATTEMPTS})`);
          await settleWithin(delay, ...(this.#active === null ? [] : [this.#active.stopped]));
        }
      }
    } finally {
      this.#initializing = false;
    }
  }

  #spawn(ctx: SessionContext, executable: string, args: string[]): CodexRpc {
    ctx.protectedExecution?.check();
    args = overUserEnables(args, [...contextArgs(ctx.thread.contextMode), ...(ctx.protectedExecution ? PROTECTED_CODEX_ARGS : [])]);
    const child = ctx.spawnChild(executable, args, {
      startup: true,
      cwd: ctx.thread.cwd,
      env: ctx.thread.permissionMode === 'plan' ? readOnlyEnv({ ...process.env, ...ctx.accountEnv }) : { ...process.env, ...ctx.accountEnv },
    });
    this.#child = child;
    const rpc = new CodexRpc(child, {
      notification: (method, params) => {
        if (this.#child !== child) return;
        this.#onNotification(method, params);
      },
      request: async (method, params) => {
        if (this.#child !== child) throw new Error('the codex process was replaced');
        return this.#onRequest(ctx, method, params);
      },
      log: (level, message, context) => {
        if (this.#child !== child) return;
        ctx.log(level, message, context);
      },
      fault: (reason) => { void this.#transportFault(child, reason); },
    });
    this.#rpc = rpc;
    this.#watch(child, ctx, rpc);
    this.#opener = ctx;
    return rpc;
  }

  #watch(child: SpawnedChild, ctx: SessionContext, rpc: CodexRpc): void {
    this.#exitReport = afterProcessExit(child, () => {
      if (this.#child === child && !this.#initializing) this.#reportLoss(ctx);
    });
    // Refuse warm reuse without interrupting drainage; initialize owns SQLite retries.
    child.stdin.once('close', () => { if (this.#child === child && !this.#initializing) this.#closing = true; });
    let closed: () => void = () => undefined;
    this.#processClosed = new Promise<void>(resolve => { closed = resolve; });
    child.stderr.setEncoding('utf8');
    child.stderr.on('data', (chunk: string) => {
      if (this.#child !== child) return;
      if (this.#initializing) {
        this.#startupStderr = (this.#startupStderr + chunk).slice(-4_096);
        if (/failed to initialize sqlite state runtime/i.test(this.#startupStderr)) this.#sqliteInitFailed = true;
      }
      for (const line of chunk.split(/\r?\n/)) {
        const text = line.trim();
        if (text.length === 0) continue;
        this.#lastStderr = text.slice(0, STDERR_MAX);
        ctx.log('warn', `codex agent: ${this.#lastStderr}`, { kind: 'provider-output', event: 'provider.output' });
      }
    });
    this.#exited = new Promise<number | null>((resolve) => {
      child.once('exit', (code) => {
        if (this.#child === child) this.#exitCode = code;
        resolve(code);
        setTimeout(closed, WRITER_CLOSE_GRACE_MS).unref?.();
      });
      // `close` and not `exit`: stderr is flushed by then, so the sentence the
      // turn fails with carries the line the agent printed on its way out.
      child.once('close', () => {
        closed();
        if (this.#child !== child) return;
        const sentence = this.#exitSentence(this.#exitCode);
        rpc.fail(sentence, this.#exitSentence(this.#exitCode, true));
        this.#failCurrent(sentence, this.#exitSentence(this.#exitCode, true));
        if (!this.#closing && !this.#initializing) this.#drop();
      });
      child.once('error', (error) => {
        resolve(null);
        if (this.#child !== child) return;
        const sentence = `the codex agent did not start: ${messageOf(error)}`;
        rpc.fail(sentence);
        this.#failCurrent(sentence, logMessageOf(error));
        if (!this.#closing && !this.#initializing) this.#drop();
      });
    });
  }

  async #transportFault(child: SpawnedChild, reason: string): Promise<void> {
    // initialize owns SQLite failures and can replace this child before a late close.
    if (this.#child !== child || this.#initializing) return;
    this.#closing = true;
    this.#exitReport?.begin();
    const code = await exitWithin(this.#exited, EXIT_GRACE_MS, this.#processClosed);
    if (this.#child !== child) return;
    this.#reportLoss(this.#opener);
    this.#failCurrent(code === undefined ? reason : this.#exitSentence(code), code === undefined ? reason : this.#exitSentence(code, true));
    this.#drop();
  }

  #reportLoss(ctx: SessionContext | null): void {
    const work = this.#background.take();
    if (this.#drainingUsage || this.#current?.isStopped === true) return;
    (this.#current?.ctx ?? ctx)?.backgroundLost?.(work);
  }

  #failCurrent(reason: string, diagnostic: string): void {
    const turn = this.#current;
    if (turn?.isStopped) turn.endStopped();
    else turn?.fail(reason, diagnostic);
  }

  #exitSentence(code: number | null, diagnostic = false): string {
    return exitSentence('codex agent', code, this.#lastStderr, diagnostic);
  }

  /** Keep the writer discoverable until close or the exit grace deadline, even across replacement. */
  #drop(): void {
    if (this.#ended) return;
    this.#ended = true;
    this.#closing = true;
    this.#idle.clear();
    this.#usage.clear();
    endOnClose(this.#current, 'the codex session was closed');
    this.#mcp?.release();
    this.#rpc?.fail('the codex session was closed');
    this.#rpc = null;
    const child = this.#child;
    this.#child = null;
    releaseChild(child);
    this.#writer.release(this.#processClosed, () => this.onEnded(this));
  }

  #armIdle(): void {
    this.#idle.arm(this.#retention.idleMs(this.warmMs));
  }

  #onNotification(method: string, raw: unknown): void {
    const params = (raw ?? {}) as Record<string, unknown>;
    // Child threads may share this app-server. Their text, tools and turn endings belong to them.
    if (typeof params['threadId'] === 'string' && this.#threadId !== null && params['threadId'] !== this.#threadId) return;
    if (method === 'thread/tokenUsage/updated') return this.#reportUsage(params);
    if (method === 'hook/completed') return this.#onHook(params['run'] as CodexHookRun | undefined);
    if (method === 'skills/changed') return this.skills.changed(this.#opener);
    if (method === 'account/rateLimits/updated') {
      if (this.#spentWindows.note(params['rateLimits']) && this.#current !== null) this.#current.spentWindowResetsAt = this.#spentReset(this.#current);
      this.#rateLimits.updated(params);
      return;
    }
    if (method === 'thread/prediction/updated') return this.#prediction.updated(params);
    if (method === 'item/started' || method === 'item/completed') {
      const item = params['item'] as CodexItem | undefined;
      if (item && typeof item.id === 'string') this.#background.note(item, method === 'item/completed');
    }
    const turn = this.#current;
    if (turn === null) return;
    if (typeof params['turnId'] === 'string' && turn.turnId !== null && params['turnId'] !== turn.turnId) return;
    turn.ctx.reportProviderEvent?.();
    switch (method) {
      case 'turn/started': {
        const record = params['turn'] as CodexTurnRecord | undefined;
        if (record) {
          turn.turnId = record.id;
          if (typeof record.id === 'string' && this.#threadId !== null) turn.ctx.sessionAccepted?.(this.#threadId);
          if (turn.isStopped) this.#interrupt(turn);
        }
        break;
      }
      case 'turn/completed': {
        const record = params['turn'] as CodexTurnRecord | undefined;
        if (record !== undefined) {
          turn.spentWindowResetsAt = this.#spentReset(turn);
          turn.finish(record);
        }
        break;
      }
      case 'error':
        // `turn/completed` says whether the turn survived it: this is a line in the log, never the outcome.
        turnError(turn, params);
        break;
      default:
        this.#renderNotification(turn, method, params);
        break;
    }
  }

  /** Rendering receives only the filtered turn; lifecycle decisions stay in onNotification. */
  #renderNotification(turn: CodexTurn, method: string, params: Record<string, unknown>): void {
    switch (method) {
      case 'item/agentMessage/delta':
        if (typeof params['itemId'] === 'string' && this.#asyncItems.has(params['itemId'])) break;
        turn.writeText(textOf(params['delta']), typeof params['itemId'] === 'string' ? params['itemId'] : undefined);
        break;
      case 'item/commandExecution/outputDelta':
        if (typeof params['itemId'] === 'string') turn.appendOutput(params['itemId'], textOf(params['delta']));
        break;
      case 'turn/plan/updated': {
        const tasks = planTasksOf(params['plan']);
        if (tasks !== null) turn.ctx.tasks?.(tasks);
        break;
      }
      case 'item/reasoning/textDelta':
      case 'item/reasoning/summaryTextDelta': {
        const summary = method === 'item/reasoning/summaryTextDelta';
        if (!turn.thinkingOpen) turn.ctx.reportProgress?.('thinking');
        turn.writeThinking(textOf(params['delta']), `${textOf(params['itemId'])}:${summary ? 'summary' : 'content'}:${String(params[summary ? 'summaryIndex' : 'contentIndex'] ?? 0)}`);
        break;
      }
      case 'item/started':
      case 'item/completed': {
        const item = params['item'] as CodexItem | undefined;
        if (item !== undefined && typeof item.id === 'string') this.#renderItem(turn, item, method === 'item/completed');
        break;
      }
      default:
        // turn/started, thread/started, item/*/outputDelta, item/plan/delta,
        // the mcpServer, account, project and realtime families: the contract
        // has no part for them, so they are dropped.
        break;
    }
  }

  /** Completed items replace their own parts; asynchronous questions are drawn once per item. */
  #renderItem(turn: CodexTurn, item: CodexItem, completed: boolean): void {
    switch (item.type) {
      case 'reasoning':
        // Presence is activity even with summary=[]; encrypted content is never read.
        turn.ctx.reportProgress?.('thinking');
        return;
      case 'contextCompaction':
        if (completed) turn.part(turn.takeIndex(), { type: 'compaction', trigger: turn.ctx.turn.execution?.operation === 'compact' ? 'manual' : 'auto', ...this.#usage.compactionEnded(turn, this.#contextSink) });
        else { this.#usage.compactionStarted(turn); turn.ctx.reportProgress?.('compacting'); }
        return;
      case 'agentMessage':
        if (item.delivery === 'async') {
          if (this.#asyncItems.has(item.id)) return;
          this.#asyncItems.add(item.id);
          for (const question of item.questions ?? []) this.#askAsync(turn, question);
        } else if (completed && typeof item.text === 'string') turn.completeText(item.id, item.text);
        return;
    }
    const view = toolViewOf(item, completed);
    if (view === null) return;
    turn.upsertTool(item.id, view);
    if (completed && view.status !== 'running') turn.ctx.reportProgress?.('waiting');
  }

  /**
   * One run of the user's hooks: counted, and when it refused the prompt or
   * stopped the turn, drawn in the thread as a quiet line, since the agent
   * writes nothing else for it. A denied tool shows on its own card already.
   */
  #onHook(run: CodexHookRun | undefined): void {
    if (run === undefined) return;
    const outcome = HOOK_OUTCOMES[run.status];
    if (outcome === undefined) return;
    const turn = this.#current ?? this.#active;
    const said = (run.entries ?? [])
      .filter((entry) => entry.kind !== 'context')
      .map((entry) => entry.text.trim())
      .filter((text) => text.length > 0)
      .join('\n');
    const ctx = turn?.ctx ?? this.#opener;
    ctx?.hook?.({ event: run.eventName, name: tildePath(run.sourcePath), outcome, message: said.length === 0 ? null : said });
    if (turn === null || turn.settled) return;
    if (outcome === 'stopped' || (outcome === 'blocked' && run.eventName === 'userPromptSubmit')) {
      turn.part(turn.takeIndex(), { type: 'hook', event: run.eventName, outcome, message: said.slice(0, 500) });
    }
  }

  /**
   * Codex runs no hook the user has not reviewed in Codex, and skips one that
   * changed since, without a word in the turn. Asked once per process, so
   * Settings can say which ones and why. An older Codex without `hooks/list`
   * is one line in the log. The list ignores a thread's `config`: one without hooks does not ask.
   */
  async #reportSkippedHooks(rpc: CodexRpc, ctx: SessionContext): Promise<void> {
    if (ctx.thread.contextMode?.hooks === false || ctx.mochi) return;
    try {
      const listed = await rpc.request<CodexHooksListed>('hooks/list', { cwds: [ctx.thread.cwd] });
      for (const entry of listed.data ?? []) {
        for (const hook of entry.hooks ?? []) {
          if (hook.enabled === false || (hook.trustStatus !== 'untrusted' && hook.trustStatus !== 'modified')) continue;
          ctx.hook?.({
            event: hook.eventName,
            name: tildePath(hook.sourcePath),
            outcome: 'skipped',
            message: hook.trustStatus === 'modified'
              ? 'changed since it was reviewed, so Codex skips it until it is reviewed again in Codex'
              : 'not reviewed yet, so Codex skips it until it is reviewed in Codex',
          });
        }
      }
    } catch (error) {
      ctx.log('info', `codex: hooks/list failed: ${messageOf(error)}`);
    }
  }

  /** Usage also arrives while the session has no active turn. */
  #reportUsage(params: Record<string, unknown>): void {
    if (params['threadId'] !== this.#threadId) return;
    const use = this.#usage.update(params, this.#current);
    if (use) this.#contextSink?.(use);
  }

  async #onRequest(ctx: SessionContext, method: string, raw: unknown): Promise<unknown> {
    const params = (raw ?? {}) as Record<string, unknown>;
    if (ctx.protectedExecution) {
      ctx.protectedExecution.check();
      if (method === 'item/tool/call' && params['tool'] === PROTECTED_TOOL) {
        return protectedTool(this.#current?.ctx ?? null, params['arguments'], this.#current?.stopped ?? Promise.resolve());
      }
      if (method === 'item/tool/call' && params['tool'] === PROTECTED_COMMIT) return protectedCommit(this.#current?.ctx ?? null, params['arguments'], this.#current?.stopped ?? Promise.resolve());
      if (method === 'item/permissions/requestApproval') return {permissions: {}};
      if (method === 'item/commandExecution/requestApproval' || method === 'item/fileChange/requestApproval') return {decision: 'decline'};
      if (method === 'mcpServer/elicitation/request') return {action: 'decline'};
      if (method === 'item/tool/call') throw new Error('execution.codex.tool: only the captured protected tool is installed');
    }
    switch (method) {
      case 'item/commandExecution/requestApproval': {
        const decision = await this.#askUser(
          COMMAND_TOOL_NAME,
          { command: textOf(params['command']), cwd: params['cwd'] ?? null },
          textOf(params['reason']),
        );
        return { decision };
      }
      case 'item/fileChange/requestApproval': {
        const decision = await this.#askUser(
          FILE_CHANGE_TOOL_NAME,
          { grantRoot: params['grantRoot'] ?? null },
          textOf(params['reason']),
        );
        return { decision };
      }
      case 'item/tool/requestUserInput':
        return { answers: await this.#askQuestions(ctx, params['questions']) };
      case 'mcpServer/elicitation/request':
        return this.#answerElicitation(ctx, params);
      case 'item/permissions/requestApproval': {
        // Only asked with Codex's exec_permission_approvals or
        // request_permissions_tool features on. An empty profile grants nothing.
        const decision = await this.#askUser(
          PERMISSIONS_TOOL_NAME,
          { permissions: params['permissions'] ?? null, cwd: params['cwd'] ?? null },
          textOf(params['reason']),
        );
        return decision === 'accept' ? { permissions: params['permissions'] ?? {}, scope: 'turn' } : { permissions: {} };
      }
      case 'currentTime/read':
        return { currentTimeAt: Math.floor(Date.now() / 1000) };
      default:
        throw new Error(`boite does not implement ${method}`);
    }
  }

  /**
   * An MCP server's elicitation. Codex routes its own MCP tool-call approvals
   * through it (`_meta.codex_approval_kind: "mcp_tool_call"`), and a server
   * may ask a plain yes or no as a form with nothing required: both become the
   * permission card, accepted with empty content. A form with required fields,
   * a url, or a device verification has no card yet and is declined, which
   * Codex reports as a refused call instead of a failed request.
   */
  async #answerElicitation(ctx: SessionContext, params: Record<string, unknown>): Promise<unknown> {
    const server = textOf(params['serverName']);
    const meta = (params['_meta'] ?? {}) as Record<string, unknown>;
    const schema = params['requestedSchema'] as { required?: unknown } | undefined;
    const required = Array.isArray(schema?.required) ? schema.required.length : 0;
    const confirmation = meta['codex_approval_kind'] === 'mcp_tool_call' || (params['mode'] === 'form' && required === 0);
    if (!confirmation) {
      ctx.log('warn', `codex: declined a ${textOf(params['mode']) || 'modeless'} elicitation from MCP server ${server || '(unnamed)'}, which boite cannot show`);
      return { action: 'decline' };
    }
    const decision = await this.#askUser(
      `mcp:${server}`,
      { message: textOf(params['message']), tool_title: meta['tool_title'] ?? null, tool_params: meta['tool_params'] ?? null },
      '',
    );
    return decision === 'accept' ? { action: 'accept', content: {} } : { action: decision };
  }

  /**
   * `item/tool/requestUserInput` carries one or more questions, each with its
   * own id and, sometimes, a list of options. Each becomes one question card,
   * they are asked in order, and the answers go back keyed by the question id
   * the server sent. A stop, or a turn that ends first, cancels the rest and
   * the request is answered with what was collected: leaving it unanswered
   * would hang the agent.
   */
  async #askQuestions(ctx: SessionContext, raw: unknown): Promise<Record<string, string>> {
    const turn = this.#current;
    const answers: Record<string, string> = {};
    if (turn === null || !Array.isArray(raw)) return answers;
    for (const entry of raw as CodexQuestion[]) {
      if (turn.settled || turn.isStopped) break;
      const id = typeof entry?.id === 'string' ? entry.id : '';
      if (id.length === 0) {
        ctx.log('warn', 'codex: a question with no id was skipped');
        continue;
      }
      const options = optionsOf(entry.options);
      const answer = await this.#askOne(turn, {
        text: questionTextOf(entry),
        options,
        // A question the server marks `isOther`, or one with no options at all,
        // is the free-text case: there is nothing to pick otherwise.
        allowText: entry.isOther === true || options.length === 0,
        multiple: false,
      });
      if (answer === null) break;
      answers[id] = answerTextOf(answer, options);
    }
    return answers;
  }

  /**
   * An asynchronous question (GPT-6 Astra's `delivery: "async"`): the agent
   * goes on, so nothing waits here. The core folds the answer into the card
   * and brings it back with `turn/steer` or as the next prompt, framed as the
   * Codex TUI frames it: `> title`, a blank line, the answer.
   */
  #askAsync(turn: CodexTurn, question: { title?: string; options?: string[] | null }): void {
    const text = typeof question.title === 'string' ? question.title.trim() : '';
    if (text.length === 0) return;
    const ask: QuestionAsk = { text, options: optionsOf(question.options), allowText: true, multiple: false, async: true };
    const ticket = turn.ctx.askQuestion(ask);
    turn.part(turn.takeIndex(), { type: 'question', questionId: ticket.questionId, ...ask, answer: null });
  }

  /** One question card, drawn and then folded with what the user picked. */
  async #askOne(turn: CodexTurn, ask: QuestionAsk): Promise<QuestionAnswer | null> {
    const ticket = turn.ctx.askQuestion(ask);
    const index = turn.takeIndex();
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer: null });
    const answer = await Promise.race([ticket, turn.stopped.then(() => null)]);
    if (answer === null) return null;
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer });
    return answer;
  }

  /** The inline permission card, and the Codex decision the answer becomes. */
  async #askUser(
    toolName: string,
    input: unknown,
    reason: string,
  ): Promise<'accept' | 'decline' | 'cancel'> {
    const turn = this.#current;
    if (turn === null || turn.isStopped) return 'cancel';
    if (turn.ctx.thread.permissionMode === 'yolo') return 'accept';
    const ticket = turn.ctx.requestPermission(toolName, input, reason.length === 0 ? null : reason);
    const index = turn.takeIndex();
    turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: null });
    const answer = await Promise.race([ticket, turn.stopped.then(() => 'cancelled' as const)]);
    if (answer === 'cancelled') return 'cancel';
    turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: answer });
    // Stop denies the open card before it stops the turn: that deny is a
    // cancel, never the user's refusal.
    if (turn.isStopped) return 'cancel';
    return answer === 'allow' ? 'accept' : 'decline';
  }
}
