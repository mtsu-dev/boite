import type { Query, SDKMessage, SpawnOptions as SdkSpawnOptions } from '@anthropic-ai/claude-agent-sdk';
import type { PermissionMode } from '@boite/contracts';
import { messageOf } from '../../errors.ts';
import type { SpawnedChild } from '../../procs.ts';
import type { LiveTurnSettings, SessionContext, TurnContext } from '../types.ts';
import { hookReport } from './hooks.ts';
import { noticePart, sessionFallbackModel } from './notices.ts';
import { authenticationFailureOf, authenticationSuspectOf, commandsOf, isApiRetry, isAuthenticationFailure, subagentOf } from './mapping.ts';
import { RunningTotals } from './totals.ts';
import { toolGate } from './permissions.ts';
import { claudeModelId, liveSetup, PROMPT_EFFORT, type LiveSetup } from './config.ts';
import { PromptQueue, type ClaudeDeps } from './query.ts';
import type { ClaudeTurn } from './turn.ts';
import { SessionRetention } from '../session-retention.ts';
import { noteClaudeMessage } from './diagnostics.ts';
import {protectedClaudeOptions} from './protected.ts';
import { openWithCompaction } from './compaction.ts';
import { cliOptions, lazyServers, type OptionsHost } from './options.ts';
import { SessionTasks } from './tasks.ts';
import { SessionCrons } from './crons.ts';
import { CliStderr } from './cli-stderr.ts';
import { START_DEADLINE_MS, StartDeadline, stopCli } from './start-deadline.ts';
import { FastMode } from './fast-mode.ts';
import { EXIT_GRACE_MS, exitSentence } from '../exit.ts';
import { cliStopper, sessionOf, StartHooks, stopResponse, STOP_GRACE_MS, unlessAnswered } from './stop.ts';

/** How long the CLI has to exit on its own once the prompt stream is over. */
const FINISH_GRACE_MS = 5_000;

/**
 * How long a session with nothing left in the background waits for the CLI to
 * go on by itself (it reads the task's notification and answers it) before the
 * usual idle or close rule applies.
 */
const LINGER_MS = 15_000;
/** What a session keeps of the output the CLI writes with no turn attached, until one is. */
const ORPHANS_MAX = 5_000;
/** The system message a turn the agent opened on its own starts with. */
const WAKE_TEXT = 'Background work finished';
/** The system message of a turn the agent's own ScheduleWakeup timer opened. */
const LOOP_WAKE_TEXT = 'Scheduled wake';

type Timer = ReturnType<typeof setTimeout>;

/** What the driver has to do for a session that ends, and for turns it hands back. */
export interface SessionHooks {
  ended(session: ClaudeSession): void;
  /** Turns this query cannot serve: they go on a session started with their own setup. */
  stranded(turns: ClaudeTurn[]): void;
}

/**
 * One `query()` and one prompt stream for a thread. With `warmProcessMinutes`
 * at zero it lives for one turn, which is what the driver did before warm
 * sessions existed; above zero it takes the next turns of the thread too, and
 * only an idle window, a stop, a changed setup or the core going down ends it.
 * Model, effort, speed and permission changes go through the SDK's live
 * setters, so the CLI takes them without losing its request headers.
 * Permission changes also reach the active turn. Configured hooks follow the
 * context mode alone, through a flag overlay; YOLO leaves them on.
 */
export class ClaudeSession {
  readonly #retention = new SessionRetention();
  readonly #abortController = new AbortController();
  #prompts = new PromptQueue();
  /** The launch policy. Changes take effect between turns, never by interrupting one. */
  #compactionTokens: number | null = null;
  #compactionModel: string | null = null;
  #threshold: number | null = null; // The native threshold the CLI confirmed (`openWithCompaction`); null when it kept its own.
  readonly #timers = new Set<Timer>();
  readonly #waiting: ClaudeTurn[] = [];
  /** The turn that ended last and its callback, which a `prompt_suggestion` answers; only the id, so the turn's context is let go. */
  #suggestFor: { turnId: TurnContext['turn']['id']; suggestion: NonNullable<TurnContext['suggestion']> } | null = null;
  /** Turns whose prompt was queued, or which adopted the CLI's own run. */
  readonly #steerable = new WeakSet<ClaudeTurn>();
  readonly #tasks = new SessionTasks();
  /** What the CLI wrote with no turn attached, replayed into the turn the core opens for it. */
  #orphans: SDKMessage[] = [];
  /** The core was asked for a turn for the orphans and has not attached one yet. */
  #woken = false;
  /**
   * A run the CLI's own ScheduleWakeup timer started that belongs to no turn,
   * up to its result: `drop`, a wake the core no longer wants, writes nothing;
   * `beside`, one that fired while another turn was attached, shows in that
   * turn without ending it.
   */
  #native: 'drop' | 'beside' | null = null;
  /** The frames of a `drop` run so far: a result that names the attached turn's prompt makes them that turn's. */
  #dropped: SDKMessage[] = [];
  /**
   * Results still owed to a run the CLI started by itself, which a user's turn
   * took over before that run finished: they close that run, not the turn.
   */
  #foreignResults = 0;
  /** No `init` yet: what the CLI writes before it is about an earlier process. */
  #beforeInit = true;
  /**
   * A resume found background tasks the previous CLI left running. The CLI
   * reports each one before its first `init`, then closes that report with one
   * empty result (`num_turns` 0) before it runs the prompt (CLI 2.1.284,
   * probed on 2026-09-30). That result is not the turn's.
   */
  #replayResult = false;
  readonly #startHooks = new StartHooks();
  #linger: Timer | null = null;
  /** The background work ended while a turn was still open: the linger starts once that turn is over. */
  #lingerOwed = false;
  readonly #crons = new SessionCrons();

