import { fakeAgentModels } from './agent-model';
import { secureId } from '../secure-id';
import { FakeComposerState } from './composer';
import { FakeImagePreviews } from './image-preview';
import { FakeAttachmentUrls } from './attachment-urls';
import type { FakeArchiveState, MergedPrFixture } from './merged-pr-archive';
/** The state one fake core keeps, and the plumbing every domain module shares. */
import { observeProgress } from './progress';
import { observeSuggestion } from './prompt-suggestions';
import type { FakeRoster } from './group';
import { cancelSecretCards, sentPaste, type FakeSecretCard, type FakeSecretTransit, type FakePaste } from './secrets';
import {
  type ClientLink,
  type ClientPreferences,
  type ExperimentId,
  type QuotaAlerts,
  ChangeLog,
  defaultSettings,
  PROTOCOL_VERSION,
  normalizeCoreLogText,
  normalizeCoreLogOutput,
  normalizeLogData,
  RpcErrorCode,
  processAgentCommand,
  type Attachment,
  type Account,
  type ArtifactContent,
  type BackgroundTask,
  type AgentLetter,
  type BrainStatus,
  type CoordinationConfig,
  type CoordinationPeer,
  type CoreInfo,
  type CoreLogRecord,
  type DelegationConfig,
  type DelegationWorktree,
  type HarnessUpdate,
  type HooksStatus,
  type ImportableSession,
  type Keybindings,
  type ModelInfo,
  type MemoryState,
  type PairedSession,
  type PermissionRequest,
  type Principal,
  type ProcessRecord,
  type Project,
  type ProjectCategory,
  type ProviderInstallState,
  type ProviderSummary,
  type QuestionAnswer,
  type QuestionRequest,
  type ResumeSelectionReceipt,
  type RpcEventName,
  type RpcEvents,
  type RpcMethodName,
  type RpcParams,
  type RpcResult,
  type SchedulerState,
  type Settings,
  type ServerUpdateStatus,
  type DesktopUpdateStatus,
  type SpeechConfig,
  type SpeechStatus,
  type PolicyState,
  type TelemetryState,
  type Thread,
  type ThreadId,
  type ThreadSummary,
  type Todo,
  type FirewallStatus,
  type Turn,
  type Usage,
} from '@boite/contracts';
import { SPEECH_DEFAULT_MODEL, effectiveExperiments, holdExperimentalSettings } from '@boite/contracts';
import { CLOSED_AGENT_DEFAULTS, OPEN_AGENT_DEFAULTS } from '@boite/contracts';

/** `?agents=closed`: the two agent settings and contacts as a new install holds them. */
function closedAgents(): boolean {
  return typeof location !== 'undefined' && new URLSearchParams(location.search).get('agents') === 'closed';
}
import { RpcFailure } from '../client';
import { FakeAgents } from '../fake-agents';
import { BUILTIN_NEVER_ARCHIVED } from './builtin-bots';
import { assertFakeContacts } from './contacts';
import { checkEffort, checkModel, defaultModel, mochiWorksIn } from './checks';
import { fakeFirewall, fakeFirewallKind, fakeLan, type FakeFirewall } from './lan';
import { modelsOf } from './provider-catalog';
import { settleAgentSettings } from './agent-settings';
import type { FakeFinishedTurn } from '../fake-usage';
import type { FakeGmailConnector } from './mcp';
import { activityMethods, finishActivityTurn } from './activity';
import { FakeBus } from './bus';
import { FAKE_TREE } from './files';
import { seedHooks } from './hooks';
import { delegationProject } from './delegation-project';
import { delegationConfig, watchSubagentParents, workflowAnswer, workflowAgain, workflowChild } from './delegation';
import { FakePlugins } from './plugins';
import { initialHarnessUpdates } from './provider-installs';
import { hidesThread } from './private-threads';
import { DATA_DIR, T0, toSummary } from './shared';
import { fakeSpeechModels } from './speech';
import { createAgentSession, threadMethods } from './threads';
import { startTurn, stopTurn } from './turns';
import { FakeWorkflows } from './workflows';
import { initialDesktopUpdate, initialServerUpdate } from './server-update';
import { observeLog } from './logs';
import type { FakeDesignRecord } from './design';
import { applyPolicy, lockedSettingsOf, policyFixture } from './policy';
import type { FakeWorktree } from './worktrees';
import { workflowThere, type DelegationRow } from './delegation-machine';
import { fakeCore } from './coordination';
import { fakeMember } from './requests';

/**
 * One handler per contract method; plugins, agents and workflows answer from
 * their own classes. `resident.*` is called only by a persistent agent's own
 * `boite` command, never by the UI: the fake core answers it as unknown.
 */
export type FakeMethods = { [M in Exclude<RpcMethodName, `plugins.${string}` | `agents.${string}` | `workflows.${string}` | `resident.${string}`>]: (params: RpcParams<M>) => Promise<RpcResult<M>> };

