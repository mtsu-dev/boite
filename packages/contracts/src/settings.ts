import type { BoiteInstructions } from './boite-instructions-check';
import type { BrowserBuiltinProfiles, BrowserProfile } from './browser';
import type { AccountId, ProviderId, RequestId } from './ids';
import type { ExperimentId, FinishedExperimentId } from './experiments.ts';
import type { ClientPreferences, SettingAsk, SettingRequestParams } from './setting-requests.ts';
import type { AutoCompact, CacheKeepalive } from './settings-validation.ts';
import type { SubscriptionProxy } from './subscription-proxy';
import type { ThreadSummary } from './threads';
import type { TranscriptStorage } from './transcripts';

export type CompactionTarget = 'agent' | 'subagent' | 'bot';

/** A complete override; removing the target restores the current common defaults. */
export interface CompactionPolicy {
  autoCompact: AutoCompact | null;
  backgroundCompaction: boolean;
  /** Claude summary instructions. Null or absent keeps the native prompt. */
  compactionSummary?: string | null;
}

/** Which type's policy a thread follows. Children take precedence, including children started by a resident bot. */
export function compactionTarget(thread: Pick<ThreadSummary, 'parentThreadId' | 'agentSessionId'>): CompactionTarget {
  return thread.parentThreadId ? 'subagent' : thread.agentSessionId ? 'bot' : 'agent';
}

/**
 * The `cache-expiry` floor each type gets while its rule names none
 * (`AutoCompact.cacheExpiryMinTokens`). A conversation or a subagent is often
 * never reopened once its answer is read, so it waits for a context where the
 * summary clearly beats writing the whole conversation into the cache again.
 * A mochi takes the same 100 000: 60 000 saved a little more on 155 cold wakes
 * of the real mochis (`docs/internals/context.md`, "A mochi's cold wake"), but
 * a mochi whose own instructions weigh tens of thousands of tokens would then
 * pay for a summary after every wake that removes almost nothing.
 */
export const CACHE_EXPIRY_MIN_TOKENS: Readonly<Record<CompactionTarget, number>> = { agent: 100_000, subagent: 100_000, bot: 100_000 };

/** The smallest context `cache-expiry` compacts under this rule for this type; null: any size. */
export function cacheExpiryMinTokens(rule: Pick<AutoCompact, 'cacheExpiryMinTokens'>, target: CompactionTarget): number | null {
  return rule.cacheExpiryMinTokens === undefined ? CACHE_EXPIRY_MIN_TOKENS[target] : rule.cacheExpiryMinTokens;
}

/**
 * The shortest prompt cache `cache-expiry` compacts before while a rule names
 * none (`AutoCompact.cacheExpiryMinCacheSeconds`), for every type: an hour.
 * Over the owner's journal from 2026-11-17 to 2026-12-11, on a 5 minute cache
 * 38% of the conversations the user came back to would have been compacted
 * within 5 minutes of their return, and 53% within 30 minutes on a 30 minute
 * cache (`docs/internals/context.md`, "A short prompt cache").
 */
export const CACHE_EXPIRY_MIN_CACHE_SECONDS = 3600;

/** The shortest cache lifetime, in seconds, `cache-expiry` compacts before under this rule; null: any. */
export function cacheExpiryMinCacheSeconds(rule: Pick<AutoCompact, 'cacheExpiryMinCacheSeconds'>): number | null {
  return rule.cacheExpiryMinCacheSeconds === undefined ? CACHE_EXPIRY_MIN_CACHE_SECONDS : rule.cacheExpiryMinCacheSeconds;
}

export function effectiveCompaction(settings: Pick<Settings, 'autoCompact' | 'backgroundCompaction' | 'compactionByType' | 'compactionSummary'>, thread: Pick<ThreadSummary, 'parentThreadId' | 'agentSessionId'>): CompactionPolicy {
  const target = compactionTarget(thread);
  return settings.compactionByType?.[target] ?? {
    autoCompact: settings.autoCompact ?? null,
    backgroundCompaction: settings.backgroundCompaction === true,
    ...(settings.compactionSummary === undefined ? {} : { compactionSummary: settings.compactionSummary }),
  };
}

/** Per-core consent. Installation identifiers never cross RPC. */
export interface TelemetryState {
  mode: 'off' | 'basic' | 'enhanced';
  configured: boolean;
  pendingDeletion: boolean;
  /** True until the owner picks a mode: nothing is sent meanwhile and `mode` reads off. Older cores omit it. */
  undecided?: boolean;
}

