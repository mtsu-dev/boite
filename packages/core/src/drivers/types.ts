import type {
  Account,
  AccountId,
  AgentTotals,
  CoreLogContext,
  AgentCommand,
  Attachment,
  ImageAttachment,
  MediaInput,
  Message,
  MessageId,
  MessagePart,
  MessageRole,
  ModelInfo,
  Protocol,
  ProviderDescriptor,
  ProviderId,
  QuestionAnswer,
  QuestionOption,
  SettingCardAsk,
  AgentSettingAsk,
  DecisionAsk,
  AgentMailAccessAsk,
  RequestId,
  ThreadId,
  ThreadSummary,
  Timestamp,
  Turn,
  TurnId,
  Usage,
} from '@boite/contracts';
import type { SpawnedChild, SpawnedProcess, SpawnOptions } from '../procs.ts';
import type { McpRegistration, StdioServer } from '../mcp/lazy.ts';
import type { CapturedProcessTree } from '../platform/types.ts';

export interface PiModelsFile {
  dir: string;
  stamp: string | null;
}

export interface PiCatalog {
  models: readonly ModelInfo[];
  file: PiModelsFile;
}

/**
 * The only way a driver writes anything. It journals and emits in one call, so
 * no driver ever touches SQLite or a socket.
 */
type ToolPart = Extract<MessagePart, { type: 'tool' }>;
export type ToolPatch = Partial<Pick<ToolPart, 'name' | 'input' | 'inputText' | 'output' | 'status' | 'documents' | 'summary'>>;

export interface EmitSink {
  startMessage(role: MessageRole): MessageId;
  delta(messageId: MessageId, partIndex: number, text: string): void;
  part(messageId: MessageId, partIndex: number, part: MessagePart): void;
  /**
   * Sets fields of a tool part already written and keeps the rest as stored,
   * so a driver need not hold a finished call's input and output to label or
   * correct its card. A field given as undefined is removed. Does nothing when
   * that part is not a tool.
   */
  patchTool(messageId: MessageId, partIndex: number, fields: ToolPatch): void;
  complete(messageId: MessageId, state: Message['state']): void;
}

/**
 * The decision, plus the id of the request that carries it, so a driver can
 * draw the permission card before the user has answered. `withdraw` takes the
 * card back when the agent stopped waiting for it: the core denies it, tells
 * every client, and the ticket settles `deny`. Once answered, it does nothing.
 */
export type PermissionTicket = Promise<'allow' | 'deny'> & { readonly requestId: RequestId; withdraw(): void };

/** What a driver hands the core to draw a question card. */
export interface QuestionAsk {
  text: string;
  options: QuestionOption[];
  /** True lets the user type an answer of their own beside the options. */
  allowText: boolean;
  multiple: boolean;
  /**
   * The agent does not wait for it: the thread does not turn `waiting`, the
   * card outlives its turn, and the answer reaches the agent as a steer or as
   * the next prompt. The ticket still resolves, for a driver that cares.
   */
  async?: boolean;
  modelSwitch?: true;
  /** A settings card (`settings.request`), always asynchronous. */
  setting?: SettingCardAsk;
  /** An agent setting card (`agents.settings.request`), always asynchronous. */
  agentSetting?: AgentSettingAsk;
  /** A page the card opens (`boite ask --open`). */
  open?: { url: string };
  /** A mochi's decision card (`boite ask --decide`), always asynchronous. */
  decision?: DecisionAsk;
  /** A mochi's mailbox access card (`agents.mail.access`), always asynchronous. */
  mailAccess?: AgentMailAccessAsk;
}

/**
 * The answer, plus the id of the question that carries it, so a driver can draw
 * the card before the user has answered. It resolves to null when the turn
 * ended or was stopped before an answer landed, which is what lets a driver
 * settle its own promise instead of hanging on the protocol.
 */
export type QuestionTicket = Promise<QuestionAnswer | null> & { readonly questionId: RequestId };

/** Where a running turn stands between two model requests (`TurnContext.step`). */
export interface StepBoundary {
  /**
   * The session the driver runs on and the last complete entry of its chain,
   * with no tool in flight: where a copy forks. Null when the driver has none
   * yet; the core then starts no copy.
   */
  checkpoint: { sessionId: string; entry: string } | null;
  /** The context the next request carries: the last measured prompt plus an estimate of what was added since. */
  tokens: number;
  /** The model's window when the driver knows it. */
  window: number | null;
}