  #query: Query | null = null;
  #ctx: SessionContext;
  #sessionId: string | null;
  #idle: Timer | null = null;
  #started = false;
  /** When the CLI was spawned, for the time it took to say init. */
  #spawnedAt: number | null = null;
  /** The running CLI's last stderr line, for a crash the SDK reports by exit code alone. */
  #cli: CliStderr | null = null;
  /** The CLI the SDK spawned last, the deadline for its first `init`, and whether it missed it. */
  #child: SpawnedChild | null = null;
  readonly #startDeadline = new StartDeadline();
  #startMissed = false;
  #closing = false;
  #ended = false;
  readonly #finished = Promise.withResolvers<void>();
  #loginRejected = false;
  /** An `authentication_failed` frame whose result has not said yet whether it was a 401 or a 403. */
  #authSuspect = false;
  readonly #totals: RunningTotals;
  /** What the query was last told to be: the options it opened on, plus every setter since. */
  #applied: LiveSetup | null = null;
  /** The setup setters of one turn finish before the next turn's prompt. */
  #pending: Promise<void> = Promise.resolve();
  /** An unanswered live control makes the query unsafe to retain for another turn. */
  #permissionTurn: ClaudeTurn | null = null;
  readonly #fastMode = new FastMode();
  readonly #ready: Promise<void>;
  #markReady: () => void = () => undefined;
  /** The permission callback and the tool hooks, reading the turn the CLI is on. */
  readonly #gate = toolGate({ head: () => this.#head(), ctx: () => this.#ctx });
  readonly #optionsHost: OptionsHost = {
    abortController: this.#abortController, gate: this.#gate,
    compactionSummary: () => this.#ctx.compactionSummary?.() ?? null, spawn: options => this.#spawnCli(options),
    steps: { head: () => this.#head(), interrupt: () => { void this.#interrupt(); }, threshold: () => this.#threshold },
    stop: async input => this.#closing || this.#ended ? {} : stopResponse(input,
      this.#native === null && !this.#foreignResults ? this.#head() : null, this.#crons, () => this.#clearIdle()),
  };

  #warmMs: number;
  readonly #deps: ClaudeDeps;
  readonly #hooks: SessionHooks;