export const DEFAULT_THREAD_DONE_RETENTION_DAYS = 30;
export const DEFAULT_THREAD_DELETION_RETENTION_DAYS = 30;

/**
 * What becomes of a conversation nobody needs any more. `persistent`: what was
 * said in it is never erased by itself. `thirty-days`: one that is done is
 * deleted after 30 days, and one that was deleted is erased 30 days later.
 */
export type ConversationStorage = 'persistent' | 'thirty-days';

/** A recoverable conversation, with the time its whole family was deleted. */
export interface DeletedThreadSummary extends ThreadSummary {
  deletedAt: number;
  /** When it is erased for good, null if it never is by itself. An older core leaves it out. */
  erasedAt?: number | null;
}

export interface Settings {
  /** Routes Claude and Codex through this machine's optional subscription gateway. */
  subscriptionProxy?: SubscriptionProxy | null;
  /** Subscription priority shared by this core's clients and tray. Account ids stay on their owning machine. */
  quotaOrder?: AccountId[];
  /**
   * How long conversations stay. It took the place of the three settings below,
   * which every core still answers for older apps: on one where nobody chose
   * yet it is read from them (`conversation-storage.ts`). Missing from an
   * older core, which has those three only.
   */
  conversationStorage?: ConversationStorage;
  /** Days after deletion before history is purged. 0 keeps it indefinitely. Missing means 30. */
  threadDeletionRetentionDays?: number;
  /**
   * What an older app chose to keep of a conversation as it ages
   * (`transcripts.ts`). Missing where nobody picked a mode: nothing is
   * compacted, and `threadDeletionRetentionDays` alone decides when a deleted
   * conversation goes.
   */
  transcriptStorage?: TranscriptStorage;
  /** Days after marking done before deletion. 0 disables it. Missing means 30. */
  threadDoneRetentionDays?: number;
  /** New worktrees only. Missing means project mode; existing checkouts keep their path. */
  worktreeStorage?: WorktreeStorage;
  /**
   * What the automatic cleanup removes once agents are done with it: settled
   * worktrees and old scratch folders (`storage-cleanup.ts`). Missing fields
   * take `DEFAULT_STORAGE_CLEANUP`.
   */
  storageCleanup?: Partial<StorageCleanup>;
  /** Exact browser origins allowed to connect alongside the shell and this core's own origin. */
  browserOrigins?: string[];
  /**
   * The browser profiles the user made on this machine's desktop, each its own
   * cookies and logins. The built-in `default` and `private` are not listed.
   */
  browserProfiles?: BrowserProfile[];
  /** The profile a new browser tab opens in. Missing or unknown means `default`; never `private`. */
  browserDefaultProfile?: string;
  /**
   * What the built-in profiles keep, which `browserProfiles` does not list:
   * the engine of `default`. Missing means `app`. Owner-only, like
   * `browserProfiles`: no agent method reads or writes it.
   */
  browserBuiltinProfiles?: BrowserBuiltinProfiles;
  /** HTTPS origin served by the reverse proxy, used in phone pairing links. */
  publicUrl?: string | null;
  /**
   * The reverse proxies whose `X-Forwarded-For` names the real sender on the
   * public webhook and remote MCP routes: IP addresses or CIDR ranges, at most
   * `TRUSTED_PROXIES_MAX`. Missing or empty: none. `BOITE_TRUSTED_PROXIES`
   * (a comma list) replaces it. Never read for RPC or pairing.
   */
  trustedProxies?: string[];
  /** Minutes a Claude process stays warm after a turn. 0 releases it at once. */
  warmProcessMinutes: number;
  /** Bind the RPC to every interface so a phone on the LAN can pair. */
  listenOnLan: boolean;
  /**
   * Hard CPU ceiling for every agent process together, as a percentage of the
   * whole machine. 0 disables the cap. Windows only: it is the global job's
   * CPU rate control, and other systems ignore it.
   */
  agentCpuCapPercent: number;
  /** Share of physical RAM for all agents, an integer from 10 to 90. Default 60. */
  agentMemoryBudgetPercent: number;
  /**
   * Memory ceiling for one thread's whole process tree, in megabytes. 0 means
   * half the effective budget, rounded down to 256 MB. An explicit cap cannot
   * exceed the budget. The kernel safety net sits 10% above this quota on Windows.
   */
  threadMemoryCapMb: number;
  /** Memory kept available in MB. 0 uses 10% of RAM or 3 GB; below 12 GB, it uses 25% of RAM. */
  memoryReserveMb: number;
  /** Automatic memory stops and Windows allocation caps. Missing means enabled. */
  memoryProtection?: boolean;
  /**
   * The machine that runs the core does not go to sleep while a turn runs or
   * waits in the queue; a thread waiting for the user holds nothing. Missing
   * means enabled. Each machine has its own.
   */
  keepAwake?: boolean;
  /**
   * Windows of agent processes never keep the foreground: one that takes it is
   * sent to the bottom without activation and the window the user was on gets
   * the focus back. Windows only, ignored elsewhere.
   */
  focusGuard: boolean;
  /**
   * Audio sessions of agent processes are muted while they run, so a sound an
   * agent plays never reaches the user's speakers. The mute is undone when the
   * process exits. Windows only, ignored elsewhere.
   */
  muteAgents: boolean;
  /**
   * A process a thread left running after its turn, whose parent has exited, is
   * stopped once the thread has been idle for a few seconds: what an interrupted
   * or refused command started and nobody is left to stop. Windows only, where
   * the job reports grandchildren. Missing on older cores, which read as on.
   */
  reapOrphans?: boolean;
  /**
   * The core updates its agents by itself: checked ten minutes after start,
   * or six hours after the reading kept from the last run when that is later,
   * then every six hours, each one updated once no turn of its provider is in
   * flight. It needs no client connected, which is how a server stays current.
   */
  autoUpdateHarnesses: boolean;
  /**
   * This computer's desktop app installs a release the six-hourly check found
   * by itself: it downloads it, then installs only while the window is in the
   * tray and the core grants an idle stop (no turn, queued turn or tracked
   * process); a busy machine tries again at the next check. The new app comes
   * back in the tray. Followed from the group's default machine. Missing reads
   * as off.
   */
  autoInstallUpdates?: boolean;
  /**
   * Agents without asynchronous questions of their own are told about
   * `boite ask` at the start of a session, so they can ask without stopping.
   * Missing on older cores, which read as on.
   */
  asyncQuestions?: boolean;
  /**
   * Every normal turn asks the agent to work silently and answer short:
   * no text between tool calls, result first, no preamble or recap. Claude
   * also starts without its own progress reminder. Missing reads as on.
   */
  shortAnswers?: boolean;
  /**
   * After a turn of a conversation the owner drives, the empty message box
   * shows the next message the agent itself predicts (`thread.suggestion`):
   * Claude's `promptSuggestions` option, read when a Claude process starts,
   * and Codex's composer prediction, asked after each finished turn. Neither
   * is a separate model call. Missing reads as on.
   */
  promptSuggestions?: boolean;
  /**
   * Claude writes a one-line summary of each batch of tool calls, which the
   * timeline shows in place of the counted calls. Each summary is one request
   * to Claude's small model, billed to the thread's account. Applies when a
   * Claude process starts. Missing reads as off.
   */
  toolSummaries?: boolean;
  /**
   * Agents may read this machine's anonymized diagnostics and draft an issue
   * from them (`boite logs`, `boite issue`). Missing reads as on.
   */
  agentLogAccess?: boolean;
  /**
   * The owner's edits to the text Boite adds to agents (`boite-instructions.ts`):
   * block id to text, an empty text leaving the block out. A missing id, or a
   * missing map, keeps the default. Read when a prompt is composed.
   */
  boiteInstructions?: BoiteInstructions;
  /**
   * The model that writes every thread's title after its first answer. Null
   * or missing: each thread's own provider on its small model
   * (`defaultTitleModel`), under the thread's account. A provider that can no
   * longer write one falls back to that too.
   */
  titleModel?: TitleModel | null;
  /**
   * Independent token limit and idle moments for automatic compaction. The
   * limit reaches native tool boundaries where supported. Null leaves each
   * agent's own behaviour. A core that never had it saved reads and sends
   * `DEFAULT_AUTO_COMPACT`; missing, from an older core, means null.
   */
  autoCompact?: AutoCompact | null;
  /**
   * As a thread nears its `autoCompact` token limit, a forked
   * copy of its session compacts in the background while the conversation
   * goes on; at its first pause after the copy is done, the thread swaps to it
   * and its next prompt carries the turns since the fork (docs/internals/context.md, "Background
   * compaction"). OpenCode V2 gets its own `experimental.background_compaction`.
   * Missing reads as off.
   */
  backgroundCompaction?: boolean;
  /** Complete policies per thread type. Missing targets follow the live common defaults. */
  compactionByType?: Partial<Record<CompactionTarget, CompactionPolicy>>;
  /** Optional common Claude summary instructions; explicit /compact instructions take precedence. */
  compactionSummary?: string | null;
  /**
   * Experimental: while a thread of the user's waits on its delegated agents
   * or workflows, the core sends a minimal turn before its prompt cache lapses
   * so their result is read from the cache (`docs/internals/prompt-cache.md`). Null or
   * missing: off. Missing on older cores.
   */
  cacheKeepalive?: CacheKeepalive | null;
  /**
   * The models the user starred, one list for all of the owner's machines:
   * each client keeps the newest one it saw by `at` and writes it to every
   * machine it controls. Missing on older cores and before the first star.
   */
  modelFavorites?: ModelFavorites;
  /**
   * A turn that failed on a subscription usage limit resumes by itself once
   * that limit's window resets: one new turn per window and thread, with a
   * short continue prompt (docs/internals/usage.md). Missing reads as on.
   */
  autoResumeLimitedThreads?: boolean;
  /**
   * How long this machine may have been away for the conversations that cut to
   * go on by themselves. After a longer absence they wait for the user, as
   * after somebody closed Boite. Per machine, never synced. Behind
   * `features.resumeAfterAbsence`; missing reads as `hour`.
   */
  resumeAfterAbsence?: Absence;
  /**
   * The Device panel shows an Android device as live H.264 video and drives it
   * with real touches, Unicode text and the clipboard, through a scrcpy server
   * the core pushes to the device (docs/internals/devices.md, "Live stream"). Off, the
   * panel polls screenshots and `adb shell input`. Missing reads as off.
   */
  deviceStream?: boolean;
  /**
   * `boite desktop` drives apps with OpenAI's Codex Computer Use from the
   * ChatGPT desktop app when this machine has it (Windows and macOS), instead
   * of agent-desktop (docs/internals/desktop.md#codex-computer-use). An
   * experiment (`codex-computer-use`). Missing reads as off.
   */
  codexComputerUse?: boolean;
  /**
   * `boite desktop point "<instruction>"` asks a Dexter-1 server to move the
   * mouse on the conversation's Linux desktop
   * (docs/internals/desktop.md#dexter-pointer). An experiment
   * (`dexter-pointer`). Missing reads as off.
   */
  dexterPointer?: boolean;
  /**
   * Agents end a reply that rests on a choice the user did not ask for with a
   * `decisions` fence, which the app draws as a note under the answer
   * (docs/internals/boite-instructions.md). An experiment (`decisions-note`):
   * off, the `agent.decisions` line stays out of the prompt. Missing reads as off.
   */
  decisionsNote?: boolean;
  /**
   * The Dexter server's WebSocket address, `ws://` or `wss://`, such as
   * `ws://192.0.2.10:8765/ws`. Its key is not a setting: the core keeps it
   * in an owner-only file (`desktop.pointerKey`). Missing or null: none.
   */
  dexterPointerUrl?: string | null;
  /**
   * A private register of incidents per project: `incidents.*`, `boite report`
   * and `!123` mentions (docs/internals/incidents.md). An experiment
   * (`incidents`). Missing reads as off.
   */
  incidents?: boolean;
  /** HTML apps maintained by a conversation in right panel tabs. Off unless enabled on this machine. */
  panelApps?: boolean;
  /**
   * An outside agent reaches one mochi over MCP at `/mcp/mochi/<id>`, and Boite
   * wakes it back by webhook (docs/internals/mochis.md#remote-access). An
   * experiment (`remote-access`). Missing reads as off.
   */
  remoteAccess?: boolean;
  /**
   * The desktop app of this computer shows "Playing Boite" in the chat apps
   * listening here, Discord and the clients that read its socket
   * (docs/internals/presence.md). This machine's own: the chat apps are on the
   * computer that runs the core, so it is not followed from the group's
   * settings home. Missing reads as off.
   */
  discordPresence?: boolean;
  /**
   * Apps `boite window` never captures, beside `WINDOW_CAPTURE_EXCLUDED`:
   * executable names (`Signal.exe`) or full paths, matched without case
   * (docs/internals/windows.md). Missing reads as none.
   */
  windowCaptureExclusions?: string[];
  /**
   * Agents on the other machines of this machine's group may start threads
   * here (`boite thread new --machine`), in its projects, as their own agent
   * would from this machine, and add its folders as projects (`boite projects
   * add --machine`). Each machine decides for itself. Missing reads as off.
   */
  groupThreads?: boolean;
  /**
   * The bots of the other machines of this machine's group may look after the
   * active projects here outside drafts: list their threads, read and
   * steer them, answer their questions, archive, stop or rename them, and hear
   * their events. Never delete them, decide tool permissions or change this
   * machine's settings. Turned off, every such access ends at once. Each
   * machine decides for itself. Missing reads as off.
   */
  groupBots?: boolean;
  /**
   * This machine and the others of its group that have it on run each other's
   * builds, through their fleets, each in a folder of its own. Turned off,
   * nothing comes or goes, and every open stream ends at once. Only a machine
   * with a fleet can. Each machine decides for itself. Missing reads as off.
   */
  groupBuilds?: boolean;
  /**
   * While this machine follows its group's settings home, what it keeps for
   * itself (`SyncKey`): each entry was changed here and the copy skips it.
   * Missing or empty: everything synced follows. Clients write it; the core
   * reads it to leave those keys out of `settings.follow`.
   */
  syncOverrides?: string[];
  /**
   * What `agents.create` does when a thread's agent calls it (`boite settings
   * bot create`): `ask` draws a card in that thread and creates nothing until
   * the owner approves it; `free` creates the bot at once, with full access.
   * Per machine, never synced. The core writes it at its first start: `ask` on
   * a new data directory, `free` on one that already held a journal. Missing
   * reads as `ask`.
   */
  agentBotCreation?: AgentBotCreation;
  /**
   * How far an ordinary thread's agent may list, search, read and message
   * other threads: `project` (its project on this machine), `machine` (every
   * project of this machine) or `group` (also the trusted machines). A
   * thread's own `CoordinationConfig` narrows inside it and never widens it.
   * Per machine, never synced. Written at the first start like
   * `agentBotCreation`: `project` on a new data directory, `group` on an
   * older one. Missing reads as `project`.
   */
  coordinationReach?: CoordinationReach;
  /**
   * Contacts (`docs/contacts.md`): the Contacts page, invitations, links to
   * other owners' Boites and what agents ask of them. True turns them on on
   * this machine; missing or false, they are off, as the admin policy's
   * `network.contacts: false` holds them, and the contacts already stored wait.
   * Per machine, never synced. The first start that knows it writes `false`,
   * or `true` on a data directory that already holds a contact.
   */
  contacts?: boolean;
}