/** What the core tells a driver at a step boundary: go on in the same turn on another session. */
export interface StepDecision {
  swap: {
    /** The compacted session the thread now names. */
    sessionId: string;
    /** The first message to send on it, ending with a request to go on. */
    tail: string;
    /**
     * What came after the copy's fork as transcript entries: a driver that
     * appends them to the compacted session's transcript, as
     * `DriverCapabilities.spliceTail` does, sends `prompt` alone instead of
     * `tail` and its attachments.
     */
    splice?: { from: SpliceFrom; prompt: string };
    attachments: import('@boite/contracts').ImageAttachment[];
    /** The context the compacted session holds, when the copy reported it. */
    postTokens: number | null;
    /**
     * The copy's running totals as its compaction left them, which an agent
     * resuming the compacted session restores (`TurnContext.sessionBefore`).
     * Absent when the copy reported none.
     */
    totals?: AgentTotals;
  };
}

/**
 * A sound or a video the turn's model reads natively, beside its file line in
 * the prompt: the core stored the upload at `path` and checked it as any file.
 */
export interface MediaAttachment {
  kind: MediaInput;
  mimeType: string;
  name: string | null;
  /** The upload's copy in the data directory, for an agent that reads the input from disk. */
  path: string;
  /** The same bytes in base64, for an agent that takes the input inline. */
  data: string;
}

/** A prompt as a driver sends it: its text, its images and its native media. */
export interface PreparedPrompt {
  prompt: string;
  attachments: ImageAttachment[];
  /** Absent or empty: no native media. */
  media?: MediaAttachment[];
}

/**
 * Per media kind, the file extensions (lowercase, no dot) a protocol takes as
 * that input: the agent refuses other formats, so those stay files only.
 */
export type NativeMedia = Partial<Record<MediaInput, readonly string[]>>;

/** What a driver can do beyond the `Driver` methods it defines. */
export interface DriverCapabilities {
  /**
   * The media its protocol carries to a model: a turn gets an upload of one of
   * these kinds and extensions in `TurnContext.media` when the model's catalog
   * lists the kind (`ModelInfo.media`). Absent: every sound or video is a file only.
   */
  media?: NativeMedia;
  /**
   * The driver calls `TurnContext.step` at each step boundary and applies a
   * swap in the same turn. Without it, a background copy is taken only at a
   * pause (`threads/auto-compact.ts`).
   */
  stepSwap?: boolean;
  /** The running session owns background compaction from the start of the band. */
  ownBackgroundCompaction?(threadId: ThreadId): boolean;
  /**
   * Appends what came after `from` in the source session's own transcript to
   * session `into`'s, entries whole (`drivers/claude/splice.ts`), for a swap
   * at a pause. True when `into` holds it; false leaves the text tail to the
   * core. A swap inside a turn asks the same through `StepDecision.swap.splice`.
   */
  spliceTail?(accountEnv: Record<string, string>, cwd: string, from: SpliceFrom, into: string): boolean;
}

/** The entry of a session's transcript a background copy forked at. */
export interface SpliceFrom { sessionId: string; entry: string }

/**
 * The background compaction policy of a thread, for a driver whose agent
 * makes the copy inside its own process (pi): the `autoCompact` limit, the
 * experiment switch and the core's `BACKGROUND_COMPACT` thresholds.
 */
export interface BackgroundCompactionSetting {
  tokens: number | null;
  background: boolean;
  ratios: { startRatio: number; minTokens: number; tailTokens: number; tailShare: number; maxFailures: number; timeoutMs: number };
}

export interface LateUsageEntry<T> {
  id: TurnId;
  startedAt: Turn['startedAt'];
  tally: T;
}

/** One native process can revise any of its completed turns until it closes. */
export interface LateUsageReports<T> {
  load(nativeTurnId: string): LateUsageEntry<T> | undefined;
  save(nativeTurnId: string, entry: LateUsageEntry<T>, usage?: Usage): void;
  close(): void;
}