export interface FakeClientOptions {
  /**
   * The version its core says in the hello. A plain one (`2.0.0`) is a Release,
   * where no experiment runs; unset is a source build, `2.0.0-beta.1`.
   * `?fake=1&version=2.0.0` names one.
   */
  version?: string;
  /** Explicit peer clients share one core's composer records and attachment assets. */
  composerState?: FakeComposerState;
  /** Milliseconds between two streamed chunks. Tests pass 0. */
  delayMs?: number;
  /** Exhausted quotas with banked resets and credits for visual checks. */
  quotaExtras?: boolean;
  quotaLimit?: 'out' | 'low' | null;
  /** Simulate Windows refusing global instruction symlinks. */
  brainLinkPermission?: boolean;
  /**
   * Characters per streamed delta, like the echo driver's 16, so a per-delta
   * cost shows. Unset streams an answer in five deltas; `?fake=1&stream=tokens` sets 16.
   */
  chunkSize?: number;
  /** Seeds one thread of 400 messages, what `?fake=1&long=1` opens the list on. */
  long?: boolean;
  /** Seeds this many more threads of 400 messages, `t-long-1` and on: what `?fake=1&long=1&copies=16` fills the reading cache with. */
  longCopies?: number;
  /** Seeds one thread of forty messages and 11.5 MiB of tool calls, what `?fake=1&heavy=1` opens the list on. */
  heavy?: boolean;
  /** Seeds one thread whose turn is a single run of this many calls, what `?fake=1&run=<n>` adds. */
  longRun?: number;
  /** Seeds one thread whose answer holds diagrams and formulas, what `?fake=1&diagrams=1` opens (`diagrams-thread.ts`). */
  diagrams?: boolean;
  /** Seeds a conversation of a few days with narration, compactions and wakes, what `?fake=1&readability=1` opens (`readability-thread.ts`). */
  readability?: boolean;
  /** Seeds a thread of twenty long Markdown answers, `t-markdown`, what `?fake=1&markdown=1` adds (`markdown-thread.ts`). */
  markdown?: boolean;
  /** Seeds `t-reasoning`, a long finished reasoning step a page sends as a preview, what `?fake=1&reasoning=1` adds (`reasoning-thread.ts`). */
  reasoning?: boolean;
  /** Seeds this many more threads at work, their load sampled every second: what `?fake=1&working=16` shows. */
  working?: number;
  /** Seeds this many more threads at rest, a long sidebar (`working-seed.ts`). */
  idle?: number;
  /** Seeds this many threads that work without end, what `?fake=1&load=16` streams (`load.ts`). */
  load?: number;
  /** Milliseconds between two ticks of that load, 100 unless `&loadtick=<ms>` says otherwise. */
  loadTickMs?: number;
  /** A fresh machine with no agents, accounts or projects, for the setup flow. */
  uninstalled?: boolean;
  /**
   * With `uninstalled`: OpenCode 2 is there with nobody signed in, as a fresh
   * install finds it, and the test agent Echo stays. `?fake=1&uninstalled=1&free=1`.
   */
  freeAgent?: boolean;
  /**
   * With `uninstalled`: Claude is there and signed in, Codex is there and signed
   * out, so it has no account (the core adopts no signed-out login). `?fake=1&uninstalled=1&found=1`.
   */
  foundAgents?: boolean;
  /** Adds a deterministic active team for visual checks on `?fake=1&team=1`. */
  delegationDemo?: boolean;
  /** That team's workflow is a fix and review loop in its second round instead, on `?fake=1&team=1&loop=1`. */
  loopDemo?: boolean;
  /** That team's workflow holds at a checkpoint instead, its fixes waiting for Continue, on `?fake=1&team=1&checkpoint=1`. */
  checkpointDemo?: boolean;
  /** Two parents at work, one whose sub-agents ask a question and a permission, on `?fake=1&subagents=1`. */
  subagentsDemo?: boolean;
  /** Agents with a desk, a picture, a memory pass and a notice, on `?fake=1&agents=1`. */
  agentsDemo?: boolean;
  /** The echo agent suggests the next message as Claude and Codex do, the trace thread holding one already, on `?fake=1&suggest=1`. */
  suggestDemo?: boolean;
  /** Two pull request watches on the trace thread, one paused by GitHub's rate limit, on `?fake=1&watch=1`. */
  watchDemo?: boolean;
  /** A Secret Drop card waiting on the trace thread, on `?fake=1&secret=1`. */
  secretDemo?: boolean;
  /** Window captures, consent cards in each state and a watched Unity window on the trace thread, on `?fake=1&windows=1`. */
  windowsDemo?: boolean;
  /** A thread that started a finished council, one under way and an older debate, with their salons, on `?fake=1&council=1`. */
  councilDemo?: boolean;
  /** Incidents switched on and the boite project's register in every state, from the trace thread, on `?fake=1&incidents=1`. */
  incidentsDemo?: boolean;
  /** "Tidy the export dialog", whose worktree folder is gone and waits for a way out, on `?fake=1&folderGone=1`. */
  folderGoneDemo?: boolean;
  /** The trace thread marked done an hour ago by a plugin granted `threads.write`, on `?fake=1&pluginArchive=1`. */
  pluginArchiveDemo?: boolean;
  /** Activity's rows on `?fake=1&activity=1`: the trace thread failed, the descriptor thread was put toward Done by its agent and waits to be read. */
  activityDemo?: boolean;
  /** Who this client is. `'session'` makes it a paired phone, refused like one. */
  principal?: Principal;
  /** The thread an agent's token names; with none, every agent call fails closed, as on the core. */
  agentThreadId?: ThreadId;
  /** Who can read this connection: `plain` takes no secret value; `?fake=1&plainLink=1` and `&privateLink=1` set the two in plain HTTP. Null is a core too old to say, over plain HTTP. */
  link?: ClientLink | null;
  /**
   * Methods this core answers `unknown method` to, like a machine on an older
   * Boite; `?fake=1&missing=diagnostics.summary,diagnostics.export` sets them.
   */
  missing?: readonly string[];
  /**
   * A round trip, in milliseconds, each call waits half of on the way out and
   * half on the way back, like a remote machine; `?fake=1&rtt=150` sets it.
   * Pushed events are not delayed.
   */
  rttMs?: number;
  /** Stable public identity for multi-machine coordination tests. */
  coreId?: string;
  /** The admin policy this core enforces; `?fake=1&policy=managed`, `broken` or `closed` picks a fixture (`policy.ts`). */
  policy?: PolicyState;
  coreName?: string;
  /** The computer's name the core reports, as a real core does (`studio` by default); `null` reports none, the fallback a test may check. */
  hostname?: string | null;
  publicUrl?: string;
  /** Windows Defender Firewall in front of this core; `?firewall=` picks it (`lan.ts`). */
  firewall?: FakeFirewall;
  /** A machine of a group listens on its LAN address beside loopback; `?lan=on` sets it (`lan.ts`). */
  lan?: boolean;
  /**
   * A desktop app's core: its server updates by hand and its window reports
   * the app's updater, offered at `?desktopUpdate=<phase>`. The second fake
   * machine is one when that parameter is set.
   */
  desktopApp?: boolean;
}

function roundTrip(): number {
  if (typeof location === 'undefined') return 0;
  const rtt = Number(new URLSearchParams(location.search).get('rtt'));
  return Number.isFinite(rtt) && rtt > 0 ? rtt : 0;
}

function tokenStream(): number | undefined {
  if (typeof location === 'undefined') return undefined;
  return new URLSearchParams(location.search).get('stream') === 'tokens' ? 16 : undefined;
}

/** A function of the context, seen from the context: its arguments after `ctx`. */
type Rest<F> = F extends (ctx: FakeContext, ...rest: infer R) => unknown ? R : never;