/** From the shortest to the longest. */
export const ABSENCES = ['never', 'hour', 'six-hours', 'day', 'week', 'always'] as const;
export type Absence = (typeof ABSENCES)[number];

export const AGENT_BOT_CREATION = ['ask', 'free'] as const;
export type AgentBotCreation = (typeof AGENT_BOT_CREATION)[number];
/** From the narrowest to the widest. */
export const COORDINATION_REACH = ['project', 'machine', 'group'] as const;
export type CoordinationReach = (typeof COORDINATION_REACH)[number];

/** The two settings as a new data directory gets them, and as a missing key reads. */
export const CLOSED_AGENT_DEFAULTS = { agentBotCreation: 'ask', coordinationReach: 'project' } as const satisfies Pick<Settings, 'agentBotCreation' | 'coordinationReach'>;
/** What agents did before the two settings existed: written once on a data directory older than them. */
export const OPEN_AGENT_DEFAULTS = { agentBotCreation: 'free', coordinationReach: 'group' } as const satisfies Pick<Settings, 'agentBotCreation' | 'coordinationReach'>;

export function agentBotCreation(settings: Pick<Settings, 'agentBotCreation'>): AgentBotCreation {
  return settings.agentBotCreation ?? CLOSED_AGENT_DEFAULTS.agentBotCreation;
}