export interface TurnContext {
  /** Trusted roots for file-restricted native sessions, never supplied by the agent. */
  launchPaths?: { project: string | null; cliDir: string | null };
  /** Immutable additional restriction for externally supplied work, never a provider/account replacement. */
  protectedExecution?: import('./protected.ts').ProtectedDriverExecution;
  /** The turn may not run outside the plan mode it asks: a council member's read-only rests on it. */
  modeRequired?: boolean;
  thread: ThreadSummary;
  account: Account;
  provider: ProviderDescriptor;
  turn: Turn;
  prompt: string;
  /**
   * This attempt takes what the agent wrote with no turn attached (`wake`) and
   * sends no prompt; with that output gone, the turn ends. Only the first
   * attempt of a turn the agent opened by itself. A later one, or a turn the
   * core opened with a prompt of its own, sends it, also as a `background` one.
   */
  adoptsOutput?: boolean;
  /**
   * What reaches a running turn at a safe tool boundary: an authenticated agent
   * message (never a user instruction), or the user's answers to asynchronous
   * questions, for a driver with no steer.
   */
  coordination?(): string | null;
  /** One correction before the driver accepts a final answer with an unreachable screenshot. */
  outsideAnswerImage?(answer: string): boolean;
  /**
   * A step boundary: the tool results of the last model request are in, the
   * next request has not gone, and no tool runs. A driver that declares
   * `DriverCapabilities.stepSwap` calls it there and awaits it. The core may
   * start a background copy of the session from `boundary.checkpoint`, and
   * once the context reaches the `autoCompact` limit it may answer a swap:
   * the core has already moved the thread to `swap.sessionId` (a new session
   * generation) and written the compaction divider in this turn, and the
   * driver goes on in the same turn on that session, sending `swap.tail` as
   * its first message. Null: go on as before, the agent's own blocking
   * compaction handles the limit. It can wait for a copy still running, up
   * to `BACKGROUND_COMPACT.timeoutMs`.
   */
  step?(boundary: StepBoundary): Promise<StepDecision | null>;
  /**
   * The images sent with the prompt, already checked by the core (format,
   * size, count, and the provider's `capabilities.images`). Empty for most
   * turns; a driver hands each one to its agent in that protocol's shape.
   */
  attachments: ImageAttachment[];
  /**
   * How many of `attachments` the user sent with this turn's own prompt, the
   * ones admission checked against the model; the others are earlier images a
   * continuation carries, which an agent may replace for a model that reads
   * none. Undefined: all of them.
   */
  ownImages?: number;
  /**
   * The sounds and videos sent with the prompt that this turn's model reads
   * natively and the driver declared it carries (`DriverCapabilities.media`).
   * Each one is also named in the prompt as a file. Absent or empty: none.
   */
  media?: MediaAttachment[];
  /**
   * Prepares interrupted user input once ACP knows which process will receive it.
   * A freshly loaded process cannot confirm receipt, even on the same session ID.
   */
  prepareSessionPrompt?(receivedTurns?: ReadonlySet<TurnId>): Promise<PreparedPrompt>;
  /** Effort admissible for this turn's model and account before dispatch. */
  promptEffort?: {
    read(): { effort: string | null; superseded: AbortSignal };
    confirm(effort: string | null): void;
  };
  sessionId: string | null;
  /**
   * Resume `sessionId` only up to this entry of its transcript and fork the
   * rest away (`ThreadSummary.sessionResumeAt`). Set only with a `sessionId`,
   * and only for a driver that reports `TurnResult.checkpoint`; the others
   * never see a thread in that state.
   */
  resumeAt?: string | null;
  /**
   * This turn's prompt and images as a fresh session needs them: the
   * conversation so far carried in front of the request, the way the core
   * writes the first turn of a new session generation. For a driver that finds
   * out only once its agent is up that it cannot resume `sessionId`, and opens
   * a new session instead. Built on demand; it throws what the core's own
   * continuation throws (historical images for an agent that takes none).
   */
  continuation?(): PreparedPrompt | Promise<PreparedPrompt>;
  /**
   * What this agent session already used, for an agent whose running totals
   * survive a resume: the last `Turn.agentTotals` the session recorded, else
   * the sum of its finished turns. Absent or zero on a fresh session.
   */
  sessionBefore?: AgentTotals;
  /** The isolation environment of this account, empty for the provider's own login. */
  accountEnv: Record<string, string>;
  /**
   * The account's models as the core admits them: the probe, a list held while it refreshes, else the list saved
   * before a restart. pi names a model's provider from it at launch, as image admission does. Absent for other drivers.
   */
  catalog?: PiCatalog | null;
  /**
   * Boite's guide for a driver that puts it in its agent's system prompt
   * (`takesSystemGuide`); the prompt then does not carry it. Absent for the
   * other drivers, and when a context mode or the brain turns the guide off.
   */
  systemGuide?: string;
  /**
   * A mochi's own turn: its conversation, a routine pass apart, a memory pass
   * or its nightly tidy, never a thread it delegates or starts. The driver
   * leaves out what the user set up for their own sessions (instruction files,
   * hooks, skills); the account, the permission mode, the deny rules and the
   * MCP servers stay (docs/internals/mochis.md#its-brain-and-nothing-else).
   */
  mochi?: boolean;
  /**
   * `warmProcessMinutes` as it stands when this turn starts. Zero means the
   * driver drops its process with the turn; above zero it may keep it for that
   * many minutes of idleness and give the next turn of the thread the same one.
   */
  warmProcessMinutes: number;
  /**
   * What the agent's model list depends on as it stands now (`catalogIdentity`),
   * null when it cannot be read. A host kept warm records it when it starts and
   * answers discovery only under the same identity. Absent for setups that
   * keep no host.
   */
  readCatalogIdentity?: () => string | null;
  /** Claude labels each batch of tool calls, one small-model request each (`Settings.toolSummaries`). Absent means off. */
  toolSummaries?: boolean;
  /**
   * Ask the agent for its own prediction of the owner's next message after a
   * turn (`Settings.promptSuggestions`, human-driven conversations only):
   * Claude's `promptSuggestions` option at process start, Codex's
   * `thread/prediction/request`. Absent means off. Never a separate model call.
   */
  promptSuggestions?: boolean;
  /** The prediction for the turn `turnId` (Boite's id), which may arrive after the turn settled. */
  suggestion?(turnId: TurnId, text: string): void;
  /** The agent is asked to stay quiet until its answer (`Settings.shortAnswers`); Claude's own progress reminder goes off. Absent means off. */
  shortAnswers?: boolean;
  /** The owner's current independent token limit, read without a provider request. Null keeps native defaults. */
  autoCompactTokens?(): number | null;
  /** The thread's background compaction policy as it stands now, read without a provider request. */
  backgroundCompaction?(): BackgroundCompactionSetting;
  /** Live common or target summary guidance; null keeps the native prompt. */
  compactionSummary?(): string | null;
  emit: EmitSink;
  log(level: 'info' | 'warn' | 'error', message: string, context?: CoreLogContext): void;
  /**
   * Persists a diagnostic about this thread, and turn when there is one, under
   * the provider's source. It never reaches the live log or a toast: use it
   * for lifecycle detail a developer needs and the user does not.
   */
  diagnostic?(level: DiagnosticLevel, message: string, context: DiagnosticContext): void;
  /** Actual provider progress, not a timer heartbeat; the core stamps receipt time. */
  reportProgress?(phase: import('@boite/contracts').ThreadProgress['phase'], detail?: string | null): void;
  /** A provider signal that need not mean execution advanced. */
  reportProviderEvent?(): void;
  /** A revised usage total received after the driver has returned the turn result. */
  reportLateUsage?(usage: Usage): void;
  openLateUsage?<T>(): LateUsageReports<T>;
  /** The running turn can now accept native user input. Does not report model progress. */
  inputReady?(): void;
  /** The background loss notices this attempt's prompt carries, cleared when the turn settles done. */
  backgroundLossSent?(): readonly string[];
  /** Native output or acknowledgement proves the first prompt belongs to this resumable session. */
  sessionAccepted?(sessionId: string): void;
  /** A native authentication refusal invalidates the account's passive status. */
  authenticationFailed?(): void;
  /**
   * The `/name` commands the agent takes, whole, whenever the driver learns or
   * relearns them: the core keeps the list per thread and tells the clients
   * when it changed. Names are deduplicated, the first wins.
   */
  commands(list: AgentCommand[]): void;
  /** Subscription quotas observed by a host, without a probe or a paid turn. */
  quota?(reading: import('@boite/contracts').QuotaReading, observedAt: number): void;
  tasks?(list: import('@boite/contracts').AgentTask[]): void;
  /**
   * What the agent still runs in the background, whole, whenever it changed.
   * The set outlives the turn: an empty list is how a driver says it all ended.
   */
  background?(list: import('@boite/contracts').BackgroundTask[]): void;
  /** Explicit native terminal outcome, reported through the task's original context. */
  backgroundFinished?(taskId: string, state: 'completed' | 'error' | 'cancelled'): void;
  /** Named work still owed when the session process unexpectedly became unusable. */
  backgroundLost?(work: readonly string[], nativeCrons?: readonly NativeScheduledJob[]): void;
  /**
   * The agent resumed on its own after the turn ended (a background shell
   * finished and it went on). The core opens a turn for it with `text` as its
   * system message; the driver that sees that turn (`adoptsOutput`) attaches it
   * to the output already flowing instead of sending a prompt. `display` labels
   * it in the conversation instead of the background label.
   */
  wake?(text: string, display?: string): void;
  /**
   * The agent warned of something beside its work with no turn open, as the
   * Claude CLI does on exit after its last result. The core writes it as a
   * finished message of the thread's last turn: no turn starts, no agent runs.
   */
  notice?(part: Extract<import('@boite/contracts').MessagePart, { type: 'notice' }>): void;
  /**
   * The agent's CLI fired a ScheduleWakeup timer by itself (`scheduledFor`,
   * epoch ms, null when it did not say). True when the core still wants that
   * wake, which this consumes; false when it was cancelled or replaced, and the
   * driver drops the run.
   */
  loopWake?(scheduledFor: number | null): boolean;
  /**
   * The context meter: what the agent's last request carried and the model's
   * window when the agent names it. The core writes it on the thread and
   * tells the clients; a driver calls it once per turn, at the end, and may
   * call it mid-turn when the agent empties or compacts its context.
   */
  context(use: Omit<import('@boite/contracts').ContextUse, 'at'>): void;
  /**
   * One of the user's own hooks ran and the agent said so. The core counts it
   * and keeps the ones that did not pass for Settings; the thread shows only
   * what the driver draws itself (a blocked prompt, a stopped turn).
   */
  hook?(report: import('../hooks.ts').HookReport): void;
  /**
   * `filePath`: the one file the call reaches, given only for a tool the driver knows works on a single path.
   * Without it the card offers no folder and no folder grant covers the call: a command or a call naming several targets never gets one.
   */
  requestPermission(toolName: string, input: unknown, description: string | null, filePath?: string): PermissionTicket;
  /** The inline question card. One call per question, and they are asked in order. */
  askQuestion(ask: QuestionAsk): QuestionTicket;
  /**
   * The agent stopped waiting on a card by itself (pi's dialog `timeout`): the
   * card goes as if cancelled, every client is told, and the thread runs again.
   */
  withdrawQuestion?(questionId: QuestionTicket['questionId']): void;
  spawn(cmd: string, args: string[], opts?: SpawnOptions): SpawnedProcess;
  /** Same registry as `spawn`, node streams and node events, environment as given. */
  spawnChild(cmd: string, args: string[], opts?: SpawnOptions): SpawnedChild;
  /** Stops a process `spawnChild` returned and what it started; resolves once it exited. */
  stopChild?(child: SpawnedChild): Promise<void>;
  captureChildTree?(child: SpawnedChild): CapturedProcessTree | undefined;
  /** Release the launch priority once the native session has initialized. */
  finishStartup?(): void;
  /**
   * The user's stdio MCP servers for a CLI the driver starts, reached through
   * the core and started on their first call (`mcp/lazy.ts`): the entries
   * that replace them, by name, and the release to call once that CLI exited.
   * `env` is the CLI's own environment. Null when the core gives sessions the
   * servers as configured. `search` gives one entry with Boite's two search
   * tools in place of every server's catalog (`mcp/search.ts`).
   */
  lazyMcp?(env: Record<string, string | undefined>, servers: Map<string, StdioServer>, options?: { search: boolean }): McpRegistration | null;
  /** Changes when a provider session must pick up new MCP connections. */
  mcpRevision?: string | null;
  /**
   * Terminates every process this thread launched, grandchildren included,
   * through the registry that traced them. For a driver whose only stop is the
   * process itself: the agent's own tools die with it instead of outliving it.
   */
  killTree?(): void;
}