export class FakeContext {
  readonly designs = new Map<string, Map<string, FakeDesignRecord>>();
  readonly composerClientId = secureId();
  readonly composer: FakeComposerState;
  hasProtectedInput(threadId: ThreadId): boolean {
    return this.bus.protectAllThreads || this.bus.protectedThreadIds.has(threadId);
  }
  /** The thread an agent's token names; `becomes('agent', id)` moves it. */
  agentThreadId: ThreadId | null;
  readonly logs: CoreLogRecord[] = [];
  readonly logRunId = secureId();
  logSequence = 0;
  logQueued = new Set<string>();
  readonly logTurns = new Map<string, string>();
  readonly logProcesses = new Map<string, string>();
  serverUpdate: ServerUpdateStatus = initialServerUpdate();
  /** The desktop app's updater as this machine's window reported it; null with no window, or on a server. */
  desktopUpdate: DesktopUpdateStatus | null = null;
  readonly bus: FakeBus;
  readonly agents: FakeAgents;
  /** The Gmail connector of MCP Servers, as Mail triggers use it; set up by `mcp.ts`. */
  mcpGmail!: FakeGmailConnector;
  /** A settle of the agent setting cards is queued after the current change. */
  private settlingAgentCards = false;
  readonly plugins: FakePlugins;
  readonly workflows: FakeWorkflows;
  /** How far in the past the demo seeds its run, so its steps show real durations. */
  workflowLag = 0;

  brain: BrainStatus = { config: { path: null, enabled: false }, entries: [], problems: [], git: null, lastSync: null };
  /** Each agent's own hooks and the runs that did not pass (`hooks.ts`). */
  hooks: HooksStatus = seedHooks();
  /** A fresh host: nothing is sent until the owner picks, as on the real core. */
  telemetry: TelemetryState = { mode: 'off', configured: true, pendingDeletion: false, undecided: true };
  /** The user's analytics choice, before the policy's ceiling is applied. */
  telemetryMode: TelemetryState['mode'] = 'off';
  /** The admin policy, as `policy.get` answers it: none, as on most machines, unless `?policy=` names a fixture (`policy.ts`). */
  policy: PolicyState;
  projects: Project[] = [];
  /** The project categories and which project sits in each (`project-categories.ts`). */
  projectCategories: { categories: ProjectCategory[]; placed: Record<string, string> } = { categories: [], placed: {} };
  readonly removedProjects = new Map<string, { project: Project; threads: Thread[]; open: Set<ThreadId> }>();
  /** The image of each project whose icon is one, as `projects.icon` answers it. */
  projectImages = new Map<string, { version: string; dataUrl: string }>();
  /** What `git worktree list` would report for each project (`worktrees.ts`). */
  worktrees: FakeWorktree[] = [];
  /** The `pathKey` of each worktree `worktrees.remove` took, so a thread left in one is refused a turn. */
  readonly removedWorktrees = new Set<string>();
  /** The `pathKey` of each removed worktree whose branch `worktrees.remove` deleted too. */
  readonly deletedBranches = new Set<string>();
  /** The `pathKey` of each folder `FakeClient.loseFolder` took: the fake's stand-in for a deleted repository. */
  readonly goneFolders = new Set<string>();
  /** The sessions Claude Code kept, each tagged with the project whose folder it sits under. */
  importable: (ImportableSession & { projectId: string })[] = [];
  providers: ProviderSummary[] = [];
  /** The fake has summaries only. Tests can mark providers with API-key descriptors. */
  readonly apiKeyProviders = new Set<string>();
  readonly modelCatalogs = new Map<string, ModelInfo[]>();
  /** Where each managed install stood before the running one started, for a cancel. */
  readonly installBefore = new Map<string, ProviderInstallState>();
  accounts: Account[] = [];
  readonly mergedPrFixtures = new Map<ThreadId, MergedPrFixture>();
  readonly mergedPrArchive = new Map<ThreadId, FakeArchiveState>();
  antigravityCli: string | null = null;
  readonly removedDefaultProviders = new Set<string>();
  readonly threads = new Map<ThreadId, Thread>();
  readonly deletedThreads = new Map<ThreadId, { threads: Thread[]; archived: boolean[]; deletedAt: number }>();
  readonly removingThreads = new Set<ThreadId>();
  readonly coordination = new Map<ThreadId, CoordinationConfig>();
  readonly delegationConfigs = new Map<ThreadId, DelegationConfig>();
  /** Children running here whose parent is on another machine. */
  readonly remoteParentThreads = new Set<ThreadId>();
  readonly delegationAgents = new Map<ThreadId, DelegationRow[]>();
  readonly delegationLetters = new Map<ThreadId, AgentLetter[]>();
  readonly delegationTurns = new Map<ThreadId, number>();
  /** `coreId` names the member a child on another machine runs on. */
  readonly delegationRequests = new Map<string, { fingerprint: string; threadId: ThreadId; coreId?: string }>();
  /** A child's own worktree, as `delegation.spawn` with `worktree` records it. */
  readonly delegationWorktrees = new Map<ThreadId, DelegationWorktree>();
  readonly delegationSendRequests = new Map<string, { fingerprint: string; letter: AgentLetter }>();
  readonly letters = new Map<ThreadId, AgentLetter[]>();
  readonly peers = new Map<string, CoordinationPeer>();
  readonly groupReads = new Map<string, { groupId: string; epoch: number }>();
  /** The group this fake core is in, shared by reference with the other fake cores of it. */
  roster: FakeRoster | null = null;
  readonly identity: CoordinationPeer;
  /** What `firewall.status` answers; `firewall.allow` changes it (`pairing.ts`). */
  firewall: FirewallStatus;
  /** An administrator prompt nobody accepts: `firewall.allow` comes back cancelled. */
  readonly firewallRefuses: boolean;
  /** Whether a grouped machine listens on its LAN address once nothing stops it (`lan.ts`). */
  readonly lanListening: boolean;
  readonly activityTimers = new Map<string, ReturnType<typeof setTimeout>>();
  readonly activityTurns = new Map<string, { kind: 'goal' | 'loop'; generation: number }>();
  readonly activityGenerations = new Map<string, number>();
  readonly activityAttachments = new Map<string, Attachment[]>();
  processes: ProcessRecord[] = [];
  memoryState: MemoryState = 'ok';
  /** Whether this machine has a sleep inhibitor to hold: `?awake=missing` shows one without (`resources.keepAwake`). */
  keepAwakeAvailable = true;
  readonly usage = new Map<ThreadId, Usage>();
  /** Moves asked for during a turn, applied when it ends, as the core's `ThreadMove.waiting`. Memory only. */
  readonly waitingMoves = new Map<ThreadId, { projectId: string; by: 'user' | 'agent'; stopBackground: boolean | undefined; at: number }>();
  readonly agentModels = fakeAgentModels(this);
  /** Threads whose agent asked for Done during a turn, each with its `now`, applied when it ends, as the core's `AgentDoneRequests`. Memory only. */
  readonly waitingDone = new Map<ThreadId, boolean>();
  /** The user's Mark done (`threads.archive` with `onlyIfIdle`), wired by `threadMethods`. */
  markDone: (threadId: ThreadId) => Promise<unknown> = async () => { throw new Error('the fake thread methods are not wired'); };
  /** Threads a detected merge found at work: checked again once their turn ends, as the core's `MergedPrAsk` does. */
  readonly mergedPrAfterTurn = new Set<ThreadId>();
  /** Turns this session finished, added to the seeded ledger `usage.history` draws. */
  readonly finished: FakeFinishedTurn[] = [];
  usageSeeded = true;
  /** The project todo lists, every thread of a project reading the same cards. */
  todos: Todo[] = [];
  /** The working tree `files.list`, `files.read` and `files.write` share. */
  readonly files = new Map<string, string>(Object.entries(FAKE_TREE));
  readonly artifacts = new Map<string, ArtifactContent>();
  readonly artifactUrls = new Set<string>();
  readonly imagePreviews = new FakeImagePreviews();
  readonly attachmentUrls = new FakeAttachmentUrls();
  private storedSettings!: Settings;
  /** How long conversations stay was chosen here, and is no longer read from the older settings. */
  storageChosen = false;
  /** When this core last turned from keeping everything to thirty days: nothing in the trash is erased for as long after it. */
  storageTurned = 0;