export function coordinationReach(settings: Pick<Settings, 'coordinationReach'>): CoordinationReach {
  return settings.coordinationReach ?? CLOSED_AGENT_DEFAULTS.coordinationReach;
}

/**
 * The keys of the two settings a stored settings object lacks, with the value
 * the first start writes: closed on a new data directory, open on one whose
 * journal existed before this start. Empty once both are stored, so a later
 * start, or a later default, never moves them.
 */
export function agentDefaultsToWrite(stored: unknown, journalExisted: boolean): Partial<Pick<Settings, 'agentBotCreation' | 'coordinationReach'>> {
  const held = typeof stored === 'object' && stored !== null ? stored as Partial<Settings> : {};
  const defaults = journalExisted ? OPEN_AGENT_DEFAULTS : CLOSED_AGENT_DEFAULTS;
  return {
    ...(held.agentBotCreation === undefined ? { agentBotCreation: defaults.agentBotCreation } : {}),
    ...(held.coordinationReach === undefined ? { coordinationReach: defaults.coordinationReach } : {}),
  };
}

/** Whether contacts are on in these settings: only an explicit `true`. */
export function contactsOn(settings: Pick<Settings, 'contacts'>): boolean {
  return settings.contacts === true;
}

/** The reason a refusal carries while the owner's switch holds contacts off. */
export const CONTACTS_OFF_REASON = 'contacts-off';