export interface NativeScheduledJob {
  prompt: string;
  recurring: boolean;
  schedule: string;
}

/** Native session setup without a prompt, a turn or a message sink. */
export type SessionContext = Pick<TurnContext,
  'thread' | 'account' | 'provider' | 'launchPaths' | 'sessionId' | 'resumeAt' | 'sessionBefore' |
  'accountEnv' | 'catalog' | 'readCatalogIdentity' | 'systemGuide' | 'mochi' | 'warmProcessMinutes' | 'toolSummaries' | 'shortAnswers' | 'promptSuggestions' | 'suggestion' | 'autoCompactTokens' | 'backgroundCompaction' | 'compactionSummary' | 'log' | 'diagnostic' | 'authenticationFailed' | 'commands' | 'context' | 'hook' |
  'background' | 'backgroundFinished' | 'backgroundLost' | 'wake' | 'notice' | 'loopWake' | 'spawnChild' | 'stopChild' | 'captureChildTree' | 'finishStartup' | 'killTree' | 'quota' | 'lazyMcp' | 'mcpRevision' | 'protectedExecution' | 'modeRequired'>;

type DiagnosticLevel = 'debug' | 'info' | 'warn' | 'error';
/** Scalars only: never a prompt, a tool input or output, a command line or a token. */
interface DiagnosticContext { event: string; durationMs?: number; data?: Record<string, string | number | boolean | null> }