  /** As in the core, policy values are read over the saved choices, never saved over them. */
  get settings(): Settings {
    const saved = this.storedSettings;
    return this.policy?.present ? { ...saved, ...lockedSettingsOf(this.policy.values, saved) } : saved;
  }

  set settings(next: Settings) {
    const saved = this.storedSettings;
    if (!saved || !this.policy?.present) { this.storedSettings = next; return; }
    const held = lockedSettingsOf(this.policy.values, saved);
    const kept = { ...next };
    for (const key of ['listenOnLan', 'autoInstallUpdates', 'autoUpdateHarnesses', 'groupThreads', 'groupBots', 'groupBuilds'] as const) {
      if (key in held) Object.assign(kept, { [key]: saved[key] });
    }
    // Configuring a gateway while its switch is held off still saves the new address.
    const proxy = kept.subscriptionProxy;
    if (proxy && !proxy.enabled && saved.subscriptionProxy?.enabled && lockedSettingsOf(this.policy.values, { ...saved, subscriptionProxy: { ...proxy, enabled: true } }).subscriptionProxy) {
      kept.subscriptionProxy = { ...proxy, enabled: true };
    }
    this.storedSettings = kept;
  }
  /** What the app last said of itself (`client.preferences`); the fake core has one app. */
  clientPreferences: ClientPreferences | null = null;
  /** Each app's last report by its id, as the core's book keeps them. */
  readonly clientApps = new Map<string, ClientPreferences>();
  /** What the fake machine's desktop app chose, as `client.desktopExperiments` says in `chosen`; null before it reported. */
  desktopExperiments: ExperimentId[] | null = null;
  /** Whether a Dexter pointer key is saved; the fake never keeps the key itself. */
  dexterKeySaved = false;

  /**
   * The experiments in force on this fake core, as the real one gates on them:
   * its desktop app's, else the reporting app's, read for the build it is. A
   * finished feature is always there and a Release keeps no experiment.
   */
  experimentsInForce(): ExperimentId[] {
    return effectiveExperiments(this.desktopExperiments ?? this.clientPreferences?.experiments ?? [], this.core.version);
  }
  /** The settings in force, as the core's `SettingsStore.get`: a setting whose experiment this build lacks reads as off (`holdExperimentalSettings`). */
  settingsInForce(): Settings {
    return holdExperimentalSettings({ ...this.settings }, this.core.version);
  }

  speech: SpeechConfig = { engine: 'local', language: '', apiProvider: 'groq', fallback: false, executable: '', modelPath: '', model: SPEECH_DEFAULT_MODEL };
  readonly speechStatus: SpeechStatus = { revision: 'fake-voice', engine: 'local', ready: true, localReady: true, groqKeySet: false, openrouterKeySet: false, groqKeyState: 'unchecked', openrouterKeyState: 'unchecked', installing: false, downloadedBytes: 0, totalBytes: 0, error: null, canInstallRuntime: true, models: fakeSpeechModels(), downloading: null, runtimeOutdated: false };
  readonly speechRequests = new Map<string, symbol>();
  /** A file with one moved chord, one taken away, and one line the core refused. */
  keybindings: Keybindings = {
    path: `${DATA_DIR}\\keybindings.json`,
    bindings: { 'theme-light': 'mod+shift+l', panel: null },
    errors: ['keybindings.json: "trace": "t" has no modifier: a chord needs mod, ctrl, alt or meta before its key']
  };
  readonly quotaEnabled: Record<string, boolean> = {};
  /** What `quotas.alert` saved, per account or gateway entry. */
  readonly quotaAlerts: Record<string, QuotaAlerts> = {};
  readonly quotaResetsUsed: Record<string, number> = {};
  scheduler: SchedulerState;
  readonly core: CoreInfo;
  /** `threads.listChanges`: a run of its own, like each start of a real core. */
  readonly threadChanges = new ChangeLog(`run_fake_${Math.random().toString(36).slice(2, 10)}`);
  /** One phone already paired, so the devices list has a row to revoke. */
  sessions: PairedSession[] = [
    { id: 'ses-phone', client: { name: 'pwa', version: '2.0.0-beta.1' }, role: 'device', createdAt: T0, lastSeenAt: T0 + 600_000, current: false },
    { id: 'ses-laptop', client: { name: 'shell', version: '2.0.0-beta.1' }, role: 'owner', createdAt: T0, lastSeenAt: T0 + 300_000, current: false }
  ];