/** What a call refused by the switch says, and the way an agent asks the owner for it. */
export const CONTACTS_OFF_MESSAGE = 'contacts are off on this machine (Settings > Experiments in Nightly and Dev builds); ask the owner to turn them on with: boite settings request contacts true --why "<reason>"';

/**
 * The `contacts` key a stored settings object lacks, with the value the first
 * start writes: on where a contact is already stored, so a link in use keeps
 * working, off everywhere else. Empty once stored.
 */
export function contactsDefaultToWrite(stored: unknown, hasContacts: boolean): Partial<Pick<Settings, 'contacts'>> {
  const held = typeof stored === 'object' && stored !== null ? stored as Partial<Settings> : {};
  return held.contacts === undefined ? { contacts: hasContacts } : {};
}

/** What a refused agent reads: the setting that holds it back and the command that asks the owner to open it. */
export function reachRefusal(reach: CoordinationReach, wanted: 'machine' | 'group'): string {
  const scope = wanted === 'machine' ? 'another project of this machine' : 'another machine';
  return `the setting coordinationReach is ${JSON.stringify(reach)} on this machine, which keeps this thread from ${scope}; ask the owner to open it with: boite settings request coordinationReach ${wanted} --why "<reason>"`;
}

/** One starred model. Accounts are named by label: an id means nothing on another machine. */
export interface ModelFavorite {
  providerId: ProviderId;
  model: { id: string; name: string };
  /** The label of the account it was starred under. Missing: the account the picker uses for that provider. */
  account?: string;
}