export interface TurnResult {
  status: 'done' | 'stopped' | 'error';
  sessionId: string | null;
  /** The agent acknowledged cancellation at a tool boundary to accept queued input. */
  queuedInputCancelled?: true;
  /** The prompt ended after advisory cancellation without a receipt, so its input is still needed. */
  queuedInputInterrupted?: true;
  /** The prompt finished successfully after the composer asked to cancel it. */
  queuedInputCompleted?: true;
  usage: Usage | null;
  error?: string;
  /** Safe technical failure for diagnostics when error includes raw provider output. */
  diagnosticError?: string;
  /**
   * The lifetime of the prompt cache this turn left, when the driver knows it.
   * The core stamps the time, the model and the account; see `PromptCache`.
   */
  promptCache?: PromptCacheLife | null;
  /**
   * When the turn's last request of its own main loop went to the model, the
   * moment its prompt cache was last written or read. A subagent's requests
   * are not counted: they cache another prefix. Absent when the driver cannot
   * see requests; the core then counts from the turn's end (`promptCacheOf`).
   */
  cacheAt?: number;
  /**
   * The agent no longer has the native session the turn asked to resume (a
   * transcript cleaned up, deleted or never copied, an ACP `session/load`
   * refused), and the turn wrote nothing. Only that specific refusal sets it,
   * never a transport error or a crash. The core then forgets the session id,
   * starts a new session generation carrying the journal's history and runs
   * the turn again, once, unless the user stopped it: a stopped turn reports
   * `stopped` and is never run again.
   */
  sessionLost?: boolean;
  /**
   * The session this turn ended on and the id of the last entry it wrote to
   * that session's transcript, for a driver that can later resume at such an
   * entry (`Turn.checkpoint`). Absent when the driver has none.
   */
  checkpoint?: { sessionId: string; entry: string };
  /** The agent's running totals as this turn ended (`Turn.agentTotals`). Absent when the driver has none. */
  agentTotals?: AgentTotals;
  /**
   * The provider refused the turn for availability, not for a fault of the
   * request, and said so unambiguously: `capacity` when the model is at
   * capacity right now (Codex `serverOverloaded`, Claude `overloaded_error`),
   * `usage-limit` when the account's subscription window is spent, with its
   * reset when the agent reported one. The core retries or resumes on it
   * (`threads/retries.ts`); a driver that cannot tell leaves it out.
   */
  refusal?: TurnRefusal;
  /**
   * The agent gave up compacting: what every request carries (instruction
   * files, mostly) refills its compaction limit within a few turns, so a
   * resume fails the same way. The error names what to shrink.
   */
  contextFull?: true;
  /**
   * Set by the core, never a driver: the turn failed and the thread's folder
   * is gone. A resume would fail the same way.
   */
  cwdGone?: true;
}