  /** The request itself is kept beside its resolver, which is what `permissions.list` answers with. */
  readonly pendingPermissions = new Map<
    string,
    /** `unanswered`: the turn was stopped with the card open, nobody denied it. */
    { request: PermissionRequest; resolve: (decision: 'allow' | 'deny', unanswered?: boolean) => void }
  >();
  /** The calls the user chose to always allow, per conversation, until its mode changes (`rememberedCall`). */
  readonly alwaysAllowed = new Map<ThreadId, Set<string>>();
  /** "Always in <folder>": per conversation, the tool and the folder it runs in unasked, until its mode changes (`pathInside`). */
  readonly alwaysFolders = new Map<ThreadId, { tool: string; folder: string }[]>();
  /** Same shape for the questions: the request kept beside what settles it. */
  readonly pendingQuestions = new Map<
    string,
    { request: QuestionRequest; resolve: (answer: QuestionAnswer | null) => void }
  >();
  /** Open cards and synthetic transit metadata: never a value or a project key. */
  readonly pendingSecrets = new Map<string, FakeSecretCard>();
  /** The sockets of browser frames `browser.remoteStream` answers paths for (`browser.ts`). */
  browserFrames: { open(path: string): import('../client').FrameSocket; close(): void } | null = null;
  readonly secretTransits = new Map<string, FakeSecretTransit>();
  readonly secretPastes = new Map<string, FakePaste>();
  readonly settledSecrets = new Map<string, { threadId: Thread['id']; result: RpcResult<'secrets.ask'> }>();
  readonly inFlight = new Map<ThreadId, { cancelled: boolean; done: Promise<void>; steered?: { prompt: string; attachments: Attachment[] }[] }>();
  private readonly toolBoundaries = new Set<string>();
  /** Async answers waiting for the thread to be free, oldest first. */
  readonly heldAnswers = new Map<ThreadId, string[]>();
  /** The current output of every active fake login, also returned after reconnect. */
  readonly logins = new Map<string, RpcEvents['account.login']>();
  /** Fake shells by terminal id: what they printed and the line being typed. */
  /** Each fake shell marks its prompts and commands as the core's integrated PowerShell does; `history` is newest last. */
  readonly terminals = new Map<string, { cwd: string; output: string; line: string; sequence?: number; history: string[] }>();
  /** Threads whose title is being written, which the core refuses a second ask for. */
  readonly retitling = new Set<ThreadId>();
  seq = 0;
  readonly turnRequests = new Map<string, { content: string; turn: Turn; messageId: string; requested?: ResumeSelectionReceipt }>();
  readonly delayMs: number;
  readonly rttMs: number;
  readonly chunkSize: number | undefined;
  readonly long: boolean;
  readonly loopDemo: boolean;
  readonly checkpointDemo: boolean;
  readonly suggestDemo: boolean;
  readonly longCopies: number;
  readonly heavy: boolean;
  readonly longRun: number;
  readonly diagrams: boolean;
  readonly readability: boolean;
  readonly markdown: boolean;
  readonly reasoning: boolean;
  readonly quotaExtras: boolean;
  /** `?quotaLimit=out|low`: every Claude account spent, or low, on its 5-hour window, for limits views. */
  readonly quotaLimit: 'out' | 'low' | null;
  readonly link: ClientLink | null;
  brainLinkPermission: boolean;
  /** The connectors as a merge reads and writes them (`fake-client/mcp.ts`), once its methods are made. */
  mcpMerge: { linked: (agentIds: readonly string[]) => string[]; gather: (agentId: string, from: readonly string[]) => void } | null = null;
  /**
   * Two agents behind their newest release, one by each route, so the notices
   * have a subject (`provider-installs.ts`).
   */
  readonly harnessUpdates: HarnessUpdate[] = initialHarnessUpdates();