/** The starred models, with the time they last changed. */
export interface ModelFavorites {
  /** Milliseconds since the epoch of the last change: between two lists, the later one wins. */
  at: number;
  /** At most `MODEL_FAVORITES_MAX`, each provider, model and account once. */
  items: ModelFavorite[];
}

export type WorktreeStorage =
  | { mode: 'project'; directory: string | null }
  | { mode: 'shared'; directory: string };

/**
 * What still keeps a put-away worktree: `uncommitted-changes`, tracked edits
 * and untracked files (ignored files such as `node_modules` are rebuilt, not
 * work); `any-local-files`, ignored files too.
 */
export const WORKTREE_KEEP_WHEN = ['uncommitted-changes', 'any-local-files'] as const;
export type WorktreeKeepWhen = (typeof WORKTREE_KEEP_WHEN)[number];

export interface StorageCleanup {
  worktreeKeepWhen: WorktreeKeepWhen;
  /**
   * Days without activity after which the clean worktree of a conversation
   * that is still open goes, its branch kept: the next message checks it out
   * again. 0 never.
   */
  worktreeIdleDays: number;
  /**
   * Absolute folders whose direct subfolders are scratch space (for instance
   * `~/projects/.temp`): one untouched for `scratchAfterDays` is deleted,
   * unless it holds uncommitted or unpushed git work or a running process.
   */
  scratchFolders: string[];
  /** Days a scratch folder stays after its last change. */
  scratchAfterDays: number;
  /** Names of subfolders of `scratchFolders` never deleted. */
  scratchKeep: string[];
}

export const DEFAULT_STORAGE_CLEANUP: StorageCleanup = {
  worktreeKeepWhen: 'uncommitted-changes',
  worktreeIdleDays: 14,
  scratchFolders: [],
  scratchAfterDays: 7,
  scratchKeep: [],
};

export const STORAGE_CLEANUP_LIMITS = { days: 3650, folders: 16, keep: 500, name: 255 } as const;