/**
 * `model` on a usage limit: the model the agent actually served the turn, when
 * the selection left it to the agent (Codex's own model, whose resumed session
 * can keep another than its configuration names). Its bucket is the one spent,
 * and a resume runs it again. A driver that asks for its model leaves it out.
 */
export type TurnRefusal = { kind: 'capacity' } | { kind: 'usage-limit'; resetsAt: number | null; model?: string };

export type PromptCacheLife = Pick<import('@boite/contracts').PromptCache, 'ttlSeconds' | 'maxSeconds' | 'source'>;

/** The execution settings a driver may change on a turn that is already running. */
export interface LiveTurnSettings {
  effort?: string | null;
  speed?: string | null;
}

/** An unanswered live setting must release the changes queued behind it. */
export const LIVE_SETTINGS_TIMEOUT_MS = 3_000;

/** What a turn's prompt writes between Boite's own text and the request (`threads/turn-context.ts`). */
export const REQUEST_MARK = 'User request:\n';

export interface TurnHandle {
  done: Promise<TurnResult>;
  /** An internal restart can stop a native attempt while preserving a pending queued-input cancellation. */
  stop(reason?: 'restart'): void;
  /** If present, defer the live write deadline until preparation succeeds. False leaves the settings for another turn. */
  settingsReady?: Promise<boolean>;
  /**
   * Change the effort or the speed of the active native turn, for the model
   * requests it has not sent yet. Only the named fields changed. The answer
   * names the fields the agent took; an absent field stays as the turn started
   * and reaches the agent with the next turn. The signal bounds the request to
   * this turn and its deadline. Never restarts the turn.
   */
  applySettings?(change: LiveTurnSettings, signal: AbortSignal): Promise<LiveTurnSettings>;
  /** Apply permissions to the active native turn. False requests a resume with a new process. */
  setPermissionMode?(mode: ThreadSummary['permissionMode']): Promise<boolean>;
  /**
   * False means not ready, rejection means uncertain dispatch and must not be replayed.
   * A transport may call `onAccepted` at acknowledgement, before dispatching following output.
   * `media` holds what `TurnContext.media` would for this input; a driver that carries none ignores it.
   */
  steer?(message: string, attachments?: ImageAttachment[], onAccepted?: () => void, signal?: AbortSignal, media?: MediaAttachment[]): Promise<boolean>;
  /** Native user input, when system coordination uses a separate tool-boundary hook. */
  steerUser?(message: string, attachments?: ImageAttachment[], onAccepted?: () => void, signal?: AbortSignal, media?: MediaAttachment[]): Promise<boolean>;
  /** Advances when the agent streams more text or reasoning after a tool boundary. */
  readonly outputRevision?: number;
  /** Ask the agent to finish its prompt at a tool boundary, keeping its session alive. */
  cancelForQueuedInput?(attachments: Attachment[]): boolean;
}