  constructor(
    readonly key: string,
    warmMs: number,
    deps: ClaudeDeps,
    hooks: SessionHooks,
    ctx: SessionContext,
  ) { this.#warmMs = warmMs; this.#deps = deps; this.#hooks = hooks;
    this.#ctx = ctx;
    this.#sessionId = ctx.sessionId;
    this.#totals = new RunningTotals(ctx.sessionId === null ? null : (ctx.sessionBefore ?? null));
    this.#ready = new Promise<void>((resolve) => {
      this.#markReady = resolve;
    });
  }

  /**
   * Reusable only while the CLI is up and the turn asks for the very same
   * setup. A CLI kept for its background work is reused whatever the warm
   * setting says: starting another would kill what it runs.
   */
  usable(key: string, warmMs: number): boolean {
    return !this.#ended && !this.#closing && this.exiting() === null && this.key === key
      && (this.#retention.reusable(warmMs, this.#warmMs) || this.holding());
  }

  exiting(): Promise<void> | null {
    return !this.#ended && !this.#closing && this.#query !== null && this.#cli?.exited ? this.#finished.promise : null;
  }

  setViewed(viewed: boolean): void {
    this.#retention.setViewed(viewed);
    this.#clearIdle();
    if (!viewed) this.#afterTurns();
  }

  prepare(forTurn = false): Promise<void> {
    this.#retention.prepare(forTurn);
    if (!this.#started) {
      this.#started = true;
      this.#applied = liveSetup(this.#ctx.thread, !!this.#ctx.protectedExecution, !!this.#ctx.mochi);
      void this.#run();
    }
    return this.#ready;
  }

  /** Background work, a job the CLI scheduled, or output of its own that no turn took yet: the CLI must stay. */
  holding(): boolean {
    return this.#tasks.running || this.#crons.held || this.#woken || this.#linger !== null;
  }

  /** The CLI went on by itself and wrote something the next turn is opened for. */
  adoptable(): boolean {
    return !this.#ended && !this.#closing && this.#woken;
  }

  /** A turn is running or queued on it, so nothing may take the CLI away yet. */
  busy(): boolean {
    return this.#waiting.length > 0;
  }

  attach(turn: ClaudeTurn, warmMs: number): void {
    this.#retention.beginTurn();
    this.#warmMs = warmMs;
    this.#ctx = turn.ctx;
    this.#clearIdle();
    this.#clearLinger();
    this.#waiting.push(turn);
    if (this.#woken) {
      // The turn opened for what the CLI writes on its own takes that output
      // and sends no prompt; any other turn takes it first, without its result.
      this.#woken = false;
      const adopted = turn.ctx.turn.execution?.operation === 'background';
      const replay = this.#orphans;
      this.#orphans = [];
      for (const message of replay) {
        if (!adopted && message.type === 'result') continue;
        this.#receive(message, true);
      }
      if (adopted) {
        this.#steerable.add(turn); turn.ctx.inputReady?.();
        return;
      }
      // The CLI's own run is still going: its result is not this turn's.
      if (!replay.some(message => message.type === 'result')) this.#foreignResults += 1;
    } else {
      // Bookkeeping that no output followed was already applied as it came.
      this.#orphans = [];
      if (turn.ctx.turn.execution?.operation === 'background') {
        // Nothing to adopt: whatever woke the core is already gone.
        this.#waiting.pop();
        turn.settle();
        this.#afterTurns();
        return;
      }
    }
    if (this.#beforeInit) this.#startDeadline.arm(this.#deps.startDeadlineMs ?? START_DEADLINE_MS, reason => this.#missedStart(reason));
    if (!this.#started) {
      this.#started = true;
      // The options the query opens on are this turn's: nothing to apply yet.
      this.#applied = liveSetup(turn.ctx.thread, !!turn.ctx.protectedExecution, !!turn.ctx.mochi);
      if ((turn.ctx.autoCompactTokens?.() ?? null) === null) {
        this.#send(turn, turn.promptText(), turn.ctx.attachments);
        this.#forgetPrompt(turn);
        this.#steerable.add(turn);
        void this.#run(turn);
        return;
      }
      void this.#run(turn);
    }
    // A warm query takes a changed model, effort, speed or mode through the SDK's own
    // setters, and this turn's prompt only goes in once they landed. The chain
    // keeps the prompts in the order the turns attached.
    this.#pending = this.#pending.then(() => this.#follow(turn));
  }

  /** User follow-ups enter the active query's stream with its existing setup. */
  async steer(turn: ClaudeTurn, text: string, attachments: TurnContext['attachments'] = [], onAccepted?: () => void): Promise<boolean> {
    if (this.#head() !== turn || !this.#steerable.has(turn) || turn.settled || turn.isStopped || !this.#query || this.#closing || this.#ended) return false;
    // The CLI reads this live stream while working, without interrupting its agent loop.
    this.#send(turn, text, attachments);
    onAccepted?.();
    return true;
  }

  #send(turn: ClaudeTurn, text: string, attachments: TurnContext['attachments']): void {
    turn.promptSent(this.#prompts.push(text, attachments));
  }

  async setPermissionMode(turn: ClaudeTurn, mode: PermissionMode): Promise<boolean> {
    if (turn.ctx.protectedExecution) return false;
    await this.#ready;
    await this.#pending;
    if (this.#head() !== turn || turn.settled || turn.isStopped || !this.#query || !this.#applied || this.#closing || this.#ended) return false;
    const query = this.#query;
    const applied = this.#applied;
    const current = () => this.#head() === turn && !turn.settled && !turn.isStopped &&
      this.#query === query && this.#applied === applied && !this.#closing && !this.#ended;
    const wanted = liveSetup({ ...turn.ctx.thread, permissionMode: mode }, !!turn.ctx.protectedExecution, !!turn.ctx.mochi);
    this.#permissionTurn = turn;
    try {
      if (wanted.disableHooks !== applied.disableHooks) {
        await query.applyFlagSettings({ disableAllHooks: wanted.disableHooks ? true : null });
        if (!current()) return false;
        applied.disableHooks = wanted.disableHooks;
      }
      if (wanted.permissionMode !== applied.permissionMode) {
        await query.setPermissionMode(wanted.permissionMode);
        if (!current()) return false;
        applied.permissionMode = wanted.permissionMode;
      }
      turn.ctx.thread.permissionMode = mode;
      return true;
    } finally {
      if (this.#permissionTurn === turn) this.#permissionTurn = null;
    }
  }

  /**
   * Effort and speed for the requests the running turn has not sent yet. The
   * CLI reads its flag layer before each model request, so a new level holds
   * from the next one: probed on CLI 2.1.291, where the tool hooks of the same
   * turn reported the new effort 1.5 s after the call. `ultrathink` is a word
   * of the prompt already sent, and fast mode can only be switched off this
   * way (see `applyLive`): both are left to the next turn.
   */
  async applySettings(turn: ClaudeTurn, change: LiveTurnSettings): Promise<LiveTurnSettings> {
    await this.#ready;
    await this.#pending;
    if (this.#head() !== turn || turn.settled || turn.isStopped || !this.#query || !this.#applied || this.#closing || this.#ended) return {};
    const query = this.#query;
    const applied = this.#applied;
    const current = () => this.#head() === turn && !turn.settled && !turn.isStopped &&
      this.#query === query && this.#applied === applied && !this.#closing && !this.#ended;
    const taken: LiveTurnSettings = {};
    if ('effort' in change && change.effort !== PROMPT_EFFORT) {
      const effort = change.effort ?? null;
      const level = liveSetup({ ...turn.ctx.thread, effort }).effortLevel;
      if (level !== applied.effortLevel) {
        await query.applyFlagSettings({ effortLevel: level });
        if (!current()) return taken;
        applied.effortLevel = level;
      }
      turn.ctx.thread.effort = effort;
      taken.effort = effort;
    }
    if ('speed' in change && change.speed !== 'fast') {
      if (applied.fastMode) {
        await query.applyFlagSettings({ fastMode: false });
        if (!current()) return taken;
        applied.fastMode = false;
      }
      turn.ctx.thread.speed = change.speed ?? null;
      taken.speed = change.speed ?? null;
    }
    return taken;
  }

  /** Apply the next turn's settings before its prompt enters the warm stream. */
  async #follow(turn: ClaudeTurn): Promise<void> {
    if (turn.isStopped || this.#closing || this.#ended) return;
    // The query is built after the SDK import: a turn that arrives during it
    // would otherwise send its prompt with nothing applied.
    await this.#ready;
    if (turn.isStopped || this.#closing || this.#ended) return;
    const tokens = turn.ctx.autoCompactTokens?.() ?? null;
    if (tokens !== this.#compactionTokens || (tokens !== null && claudeModelId(turn.ctx.thread.model) !== this.#compactionModel)) {
      if (this.#head() === turn && !this.holding()) {
        this.#strand(turn, 'native compaction launch settings changed');
        return;
      }
      turn.ctx.log('warn', 'claude: native compaction settings wait for active and background work to finish; keeping the between-turn fallback');
    }
    if (!(await this.#applyLive(turn))) return;
    if (turn.isStopped || this.#closing || this.#ended) return;
    this.#send(turn, turn.promptText(), turn.ctx.attachments);
    this.#forgetPrompt(turn);
    this.#steerable.add(turn); turn.ctx.inputReady?.();
  }

  /**
   * Once a turn's prompt is in the stream, the session keeps its callbacks and
   * setup but not its prompt, images or `continuation`, which reads them: a
   * warm or viewed session would otherwise hold the last photo until the next
   * turn. The turn's own context stays whole, since a stranded turn pushes it
   * again elsewhere; `thread` stays shared with it.
   */
  #forgetPrompt(turn: ClaudeTurn): void {
    if (this.#ctx !== turn.ctx) return;
    const { prompt: _prompt, attachments: _attachments, continuation: _continuation, ...kept } = turn.ctx;
    this.#ctx = kept;
  }

  /**
   * The thread's model, effort, speed and permission mode on a query already
   * up. Each goes out only when it moved, through the setter that changes
   * it in place, so nothing is sent on a turn that changed nothing. False means
   * the turn is no longer this session's.
   */
  async #applyLive(turn: ClaudeTurn): Promise<boolean> {
    const query = this.#query;
    const applied = this.#applied;
    if (query === null || applied === null) return true;
    const wanted = liveSetup(turn.ctx.thread, !!turn.ctx.protectedExecution, !!turn.ctx.mochi);
    const live = { ...applied };
    try {
      const modelChanged = wanted.model !== live.model;
      if (modelChanged) {
        // `undefined` is the SDK's "back to the default model".
        await query.setModel(wanted.model ?? undefined);
        live.model = wanted.model;
      }
      if (wanted.effortLevel !== live.effortLevel) {
        // Null clears the level from the flag layer: the model's own default,
        // which is what a thread with no effort and `ultrathink` both want.
        await query.applyFlagSettings({ effortLevel: wanted.effortLevel });
        live.effortLevel = wanted.effortLevel;
      }
      if (wanted.fastMode !== live.fastMode || (modelChanged && wanted.fastMode)) {
        await this.#fastMode.apply(query, wanted.fastMode);
        live.fastMode = wanted.fastMode;
      }
      if (wanted.permissionMode !== live.permissionMode) {
        await query.setPermissionMode(wanted.permissionMode);
        live.permissionMode = wanted.permissionMode;
      }
      if (wanted.disableHooks !== live.disableHooks) {
        await query.applyFlagSettings({ disableAllHooks: wanted.disableHooks ? true : null });
        live.disableHooks = wanted.disableHooks;
      }
    } catch (error) {
      this.#applied = live;
      this.#strand(turn, messageOf(error));
      return false;
    }
    this.#applied = live;
    return true;
  }

  /**
   * A setter the CLI refused. That query keeps the setup it opened on, so it
   * cannot serve this turn: it ends, and the driver puts this turn and
   * everything queued behind it on a query started with the new setup, which is
   * what a changed model did before the setters existed. One warning, never a
   * failed turn.
   */
  #strand(turn: ClaudeTurn, reason: string): void {
    const at = this.#waiting.indexOf(turn);
    const moved = at < 0 ? [turn] : this.#waiting.splice(at);
    turn.ctx.log('warn', `claude: the warm session refused the new setup (${reason}); starting a new one`);
    this.close(null);
    this.#hooks.stranded(moved);
  }

  stopTurn(turn: ClaudeTurn): void {
    if (turn.settled) return;
    turn.markStopped();
    const index = this.#waiting.indexOf(turn);
    if (index < 0) {
      turn.settle();
      return;
    }
    // A turn the CLI has not reached yet leaves the queue on its own; the running
    // one is interrupted, and a stopped turn always ends the session with it.
    if (index > 0) {
      this.#waiting.splice(index, 1);
      turn.settle();
      return;
    }
    // No prompt ran yet: a CLI not opened or still checking its threshold has none, one in SessionStart hooks holds the interrupt.
    if (this.#query === null || this.#startHooks.running) return this.close(null, 0);
    const answer = this.#interrupt();
    this.close(null, STOP_GRACE_MS);
    if (answer !== null) unlessAnswered(answer, (ms, run) => this.#arm(ms, run), this.#stopCli);
  }

  /** Ends the CLI's current run where it is, settling once it answered. A stop then closes the session; a swap hands the turn over. */
  #interrupt(): Promise<void> | null {
    return this.#query?.interrupt().then(() => undefined, () => undefined) ?? null;
  }

  #stopCli = cliStopper(this.#abortController, () => this.#query, () => stopCli(this.#child, this.#ctx.stopChild));

  /**
   * The core swapped in a session compacted in the background at a step
   * boundary (`step.ts`), and the CLI ended its run before the next request:
   * the turn is not over. This CLI holds the old session, so it ends, and the
   * turn, with any queued behind it, goes on a CLI that resumes the copy with
   * the tail as its first message (`ClaudeTurn.takeSwap`).
   */
  #handOver(turn: ClaudeTurn): void {
    const moved = this.#waiting.splice(0);
    turn.takeSwap();
    turn.ctx.log('info', 'claude: the turn goes on with the session compacted in the background');
    this.close(null);
    this.#hooks.stranded(moved);
  }

  /** Archive, shutdown, a changed setup: end the CLI and settle whatever is left. */
  close(reason: string | null, graceMs = FINISH_GRACE_MS): void {
    if (this.#closing || this.#ended) return;
    this.#closing = true;
    this.#clearIdle();
    if (reason !== null) this.#ctx.log('warn', `claude session: ${reason}`);
    this.#prompts.end();
    if (!this.#started) {
      this.#finish(null);
      return;
    }
    this.#arm(graceMs, this.#stopCli);
  }

  // -- the query ------------------------------------------------------------

  async #run(first?: ClaudeTurn): Promise<void> {
    const lazy = lazyServers(this.#ctx);
    try {
      const options = cliOptions(this.#ctx, this.#optionsHost, lazy?.entries ?? null);
      if (this.#ctx.protectedExecution) {
        this.#ctx.protectedExecution.check();
        const protectedOptions = await protectedClaudeOptions(() => this.#head(), this.#ctx.protectedExecution.toolsAllowed !== false);
        Object.assign(options, protectedOptions, {settings: {...options.settings as object, ...protectedOptions.settings as object}});
      }
      this.#compactionTokens = this.#ctx.autoCompactTokens?.() ?? null;
      this.#compactionModel = claudeModelId(this.#ctx.thread.model);
      const queryFn = await this.#deps.loadQuery();
      // Loading the SDK is the first await of the session, so a stop can land here.
      if (!first?.isStopped && !this.#closing) {
        // This frame lives as long as the CLI: holding the first turn here would
        // keep its tool outputs and images for the whole warm session.
        first = undefined;
        const opened = await openWithCompaction(queryFn, options, this.#compactionTokens,
          () => this.#closing || this.#abortController.signal.aborted,
          reason => this.#ctx.log('warn', reason), this.#prompts);
        if (opened === null) { this.#finish(null); return; }
        ({ query: this.#query, prompts: this.#prompts, threshold: this.#threshold } = opened);
        // The next turn's setters have something to talk to from here on.
        this.#markReady(); this.#head()?.ctx.inputReady?.();
        // Not awaited: an older CLI that has no answer for this is one warning,
        // never a reason to hold up the turn's own messages.
        void this.#query
          .supportedCommands()
          .then((commands) => this.#ctx.commands(commandsOf(commands)))
          .catch((error) => this.#ctx.log('warn', `claude: supportedCommands failed: ${messageOf(error)}`));
        for await (const message of this.#query) this.#receive(message);
      }
      this.#finish(null);
    } catch (error) {
      this.#finish(await this.#cli?.explain(messageOf(error)) ?? messageOf(error));
    } finally {
      // The CLI is gone: the servers it started through the core go too.
      lazy?.release();
    }
  }

  /** `replayed` is an adopted message handed to the turn that opened for it: already diagnosed when it came. */
  #receive(message: SDKMessage, replayed = false): void {
    // A CLI that missed its start is being stopped: nothing it still writes may settle the turn before it exited.
    if (this.#startMissed) return;
    if (message.type === 'prompt_suggestion') { this.#suggest(message); return; }
    if (this.#handleAuthentication(message)) return;
    const sessionId = sessionOf(message, this.#beforeInit);
    if (sessionId !== null) this.#sessionId = sessionId;
    if (message.type === 'system') this.#noteTasks(message); else if (!replayed) this.#crons.noted(message);
    if (this.#loopLifecycle(message)) return;
    if (this.#native === 'drop') this.#receiveDroppedRun(message);
    else this.#deliver(message, replayed);
  }

  #handleAuthentication(message: SDKMessage): boolean {
    if (authenticationSuspectOf(message)) this.#authSuspect = true;
    const failure = authenticationFailureOf(message, this.#authSuspect);
    if (message.type === 'result' && subagentOf(message) === null) this.#authSuspect = false;
    if (failure === null) return false;
    this.#loginRejected = true;
    const turn = this.#head();
    (turn?.ctx ?? this.#ctx).authenticationFailed?.();
    if (turn !== null) return false;
    this.#finish(failure);
    return true;
  }

  #receiveDroppedRun(message: SDKMessage): void {
    if (message.type !== 'result') {
      if (message.type !== 'stream_event' && this.#dropped.length < ORPHANS_MAX) this.#dropped.push(message);
      return;
    }
    const run = this.#dropped.splice(0);
    this.#native = null;
    const head = this.#head();
    // A result that names the attached prompt makes the buffered run part of that turn.
    if (head?.answersPrompt(message)) {
      for (const frame of [...run, message]) this.#deliver(frame, false);
      return;
    }
    this.#totals.counted(message);
    if (head === null) this.#afterTurns();
  }

  /** What `#receive` does with a frame that belongs to a turn, or opens one. */
  #deliver(message: SDKMessage, replayed: boolean): void {
    const turn = this.#head();
    // The error result for a local interrupt is expected.
    const interrupted = message.type === 'result' && (this.#closing || turn?.isStopped || turn?.swapping);
    if (!replayed && !interrupted) noteClaudeMessage(turn?.ctx ?? this.#ctx, message, this.#spawnedAt);
    if (message.type === 'system') this.#noteSystem(message);
    if (this.#replayed(message)) return;
    if (turn === null) {
      // A notice such as `session_writes_lost`, written as the CLI exits after its last result, opens no turn.
      const notice = noticePart(message);
      if (notice !== null) this.#ctx.notice?.(notice); else this.#adopt(message);
      return;
    }
    if (this.#sessionId !== null) turn.noteSession(this.#sessionId);
    if (message.type === 'result' && this.#ownResult(turn, message)) return;
    // The turn is told what earlier turns account for before it reads the result.
    if (message.type === 'result') turn.noteCostBefore(...this.#totals.before(message));
    if (!replayed && this.#native === null && this.#foreignResults === 0 && this.#sessionId !== null
      && message.type === 'assistant' && !message.error && subagentOf(message) === null) turn.ctx.sessionAccepted?.(this.#sessionId);
    turn.handle(message);
    if (message.type === 'result') this.#settleResult(turn, message);
  }

  #noteSystem(message: Extract<SDKMessage, { type: 'system' }>): void {
    this.#startDeadline.note(message);
    if (message.subtype === 'init') {
      this.#spawnedAt = null;
      this.#totals.started(message.claude_code_version);
      this.#fastMode.note(message.fast_mode_state);
    }
    if (message.subtype === 'init' || message.subtype === 'status') this.#noteMode(message.permissionMode);
    // A refusal swapped the session to another model: the next turn's `applyLive` asks for the thread's own again.
    const fellBack = sessionFallbackModel(message);
    if (fellBack !== null && this.#applied !== null) this.#applied.model = fellBack;
    if (this.#startHooks.note(message) && this.#closing) void this.#stopCli();
    if (message.subtype === 'hook_response') (this.#head()?.ctx ?? this.#ctx).hook?.(hookReport(message));
  }

  /** A wake's result counts toward the session total without settling the reader's prompt. */
  #ownResult(turn: ClaudeTurn, message: Extract<SDKMessage, { type: 'result' }>): boolean {
    if (this.#native === 'beside') {
      this.#native = null;
      if (!turn.answersPrompt(message)) {
        this.#totals.counted(message);
        return true;
      }
    }
    if (this.#foreignResults === 0) return false;
    if (turn.answersPrompt(message)) {
      this.#foreignResults = 0;
      return false;
    }
    this.#foreignResults -= 1;
    this.#totals.counted(message);
    return true;
  }

  #settleResult(turn: ClaudeTurn, message: Extract<SDKMessage, { type: 'result' }>): void {
    this.#totals.counted(message);
    if (turn.swapping && !turn.isStopped && !this.#closing) { this.#handOver(turn); return; }
    if (!this.#closing && !this.#loginRejected && turn.waitsForPromptResult(message)) return;
    if (turn.sessionLost || this.#loginRejected) this.close(null);
    this.#endTurn(turn);
  }

  /**
   * The permission mode the CLI says it runs in. Claude can switch it by
   * itself: EnterPlanMode puts it in plan, and an ExitPlanMode the user
   * refused leaves it there. Recording it makes the next turn's `applyLive`
   * see the drift and put the thread's own mode back, instead of sending
   * nothing because the thread's setting did not move.
   */
  #noteMode(mode: string | undefined): void {
    if (typeof mode !== 'string' || mode.length === 0 || this.#applied === null) return;
    this.#applied.permissionMode = mode as LiveSetup['permissionMode'];
  }

  /** True for the empty result that closes a resume's report of dead background tasks. */
  #replayed(message: SDKMessage): boolean {
    if (message.type === 'system' && message.subtype === 'init') this.#beforeInit = false;
    if (message.type === 'system' && message.subtype === 'task_notification' && this.#beforeInit) this.#replayResult = true;
    if (message.type !== 'result' || !this.#replayResult) return false;
    this.#replayResult = false;
    return message.num_turns === 0;
  }

  #endTurn(turn: ClaudeTurn): void {
    // Retire this transport instead of waiting indefinitely for its control reply.
    if (this.#permissionTurn === turn) this.close(null, STOP_GRACE_MS);
    this.#waiting.shift();
    const suggestion = turn.ctx.promptSuggestions === true ? turn.ctx.suggestion : undefined;
    this.#suggestFor = suggestion === undefined ? null : { turnId: turn.ctx.turn.id, suggestion };
    turn.settle();
    this.#afterTurns();
  }

  /**
   * The CLI's prediction of the next message (`promptSuggestions`) arrives
   * after the result of the turn it follows: it belongs to the last turn
   * that ended, once. The core decides whether it still applies.
   */
  #suggest(message: Extract<SDKMessage, { type: 'prompt_suggestion' }>): void {
    const expected = this.#suggestFor;
    this.#suggestFor = null;
    if (expected === null || typeof message.suggestion !== 'string') return;
    expected.suggestion(expected.turnId, message.suggestion);
  }

  /** Nothing attached any more: keep the CLI for its background work and its scheduled jobs, else the warm rule. */
  #afterTurns(): void {
    if (this.#closing || this.#ended || this.#cli?.exited || this.#waiting.length > 0) return;
    if (this.#tasks.running || this.#crons.held || this.#woken) return;
    if (this.#lingerOwed) { this.#startLinger(); return; }
    if (this.#retention.viewed) return;
    if (this.#retention.idleMs(this.#warmMs) > 0) this.#armIdle();
    else this.close(null);
  }

  /** The background set changed: tell the thread, and once it empties, give the CLI its moment to answer. */
  #noteTasks(message: Extract<SDKMessage, { type: 'system' }>): void {
    if (this.#ended || this.#closing) return;
    const had = this.#tasks.running;
    const next = this.#tasks.noted(message, this.#ctx);
    if (next === null) return;
    this.#ctx.background?.(next);
    if (!had || next.length > 0) return;
    // Ended in the same second as the turn: the CLI answers the notification once the turn's result is out.
    if (this.#waiting.length > 0) this.#lingerOwed = true;
    else this.#startLinger();
  }

  /** The CLI usually answers a task's notification by itself within a second; the linger gives it that moment before the warm rule applies. */
  #startLinger(): void {
    this.#clearLinger();
    this.#linger = setTimeout(() => {
      this.#linger = null;
      this.#afterTurns();
    }, LINGER_MS);
    this.#linger.unref?.();
  }

  /**
   * Output with no turn attached: the CLI went on by itself once background
   * work it started finished. It is kept, and the core is asked, once, for a
   * turn to hold it. Only real output asks: bookkeeping alone opens nothing.
   */
  #adopt(message: SDKMessage): void {
    if (this.#closing || this.#ended) return;
    // A background subagent still talking after the turn is not the CLI going
    // on by itself: no turn opens for it, and the turn that comes drops it.
    if (subagentOf(message) !== null) return;
    // The result closes the adopted turn: it is kept beyond the cap.
    if (this.#orphans.length >= ORPHANS_MAX && message.type !== 'result') return;
    this.#orphans.push(message);
    // Bookkeeping before any output (a task list, a notification) is kept for
    // the turn that may come, but holds nothing: the linger and the warm rule
    // still close the CLI if no output follows.
    // A retried API call is the CLI's own run already under way, before any
    // output: an unavailable or rate-limited model retries for minutes, and the
    // idle window must not end the CLI in the middle and lose the wake.
    if (!this.#woken && message.type !== 'assistant' && message.type !== 'stream_event' && !isApiRetry(message)) return;
    this.#clearIdle();
    this.#clearLinger();
    if (this.#woken) return;
    this.#woken = true;
    this.#ctx.wake?.(WAKE_TEXT);
  }

  /**
   * `command_lifecycle` frames (not in the SDK's types, CLI 2.1.318): a warm
   * CLI fires the ScheduleWakeup timer it armed by itself, with `started` and
   * `wakeup_source: loop_wakeup`, then runs the wake's prompt as its own run up
   * to its result. The core keeps that wake too (`threads/scheduled-wakes.ts`):
   * the CLI's fire consumes it and the turn opens at once, before the first API
   * request, so no idle window ends the CLI in between. A wake cancelled,
   * replaced or paused since is interrupted and dropped. True for a lifecycle
   * frame, which carries no output.
   */
  #loopLifecycle(message: SDKMessage): boolean {
    const frame = message as { type: string; state?: unknown; wakeup_source?: unknown; scheduled_for?: unknown };
    if (frame.type !== 'command_lifecycle') return false;
    if (frame.state !== 'started' || frame.wakeup_source !== 'loop_wakeup' || this.#closing || this.#ended) return true;
    const head = this.#head();
    const wanted = (head?.ctx ?? this.#ctx).loopWake?.(typeof frame.scheduled_for === 'number' ? frame.scheduled_for : null) ?? true;
    // The task-answer linger stays: the CLI still owes that answer after this run.
    this.#clearIdle();
    if (head === null && wanted) {
      if (!this.#woken) { this.#woken = true; this.#ctx.wake?.(LOOP_WAKE_TEXT, LOOP_WAKE_TEXT); }
      return true;
    }
    this.#native = wanted ? 'beside' : 'drop';
    // An interrupt beside another turn could take that turn's prompt with it.
    if (head === null) void this.#query?.interrupt().catch(() => undefined);
    return true;
  }

  #clearLinger(): void {
    this.#lingerOwed = false;
    if (this.#linger === null) return;
    clearTimeout(this.#linger);
    this.#linger = null;
  }

  /** No `init` in time: once the CLI exited, never before, the turn settles lost with its session (`ClaudeTurn.loseSession`). */
  #missedStart(reason: string): void {
    if (!this.#beforeInit || this.#closing || this.#ended) return;
    this.#head()?.loseSession(reason);
    this.#startMissed = true;
    this.close(null, 0);
    void this.#stopCli().finally(() => this.#finish(reason, true));
  }

  /** The loop is over: the CLI is gone, so nothing of this session survives. */
  #finish(reason: string | null, cliStopped = false): void {
    if (this.#ended || (this.#startMissed && !cliStopped)) return;
    this.#startDeadline.clear();
    // A CLI gone between its `authentication_failed` frame and the result that
    // would have named the status: the label is all there is to go on.
    if ((reason !== null && isAuthenticationFailure(reason)) || this.#authSuspect) (this.#head()?.ctx ?? this.#ctx).authenticationFailed?.();
    this.#authSuspect = false;
    this.#ended = true;
    // Nothing waits on a query that will never open.
    this.#markReady();
    this.#clearIdle();
    this.#clearLinger();
    this.#orphans = [];
    this.#woken = false;
    this.#native = null;
    this.#dropped = [];
    this.#foreignResults = 0;
    this.#replayResult = false;
    // The CLI no longer tracks what it ran in the background. The command itself
    // can outlive it (Windows kills no tree): the registry's orphan sweep, which
    // the core schedules when it releases the thread, stops that.
    if (!this.#closing) this.#ctx.backgroundLost?.(this.#tasks.lost(), this.#crons.lost);
    this.#finished.resolve();
    if (this.#tasks.clear()) this.#ctx.background?.([]);
    for (const timer of this.#timers) clearTimeout(timer);
    this.#timers.clear();
    try {
      this.#query?.close();
    } catch {
      // the query is already closed
    }
    const left = this.#waiting.splice(0, this.#waiting.length);
    for (const turn of left) {
      if (reason !== null && !turn.isStopped) turn.fail(reason);
      turn.settle();
    }
    // Between turns nobody is listening, so the reason goes to the core log.
    // A CLI Boite asked to end (a stop, an idle or archived session) may exit
    // on the error result it wrote for the interrupt, which the SDK then
    // reports as the exit's cause: that is the end Boite asked for.
    if (reason !== null && left.length === 0) {
      this.#ctx.log(this.#closing ? 'info' : 'error', `the warm claude session ended: ${reason}`);
    }
    this.#hooks.ended(this);
  }

  #head(): ClaudeTurn | null {
    return this.#waiting[0] ?? null;
  }

  #armIdle(): void {
    this.#idle = setTimeout(() => {
      this.#idle = null;
      this.close(null);
    }, this.#retention.idleMs(this.#warmMs));
    this.#idle.unref?.();
  }

  #clearIdle(): void {
    if (this.#idle === null) return;
    clearTimeout(this.#idle);
    this.#idle = null;
  }

  #arm(ms: number, run: () => void): void {
    const timer = setTimeout(() => {
      this.#timers.delete(timer);
      run();
    }, ms);
    timer.unref?.();
    this.#timers.add(timer);
  }

  #spawnCli(options: SdkSpawnOptions): SpawnedChild {
    this.#spawnedAt = Date.now();
    const child = this.#ctx.spawnChild(options.command, options.args, {
      cwd: options.cwd,
      env: options.env,
    });
    this.#child = child;
    // The SDK reads stderr only for the process it spawns itself, so with a
    // custom spawner nothing drains that pipe unless we do it here.
    const stderr = this.#cli = new CliStderr(child, text => this.#ctx.log('warn', `claude cli: ${text}`, { kind: 'provider-output', event: 'provider.output' }));
    child.once('exit', (code) => {
      // Startup can close and replace a compaction probe before choosing the query.
      if (this.#child !== child || this.#query === null || this.#closing || this.#ended) return;
      this.#clearIdle();
      // The SDK normally finishes after reading its last messages. Bound the wait
      // if an inherited pipe keeps that stream open after the process has gone.
      this.#arm(EXIT_GRACE_MS, () => {
        if (this.#child === child) this.#finish(stderr.diagnostic(exitSentence('Claude Code process', code, '')));
      });
    });
    return child;
  }
}