  constructor(options: FakeClientOptions = {}) {
    this.composer = options.composerState ?? new FakeComposerState();
    const limit = typeof location !== 'undefined' ? new URLSearchParams(location.search).get('quotaLimit') : null;
    this.quotaLimit = options.quotaLimit ?? (limit === 'out' || limit === 'low' ? limit : null);
    this.quotaExtras = options.quotaExtras ?? (typeof location !== 'undefined' && new URLSearchParams(location.search).get('quotaExtras') === '1');
    this.brainLinkPermission = options.brainLinkPermission ?? (typeof location !== 'undefined' && new URLSearchParams(location.search).get('brainLinkPermission') === '1');
    const asked = (name: string) => typeof location !== 'undefined' && new URLSearchParams(location.search).get(name) === '1';
    this.link = options.link !== undefined ? options.link : asked('plainLink') ? 'plain' : asked('privateLink') ? 'private' : 'encrypted';
    this.bus = new FakeBus(options.principal ?? 'owner', { threadId: () => this.agentThreadId, projectOf: id => this.threads.get(id)?.projectId ?? null, partType: (id, messageId, partIndex) => this.threads.get(id)?.messages.find(message => message.id === messageId)?.parts[partIndex]?.type, familyOf: id => ({ parentThreadId: this.threads.get(id)?.parentThreadId ?? null, mochi: !!this.threads.get(id)?.agentSessionId }), hides: id => hidesThread(this, id) });
    watchSubagentParents(this);
    this.agents = new FakeAgents(revision => {
      this.emit('agents.changed', { revision });
      // As the core: a change to any agent may answer a card, settled once per burst after it commits.
      if (this.settlingAgentCards) return;
      this.settlingAgentCards = true;
      queueMicrotask(() => { this.settlingAgentCards = false; settleAgentSettings(this); });
    }, {
      assertContacts: () => assertFakeContacts(this),
      create: (agent, sessionId) => createAgentSession(this, agent, sessionId),
      // A wake runs on the thread like a turn the user started; one already running refuses it, as the composer's queue would wait.
      wake: (threadId, prompt, operation, label) => this.startTurn(threadId, prompt, [], operation, undefined, undefined, [], false, label),
      thread: threadId => this.threads.get(threadId),
      project: projectId => mochiWorksIn(this, projectId),
      remoteAccess: () => this.settingsInForce().remoteAccess === true,

      waiting: threadId => [...this.pendingQuestions.values()].some(q => q.request.threadId === threadId) || [...this.pendingPermissions.values()].some(p => p.request.threadId === threadId),
      question: threadId => {
        const ask = [...this.pendingQuestions.values()].find(q => q.request.threadId === threadId)?.request;
        return ask ? { id: ask.id, text: ask.text, options: ask.options.map(o => o.label) } : null;
      },
      goal: (threadId, objective) => {
        const methods = activityMethods(this);
        void (objective === null ? methods['threads.activity.control']({ threadId, kind: 'goal', action: 'remove' }) : methods['threads.activity.set']({ threadId, goal: { objective } })).catch(() => {});
      },
      // As the core's `#edited`: a new route on the bot moves its thread, through the same update as the composer's.
      move: (threadId, selection) => {
        const thread = this.threads.get(threadId);
        if (!thread || thread.accountId === selection.accountId && thread.model === selection.model && thread.effort === selection.effort && thread.permissionMode === selection.permissionMode) return Promise.resolve();
        return threadMethods(this)['threads.update']({ threadId, accountId: selection.accountId, model: selection.model, effort: selection.effort, permissionMode: selection.permissionMode }).then(() => {}, () => {});
      },
      archive: threadId => {
        const thread = this.threads.get(threadId);
        if (!thread || thread.archived) return;
        thread.archived = true;
        thread.archivedAt = this.now();
        this.touch(thread);
      },
      restore: threadId => {
        const thread = this.threads.get(threadId);
        if (!thread?.archived) return;
        thread.archived = false;
        thread.archivedAt = null;
        this.touch(thread);
      },
      connectors: agentIds => this.mcpMerge?.linked(agentIds) ?? [],
      gatherConnectors: (agentId, from) => this.mcpMerge?.gather(agentId, from),
      // As the Bots page fills a new bot: the first available account and its default model.
      defaultRoute: () => {
        const account = this.accounts.find(a => a.status === 'ok' && this.providers.some(p => p.id === a.providerId && p.available));
        const provider = account && this.providers.find(p => p.id === account.providerId);
        const model = provider ? modelsOf(this, provider.id, account.id).find(m => m.default === true)?.id ?? defaultModel(provider) : null;
        return account && model ? { providerId: account.providerId, accountId: account.id, model, effort: null, permissionMode: 'bypassPermissions' } : null;
      },
      member: (machine, method) => {
        const core = fakeMember(this, machine, method);
        const member = fakeCore(core.coreId);
        return { coreId: core.coreId, name: core.name, botMove: member?.core.features?.botMove === true, botMoveBrain: member?.core.features?.botMoveBrain === true, agents: member?.agents };
      },
      selfName: () => this.identity.name,
      // As the core's `ContactBotHome.retire`: the group's own Contacts bot stays; a copy beside it goes.
      spare: agent => {
        const roster = this.roster, self = this.identity.coreId;
        const refuse = (message: string) => `agents.profile.save: ${message}`;
        if (roster === null || agent.builtin !== 'contacts') return BUILTIN_NEVER_ARCHIVED;
        const live = (coreId: string) => fakeCore(coreId)?.agents.builtin('contacts') ?? null;
        if (roster.botsHome === self) return refuse(`${agent.name} is the group's Contacts mochi on its Mochis machine; pause or reset it`);
        if (roster.botsHome !== undefined) {
          const host = roster.cores.find(core => core.coreId === roster.botsHome);
          return live(roster.botsHome) !== null ? null : refuse(`${host?.name ?? roster.botsHome} holds no Contacts mochi yet; ${agent.name} moves there by itself`);
        }
        return roster.cores.some(core => core.coreId !== self && live(core.coreId) !== null) ? null
          : refuse(`${agent.name} is the group's Contacts mochi: no other machine of the group that answers runs one; pause or reset it`);
      },
      // As the core's status: a bot on a provider turned off says how to let its wakes run.
      // The thread's own provider first: a move in the composer can set it apart from the profile's.
      problem: (agent, thread) => {
        const provider = this.providers.find(p => p.id === (thread?.providerId ?? agent.selection.providerId));
        if (!provider || provider.enabled !== false) return null;
        return provider.policy
          ? `${provider.name} is blocked by your organization's policy; choose another model for ${agent.name} in its settings.`
          : `${provider.name} is turned off on this machine; turn it on in Settings > Providers, or choose another model for ${agent.name} in its settings.`;
      },
      // A project's folder holds files: a brain root refuses it.
      occupied: path => this.projects.some(p => p.path.replace(/[\\/]+$/, '') === path),
      checkRoute: (value, previous) => {
        const provider = this.providers.find(p => p.id === value.providerId);
        const account = this.accounts.find(a => a.id === value.accountId);
        if (!provider || !account || account.providerId !== provider.id) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'route.accountId: expected an account of route.providerId' });
        const models = modelsOf(this, provider.id, account.id);
        const kept = previous?.providerId === provider.id && previous.accountId === account.id && previous.model === value.model;
        if (!kept) checkModel(provider, account.id, models, value.model, this.modelCatalogs.has(provider.id + '::' + account.id));
        if (!kept || previous.effort !== value.effort) checkEffort(provider, models, value.model, value.effort);
      },
    });
    this.plugins = new FakePlugins({
      emit: (event, payload) => this.emit(event, payload),
      now: () => this.now(),
      nextId: () => ++this.seq,
      delayMs: () => this.delayMs,
    });
    this.workflows = new FakeWorkflows({
      thread: threadId => this.thread(threadId),
      config: rootId => delegationConfig(this, rootId),
      resumeTeam: rootId => {
        this.delegationConfigs.set(rootId, { ...delegationConfig(this, rootId), paused: false });
        this.emit('delegation.changed', { threadId: rootId });
      },
      project: (root, project) => void delegationProject(this, root, project),
      child: (root, profile, title, task, context, project) => workflowChild(this, root, profile, title, task, context, project),
      answer: (threadId, text, ok) => workflowAnswer(this, threadId, text, ok),
      again: (threadId, task) => workflowAgain(this, threadId, task),
      member: (query, field) => void fakeMember(this, query, field),
      there: (root, profile, step, title, task) => workflowThere(this, root, delegationConfig(this, root.id), profile, step, title, task),
      answerThere: (coreId, threadId, text, ok) => {
        const there = fakeCore(coreId);
        if (!there?.threads.has(threadId)) return null;
        workflowAnswer(there, threadId, text, ok);
        return there.thread(threadId).turns.at(-1) ?? null;
      },
      changed: (rootId, runId, templatesProjectId) => {
        if (templatesProjectId !== undefined) this.emit('workflows.changed', { threadId: rootId, runId, templatesProjectId });
        else this.emitToThread(rootId, 'workflows.changed', { threadId: rootId, runId });
      },
      // The wall clock, as the team demo uses: a running step's elapsed time counts from it.
      now: () => Date.now() + this.workflowLag,
      delayMs: () => this.delayMs,
      principal: () => this.bus.principal,
    });
    this.delayMs = options.delayMs ?? 18;
    this.rttMs = options.rttMs ?? roundTrip();
    this.chunkSize = options.chunkSize ?? tokenStream();
    this.long = options.long ?? false;
    this.loopDemo = options.loopDemo ?? false;
    this.checkpointDemo = options.checkpointDemo ?? false;
    this.suggestDemo = options.suggestDemo ?? false;
    this.longCopies = options.longCopies ?? 0;
    this.heavy = options.heavy ?? false;
    this.longRun = options.longRun ?? 0;
    this.diagrams = options.diagrams ?? false;
    this.readability = options.readability ?? false;
    this.markdown = options.markdown ?? false;
    this.reasoning = options.reasoning ?? false;
    const coreId = options.coreId ?? `${secureId()}${secureId()}`;
    if (options.desktopApp) {
      this.serverUpdate = { ...this.serverUpdate, mode: 'manual', choosesChannel: false, phase: 'idle', version: null, publishedAt: null, received: 0, total: null, error: null };
      this.desktopUpdate = initialDesktopUpdate();
    }
    this.agentThreadId = options.agentThreadId ?? null;
    this.identity = {
      coreId,
      name: options.coreName ?? 'This computer',
      url: options.publicUrl ?? 'http://127.0.0.1:8777',
      publicKey: `fake-public-key-${coreId}`
    };
    this.settings = {
      ...defaultSettings(),
      // The demo machine reads as an install older than these two settings, as the core leaves one: open,
      // and with contacts on, as the core leaves an install that kept a contact. `?agents=closed` shows a new install.
      ...(closedAgents() ? { ...CLOSED_AGENT_DEFAULTS, contacts: false } : { ...OPEN_AGENT_DEFAULTS, contacts: true })
    };
    // `?gateway=douane` or `cliproxyapi`: a gateway the owner saved and turned off, for a paired phone to switch on.
    // `&gatewayOn=1` starts it on, its accounts in the limits (one used outside Douane lights the rail's limits).
    const search = typeof location === 'undefined' ? null : new URLSearchParams(location.search);
    const gateway = search?.get('gateway') ?? null;
    if (gateway === 'douane' || gateway === 'cliproxyapi') {
      this.settings.subscriptionProxy = { enabled: search?.get('gatewayOn') === '1', kind: gateway, baseUrl: 'https://gateway.example.test/v1',
        dashboardUrl: gateway === 'douane' ? 'https://gateway.example.test/admin/#quotas' : 'https://gateway.example.test/management.html#/quota' };
    }
    // `?os=linux` or `macos`: a core where the Windows-only guards and caps do nothing, and macOS reads no CPU.
    const os = search?.get('os') === 'linux' || search?.get('os') === 'macos' ? search.get('os') as 'linux' | 'macos' : 'windows';
    this.keepAwakeAvailable = search?.get('awake') !== 'missing';
    const hostname = options.hostname === undefined ? options.coreName ?? 'studio' : options.hostname;
    this.core = {
      ...(hostname ? { hostname } : {}),
      version: options.version ?? '2.0.0-beta.1',
      coreId,
      protocolVersion: PROTOCOL_VERSION,
      features: { fleet: true, draftPreparation: true, catalogDrops: true, attachmentUploads: true, sharedUploads: true, chunkedUploads: true, threadSnapshots: true, threadPrefixProofs: true, chunkedAnswers: true, readingPages: true, messagePositions: true, deferredToolParts: true, deferredThinking: true, deviceKeys: true, revealMachines: true, loadEvents: true, desktopUpdates: true, gatewayMove: true, pluginGrants: true, deviceProjects: true, deviceAgentSettings: true, boiteInstructions: true, settingsHome: true, botsHome: true, botMove: true, botMoveQueue: true, botMoveBrain: true, botMerge: true, botDomains: true, threadMachineMove: true, sharedProjects: 1, listChanges: true, threadListPages: true, archivedThreads: true, resumeAfterAbsence: true, messageSearch: true, messageFind: true, diffOnlyToolParts: true },
      os,
      channel: 'stable',
      pid: 4242,
      startedAt: T0,
      endpoint: { host: '127.0.0.1', port: 8777 },
      dataDir: DATA_DIR,
      trace: os === 'windows' ? {
        os,
        mode: 'events',
        reason: 'jobs',
        note: 'Job object completion port: every process this thread launched is reported exactly, including the ones its children launched.'
      } : { os, mode: 'poll', reason: 'children', note: 'direct children only; Job Objects are Windows-only' }
    };
    this.scheduler = {
      running: [],
      queued: []
    };
    const firewall = fakeFirewallKind(options.firewall);
    this.firewall = fakeFirewall(firewall);
    this.firewallRefuses = firewall === 'refused';
    this.lanListening = fakeLan(options.lan);
    this.policy = options.policy ?? policyFixture(typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('policy'));
    applyPolicy(this);
  }

  // -------------------------------------------------------------------------
  // The turn engine, reached from the modules it would otherwise import back
  // -------------------------------------------------------------------------

  startTurn(...args: Rest<typeof startTurn>): Turn {
    return startTurn(this, ...args);
  }

  stopTurn(...args: Rest<typeof stopTurn>): Promise<boolean> {
    return stopTurn(this, ...args);
  }

  // -------------------------------------------------------------------------
  // Plumbing
  // -------------------------------------------------------------------------

  now(): number {
    return T0 + this.seq * 1000;
  }

  tick(): Promise<void> {
    return Promise.resolve();
  }

  /** One way of a call's trip: half the simulated round trip. */
  leg(): Promise<void> {
    return new Promise((resolve) => setTimeout(resolve, this.rttMs / 2));
  }

  pause(): Promise<void> {
    if (this.delayMs <= 0) return Promise.resolve();
    return new Promise((resolve) => setTimeout(resolve, this.delayMs));
  }

  emit<E extends RpcEventName>(event: E, payload: RpcEvents[E]): void {
    // The core counts what its clients hear of a summary (`threads/list-changes.ts`).
    if (event === 'thread.created' || event === 'thread.updated') this.threadChanges.note((payload as RpcEvents['thread.updated']).id);
    if (event === 'thread.removed') this.threadChanges.note((payload as RpcEvents['thread.removed']).threadId);
    if (event === 'thread.progress') this.threadChanges.note((payload as RpcEvents['thread.progress']).threadId);
    this.composer.observe(this, event, payload);
    if (event === 'thread.removed') cancelSecretCards(this, (payload as RpcEvents['thread.removed']).threadId);
    if (event === 'thread.updated') {
      const thread = payload as RpcEvents['thread.updated'];
      this.agentModels.updated(thread);
      if (thread.archived) cancelSecretCards(this, thread.id);
    }
    if (event === 'turn.started') this.agents.started(payload as Turn);
    if (event === 'turn.started' || event === 'turn.finished') this.agentModels.observeTurn(event, payload as Turn);
    if (event === 'turn.finished') {
      const turn = payload as RpcEvents['turn.finished'];
      cancelSecretCards(this, turn.threadId, turn.id);
    }
    if (event === 'core.log') {
      const log = payload as RpcEvents['core.log'];
      const bounded = (value: string): string => normalizeCoreLogText(value).replace(/[\r\n\t]/g, ' ').slice(0, 200);
      payload = { level: log.level, at: log.at, message: log.kind === 'provider-output' ? normalizeCoreLogOutput(log.message) : normalizeCoreLogText(log.message), source: bounded(log.source ?? 'core'), event: bounded(log.event ?? 'core.log'),
        ...(log.threadId === undefined ? {} : { threadId: bounded(log.threadId) }), ...(log.turnId === undefined ? {} : { turnId: bounded(log.turnId) }), ...(log.requestId === undefined ? {} : { requestId: bounded(log.requestId) }),
        ...(typeof log.durationMs === 'number' && Number.isFinite(log.durationMs) && log.durationMs >= 0 ? { durationMs: Math.round(log.durationMs) } : {}),
        ...(log.data === undefined ? {} : (() => { const data = normalizeLogData(log.data); return data ? { data } : {}; })()),
        ...(log.kind === 'provider-output' ? { kind: log.kind } : {}),
      } as RpcEvents[E];
    }
    observeLog(this, event, payload);
    observeSuggestion(this, event, payload);
    if (event === 'thread.removed') this.agents.threadEnded((payload as RpcEvents['thread.removed']).threadId);
    if (event === 'thread.updated' && (payload as RpcEvents['thread.updated']).archived) this.agents.threadEnded((payload as RpcEvents['thread.updated']).id);
    if (event === 'turn.finished') {
      const turn = payload as Turn;
      const agentThread = this.threads.get(turn.threadId);
      const answer = () => agentThread?.messages.filter(m => m.turnId === turn.id && m.role === 'assistant').flatMap(m => m.parts.flatMap(p => p.type === 'text' ? [p.text] : [])).join('\n') ?? '';
      if (agentThread?.agentSessionId) this.agents.finished(turn);
      const goal = agentThread?.activity?.goal?.status;
      finishActivityTurn(this, turn);
      this.agents.goalEnded(turn, goal, answer);
    }
    this.bus.deliver(event, payload);
    if (event === 'process.started' || event === 'process.exited') {
      const record = payload as ProcessRecord;
      if (processAgentCommand(record)) this.emit('delegation.changed', { threadId: record.threadId });
    }
  }

  emitToThread<E extends RpcEventName>(threadId: ThreadId, event: E, payload: RpcEvents[E]): void {
    if (event === 'message.started') sentPaste(this, payload as RpcEvents['message.started']);
    observeProgress(this, threadId, event, payload);
    if (this.bus.subscribed.has(threadId)) this.emit(event, payload);
    else observeLog(this, event, payload);
    if (event === 'message.part') {
      const { messageId, partIndex, part } = payload as RpcEvents['message.part'];
      const boundary = `${messageId}:${partIndex}`;
      const message = this.threads.get(threadId)?.messages.find(message => message.id === messageId);
      if (message && part.type === 'tool' && part.status !== 'running' && !this.toolBoundaries.has(boundary)) {
        this.toolBoundaries.add(boundary);
        this.emit('turn.toolCompleted', { threadId, turnId: message.turnId, boundary });
      }
    }
  }

  thread(threadId: ThreadId): Thread {
    const thread = this.threads.get(threadId);
    if (!thread) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `no such thread: ${threadId}`, data: { threadId } });
    return thread;
  }

  notFound(what: string, id: string): RpcFailure {
    return new RpcFailure({
      code: RpcErrorCode.NotFound,
      message: `no such ${what}: ${id}`,
      data: { id }
    });
  }

  touch(thread: Thread): ThreadSummary {
    thread.updatedAt = this.now();
    const summary = structuredClone(toSummary(thread));
    this.emit('thread.updated', summary);
    return structuredClone(summary);
  }

  canRevive(thread: Thread): boolean {
    return thread.archived && thread.doneAt != null && !this.removingThreads.has(thread.id)
      && !!thread.parentThreadId && this.threads.get(thread.parentThreadId)?.archived === false;
  }

  setBackground(thread: Thread, tasks: BackgroundTask[], ended: 'no-longer-reported' | 'session-ended' = 'no-longer-reported'): void {
    const at = this.now();
    const history = thread.backgroundHistory ??= [];
    const parentTurnId = thread.turns.at(-1)?.id ?? null;
    for (const task of history) {
      if (task.state === 'running' && !tasks.some(next => next.id === task.id)) {
        Object.assign(task, { state: ended === 'session-ended' ? 'cancelled' : 'ended', reason: ended, observedAt: at, finishedAt: at });
      }
    }
    for (const task of tasks) {
      const prior = history.find(entry => entry.id === task.id && entry.providerId === thread.providerId
        && entry.sessionGeneration === (thread.sessionGeneration ?? 0) && (entry.state === 'running' || entry.parentTurnId === parentTurnId));
      if (prior) { if (prior.state === 'running') Object.assign(prior, task, { observedAt: at }); }
      else history.push({ ...task, threadId: thread.id, providerId: thread.providerId, sessionGeneration: thread.sessionGeneration ?? 0,
        parentTurnId, checkpointTurnId: null, state: 'running', observedAt: at, finishedAt: null, reason: null });
    }
    thread.backgroundHistory = history.slice(-100);
    thread.background = tasks;
    this.emit('thread.background', { threadId: thread.id, tasks: structuredClone(tasks), history: structuredClone(thread.backgroundHistory) });
    this.emit('thread.updated', structuredClone(toSummary(thread)));
  }

  publishActivity(thread: Thread): void {
    this.emit('thread.activity', { threadId: thread.id, activity: structuredClone(thread.activity!) });
    this.emit('thread.updated', structuredClone(toSummary(thread)));
  }
}