/** The settings with each missing field at its default. */
export function storageCleanupOf(settings: Pick<Settings, 'storageCleanup'>): StorageCleanup {
  return { ...DEFAULT_STORAGE_CLEANUP, ...settings.storageCleanup };
}

/** One provider's model, picked in Settings to write thread titles. */
export interface TitleModel {
  /** A provider whose summary says `titles`. */
  providerId: ProviderId;
  /** A model id that provider lists. */
  model: string;
}

export interface SettingsRpcMethods {
  /**
   * A settings card on the agent's thread (`boite settings request|open`),
   * asked without stopping like `questions.ask`, with `reason` as its text.
   * With `key` and `value` it proposes a change: refused for a key outside
   * `REQUESTABLE_SETTINGS` (naming them), a value `settings.set` would refuse,
   * the value already set, or a card already open on that key in the thread.
   * The card settles when the setting changes, through Apply or the page; the
   * agent reads `applied`, `changed` or `refuse`. With `page` it points at a
   * page and the agent reads `open` or `refuse`.
   */
  'settings.request': {
    params: SettingRequestParams;
    result: { questionId: RequestId; setting: SettingAsk };
  };

  'telemetry.state': { params: Record<string, never>; result: TelemetryState };
  /** countChoice reports this explicit Basic or Enhanced selection anonymously; Off is never reported. Missing: no choice report. */
  'telemetry.configure': { params: { mode: TelemetryState['mode']; countChoice?: boolean }; result: TelemetryState };
  'telemetry.export': { params: Record<string, never>; result: Record<string, unknown> };
  'telemetry.retryForget': { params: Record<string, never>; result: TelemetryState };
  /**
   * The settings in force. `stored` asks for them as saved: a core from
   * before cacheKeepalive, backgroundCompaction and deviceStream became
   * ordinary settings reads them as off in a Release, and the copy to a
   * following machine must not take that reading for a choice. A current
   * core reads nothing as off and answers the same either way.
   */
  'settings.get': { params: { stored?: boolean }; result: Settings };
  'settings.set': { params: Partial<Settings>; result: Settings };
  /**
   * One block of `boiteInstructions` changed on the edits the core holds now,
   * `text` null putting Boite's default back, so two windows saving different
   * blocks keep both. Reset all stays `settings.set` with an empty map.
   */
  'settings.boiteInstruction': { params: { id: string; text: string | null }; result: Settings };
  /**
   * The copy from the group's settings home (`Group.settingsHome`): only the
   * synced settings this machine does not keep (`syncOverrides`) at the moment
   * it writes, so a change saved here meanwhile from another window stays.
   * Comes with `features.settingsHome`. Owner only.
   */
  'settings.follow': { params: { patch: Partial<Settings> }; result: Settings };
  /**
   * The app says its language, the experiments it has on and the names it
   * gives settings, after each hello and on every change. Agents read them
   * from the app the user last used (`agent.settings`), and a card about an
   * experiment settles when that app reports it changed. `desktop` and
   * `desktopChosen` are what `client.desktopExperiments` last said in
   * `experiments` and `chosen`, null before any desktop app reported: a phone
   * follows the computer's switches from its first hello. A core from before
   * `desktopChosen` answers without it.
   */
  'client.preferences': { params: ClientPreferences; result: { ok: true; desktop: (ExperimentId | FinishedExperimentId)[] | null; desktopChosen?: (ExperimentId | FinishedExperimentId)[] | null } };
}

export interface SettingsRpcEvents {
  /** The whole settings object, as `settings.set` wrote it. */
  'settings.updated': Settings;
  /**
   * The experiments of the desktop app this core follows, once its report
   * changes them: the app on this machine's loopback, else the last desktop
   * app to report from elsewhere. `experiments` is what is in force in this
   * core's build (`effectiveExperiments`), which is what an app from before
   * the stages takes it for: a Release names no experiment there. `chosen`
   * is the list as that app chose it, not cut down: the device that follows
   * it keeps this one and reads it for the build that decides, so a Release
   * in between erases nobody's switches. Both also name every finished id
   * (`FINISHED_EXPERIMENT_IDS`), for an app from before its removal. A core from before `chosen` sends
   * `experiments` alone. Kept in memory, like the reports.
   */
  'client.desktopExperiments': { experiments: (ExperimentId | FinishedExperimentId)[]; chosen?: (ExperimentId | FinishedExperimentId)[] };
}