/**
 * What a probe is given. No thread and no turn: it asks one agent process what
 * it can run, under the account's environment, and writes nothing.
 */
export interface ProbeContext {
  provider: ProviderDescriptor;
  accountId: AccountId;
  /** The isolation environment of this account, empty for the provider's own login. */
  accountEnv: Record<string, string>;
  /** The core's data directory: the probe session belongs to no project. */
  cwd: string;
  /** Core-selected composing/viewed workspace whose already prepared host may answer discovery. */
  catalogThread?: ThreadSummary;
  /**
   * The identity this read started under. A host started under another one
   * may run the program or configuration as it was before a change, so it does
   * not answer. Absent when the core could not read it.
   */
  catalogIdentity?: string;
  /** Also read this model itself: its own effort scale, or its row when the agent's list lacks a model it still runs. */
  model?: string;
  /** Refuses publication if the catalog's captured configuration changed during discovery. */
  checkCatalog?(): void;
  /** The registry that traces the probe process, under the thread `probe:<providerId>:<accountId>`. */
  spawnChild(cmd: string, args: string[], opts?: SpawnOptions): SpawnedChild;
  /** Terminates whatever that synthetic thread launched. Called on every path that does not call `letExit`. */
  killTree(): void;
  /**
   * Instead of `killTree`: the processes, their input ended, may take up to
   * `graceMs` to exit on their own before the caller stops them. An agent that
   * refreshes a rotating login token at startup must not be cut off between
   * the server's answer and its write to disk. Absent where the caller gives
   * no grace.
   */
  letExit?(graceMs: number): void;
  log(level: 'info' | 'warn' | 'error', message: string, context?: CoreLogContext): void;
}

export interface ProbeResult {
  models: ModelInfo[];
  probedAt: Timestamp;
}

/**
 * What a title is written from. No turn and no message sink: the driver asks
 * its agent for a few words and answers them, or null when it has none to
 * give, and the core falls back to the first line of the prompt.
 */
export interface TitleContext {
  /** A tool-free translation supplies its own complete prompt and expects raw JSON. */
  translateNote?: boolean;
  thread: ThreadSummary;
  /** The provider that writes the title: the thread's own, or the one Settings names. */
  provider: ProviderDescriptor;
  /** The thread's account when the provider is the thread's, else that provider's first signed-in one. */
  account: Account;
  /** The isolation environment of this account, empty for the provider's own login. */
  accountEnv: Record<string, string>;
  /** The writer account's models, as `TurnContext.catalog`. */
  catalog?: PiCatalog | null;
  /** The first prompt of the thread, its text parts only. */
  prompt: string;
  /** The first answer of the thread, its text parts only. Empty when the agent wrote no text. */
  answer: string;
  /** Initial naming runs in parallel with the first turn; later calls can resolve its subject. */
  initial?: boolean;
  /** Also request an English branch slug for an automatically named worktree. */
  nameBranch?: boolean;
  /** Images from the first user message, omitted for a writer that cannot read them. */
  attachments?: ImageAttachment[];
  /**
   * The model to write it with: the one Settings names, else the provider's
   * small default. Null only for a provider with no small model on record,
   * where the driver keeps its own choice.
   */
  model: string | null;
  /** Traced under the thread the title is for, like a turn's process. */
  spawnChild(cmd: string, args: string[], opts?: SpawnOptions): SpawnedChild;
  log(level: 'info' | 'warn' | 'error', message: string, context?: CoreLogContext): void;
}

/** Which cached probes to drop. An empty filter drops them all. */
export interface ProbeFilter {
  providerId?: ProviderId;
  accountId?: AccountId;
  /**
   * The user asked to read the catalog again: nothing about the agent or the
   * account changed. A driver drops what it cached, but a live session that is
   * still opening reads a catalog as fresh as the refresh itself.
   */
  refresh?: true;
}

/** A native fork is unpublished until the caller validates its source and writes the branch. */
export interface ForkedSession {
  sessionId: string;
  /** Close the owned process; discard also archives only the newly forked native session. */
  release(): Promise<void>;
  discard(): Promise<void>;
}

export interface Driver {
  protocol: Protocol;
  capabilities?: DriverCapabilities;
  /** Exact inclusive completed turn boundary; no prompt or source mutation. */
  forkSession?(ctx: SessionContext, checkpoint: NonNullable<TurnResult['checkpoint']>, sourceThreadId: ThreadId): Promise<ForkedSession>;
  startTurn(ctx: TurnContext): TurnHandle;
  /** A separate request that changes nothing: tool-free, or read-only tools where a session copy holds tool calls (pi). No native session or chat transcript is changed. */
  sideQuestion?(ctx: SideQuestionContext): Promise<string>;
  /** Initialize or resume a session without submitting a prompt. Unsupported protocols remain cold. */
  prepare?(ctx: SessionContext, options?: { forTurn?: boolean }): Promise<void>;
  /** Keep a viewed session resident; releasing the last viewer starts its idle grace. */
  setViewed?(threadId: ThreadId, viewed: boolean): void;
  /**
   * The thread's agent process exited on its own and its last output is still
   * being read, within a bounded grace: settles once the work it lost was
   * reported (`backgroundLost`), so the next prompt can carry that loss.
   */
  exiting?(threadId: ThreadId): Promise<void> | undefined;
  /**
   * The models the agent itself lists, for a protocol whose descriptor cannot
   * know them. Cached per provider and account; two callers at once share one
   * agent process.
   */
  probe?(ctx: ProbeContext): Promise<ProbeResult>;
  /** What the last probe read, without running one. Null when nothing was probed. */
  probedModels?(providerId: ProviderId, accountId: AccountId): ModelInfo[] | null;
  /**
   * Takes a `session/new` answer another process of this account read (the
   * sign-in's) as the account's probe, so no probe process starts for it.
   * Answers the models it now lists, or null for a driver that keeps no probes.
   */
  rememberSession?(provider: ProviderDescriptor, accountId: AccountId, created: unknown): Promise<ModelInfo[] | null>;
  /** Drop cached probes: a reload, a changed account, a removed one. */
  forgetProbes?(filter?: ProbeFilter): void;
  /**
   * A title for the thread, in the agent's own words. A driver without one
   * leaves the title to the core's cut of the prompt, and one that answers
   * null or throws gets the same fallback, with the error on the log.
   */
  title?(ctx: TitleContext): Promise<string | null>;
  /** Drop whatever this thread keeps alive between turns: a warm process, a session. */
  releaseThread?(threadId: ThreadId): void;
  /** Core shutdown: drop what every thread keeps alive between turns. */
  shutdown?(): void;
}

export interface SideQuestionContext {
  thread: ThreadSummary;
  account: Account;
  provider: ProviderDescriptor;
  /** A settled boundary matching the visible snapshot, when the driver can copy it. */
  checkpoint?: TurnResult['checkpoint'];
  accountEnv: Record<string, string>;
  /** As `TurnContext.catalog`. */
  catalog?: PiCatalog | null;
  prompt: string;
  question: string;
  signal: AbortSignal;
  spawnChild: TitleContext['spawnChild'];
  log: TitleContext['log'];
}
