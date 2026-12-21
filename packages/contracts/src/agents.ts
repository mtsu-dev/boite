import type { AgentWatch } from './agent-watch';
export type { AgentWatch, AgentWatchPullRequest } from './agent-watch';
import type { DelegationConfig, DelegationProfile, PermissionMode, RequestId } from './index';
import type { AgentNotify, AgentSettingApplyParams, AgentSettingAsk, AgentSettingRequestParams, AgentSettingsReading, AgentSettingsReadParams } from './agent-setting-requests';
import type { AgentRights } from './agent-rights.ts';
import type { AgentCreateApproveParams, AgentCreated, AgentCreateParams, AgentCreateResult } from './agent-create';
import type { AgentNotebook, AgentNotebookText, AgentRecallHit } from './agent-memory';
import type { AgentDomainsRpcMethods } from './agent-domains';
import type { AgentOpenItem, AgentOpenList, AgentTidyNote } from './agent-open';
import type { AgentMailbox, AgentMailFilter, AgentMailItem, AgentMailTriage } from './agent-mail';
import type { IncidentAction, IncidentPriority, IncidentStatus } from './incidents';

/**
 * A persistent agent is a thread with an identity. Its conversation is its own
 * thread (`AgentSession.threadId`), drawn and driven like any thread: the
 * user's messages are turns, the queue, steering, tool cards, questions,
 * permissions, subagents and the side panel all work there. What the agent adds
 * is a persona, a brain folder (AGENTS.md, MEMORY.md, skills/), a clock
 * (routines), a desk of the threads it runs or watches, and wakes: turns the
 * core starts on its thread when a routine is due or something happens in its
 * projects. A wake with nothing new answers with a single line
 * `[quiet] <what it checked>`; clients fold that turn and nothing is unread.
 */
export interface AgentRuntimeConfig {
  defaultRoute: AgentSelection;
  allowedRoutes: DelegationProfile[];
  subagents: DelegationConfig;
  /**
   * After a turn whose answer the user sees, a small subagent rewrites
   * MEMORY.md from what was asked and answered, off the agent's path: the next
   * turn never waits for it. On unless the owner turns it off.
   */
  autoMemory?: boolean;
  /**
   * Once a night, around 3 a.m. local time, a pass outside the conversation
   * tidies MEMORY.md, the open list and the notebooks from the day's
   * exchanges (`agents/tidy.ts`), silently. Runs only while `autoMemory` is
   * on too. On unless the owner turns it off.
   */
  nightlyTidy?: boolean;
  /**
   * Every project and desk fact wakes this bot. Default false: then only facts
   * about threads it started, was entrusted or watches (`boite mochi watch`), and
   * outside events (`agents.event`), wake it; the rest wait for its next routine.
   */
  eventWakes?: boolean;
  /**
   * The bot may register a folder of its machine as a project (`boite projects
   * add`), which is entrusted to it at once. Default false: the owner turns it
   * on, and a bot asks for it with a card like any of its settings.
   */
  addProjects?: boolean;
  /**
   * What the agent may spend in a day in API-equivalent dollars, counted from
   * local midnight: its turns and its children's (subagents, workflow steps,
   * memory pass), priced from usage the way `usage.history` prices them. Past
   * it, wakes are skipped with a line in its thread; its children and the
   * user's own messages still run. Null or missing: no cap.
   */
  dailyBudgetUsd?: number | null;
}
export interface AgentAccountGrant { accountId: string; agentIds: string[] | null }
export interface AgentBrain {
  /** The agent's brain folder: under the brain root the owner chose, else in the core's data directory. */
  path: string;
  instructions: string;
  memory: string;
  revision: string;
}
/** The size MEMORY.md is kept under: the memory pass consolidates to it, a turn reads at most this much. */
export const AGENT_MEMORY_MAX = 16_000;
/** Routines one agent may hold; a save past it is refused with the count. */
export const AGENT_ROUTINES_MAX = 50;
/** A routine's name and prompt, in characters. */
export const AGENT_ROUTINE_NAME_MAX = 80;
export const AGENT_ROUTINE_PROMPT_MAX = 4000;
/** A routine's check command, in characters. */
export const AGENT_ROUTINE_CHECK_MAX = 2000;
/** The handoff note `agents.session.new` carries into a mochi's next conversation, in characters. */
export const AGENT_HANDOFF_MAX = 4000;
/**
 * A daily schedule with `days` runs only on those weekdays, numbered 0 (Sunday) to 6 in
 * its timezone. Absent means every day; the core drops a list of all seven.
 */
export type AgentSchedule =
  | { kind: 'once'; at: number }
  | { kind: 'interval'; everyMinutes: number }
  | { kind: 'daily'; time: string; timezone: string; days?: number[] }
  /** Months without this day are skipped. */
  | { kind: 'monthly'; day: number; time: string; timezone: string }
  /** Invalid dates in a year (February 29) are skipped. */
  | { kind: 'yearly'; month: number; day: number; time: string; timezone: string };
export interface AgentRoutine extends AgentRecord {
  agentId: string;
  name: string;
  prompt: string;
  schedule: AgentSchedule;
  enabled: boolean;
  nextAt: number | null;
  /** The turn the last occurrence started on the agent's thread. */
  lastTurnId: string | null;
  lastScheduledAt: number | null;
  /**
   * How the last occurrence ended: `quiet` when it had nothing for the user,
   * `skipped` when the budget or a pause held it, `nothing` when its check
   * printed nothing new and no turn started. A failed occurrence never
   * blocks the next one; only one still queued or running does.
   */
  lastOutcome?: 'done' | 'quiet' | 'error' | 'stopped' | 'skipped' | 'nothing' | null;
  /**
   * A shell command the core runs in the agent's folder each time the routine
   * comes due, before any turn: the agent wakes only when it prints something
   * it did not print the time before, or fails in a new way, and reads that
   * output with the prompt. An occurrence with nothing new costs no turn. Run
   * now skips it. The owner sets it; the agent itself only while its thread
   * runs with full access, since the command runs without a permission card.
   * Null or missing: every occurrence wakes the agent.
   */
  check?: string | null;
  /** A print of what the check last showed the agent, so the same output does not wake it twice; null once it printed nothing. */
  checkSeen?: string | null;
  /**
   * How many occurrences in a row ended in `[quiet]`; a turn that spoke sets it
   * back to 0, and so does a new check. Missing on routines saved before it.
   */
  quietRun?: number;
  /**
   * A routine Boite ships: `morning` is the morning brief, on by default for a
   * new mochi (`AGENT_MORNING_PROMPT`). One of a kind per mochi. Only the
   * owner gives the mark, when creating the routine; every later save keeps
   * it. Its name, prompt and schedule edit like any routine's. Missing on the
   * mochi's own routines.
   */
  builtin?: 'morning';
  /**
   * The routine runs apart (`agents/apart.ts`): when it comes due, after its
   * check, a pass with a fresh context prepares it below the mochi's thread
   * and the mochi's conversation hears only what the pass found, once, as an
   * event. A pass that finds nothing leaves nothing there. Each pass writes a
   * checkpoint the next one reads (`AgentCheckpoint`). A morning brief Boite
   * creates runs apart; missing or false: the routine wakes the conversation.
   */
  apart?: boolean;
}

/**
 * What one pass of a routine run apart left in the mochi's brain, under
 * `runs/<routine-id>/`: its summary, findings, what it checked and what it
 * could not, where the next pass resumes. `text` is missing from a listing of
 * every routine, which names the last checkpoint of each.
 */
export interface AgentCheckpoint {
  routineId: string;
  /** The routine's name, or null once it was removed. */
  routineName: string | null;
  path: string;
  at: number;
  /** A failed pass writes none: the next one resumes from the last that ended well. */
  outcome: 'quiet' | 'finding';
  text?: string;
}

/** The local time a new mochi's morning brief runs at. */
export const AGENT_MORNING_TIME = '09:00';
/** The name and prompt of the morning brief Boite gives a new mochi (`AgentRoutine.builtin`). */
export const AGENT_MORNING_NAME = 'Morning brief';
export const AGENT_MORNING_PROMPT = 'Morning brief: at most three short lines, in the user\'s language. "For you": start with overdue items, deadlines today, decisions and blockers. '
  + '"Moved": what changed since yesterday in your projects (pull requests, threads, CI), from `boite threads` and your desk. "I suggest": one action. '
  + 'Check what you name. If nothing waits and nothing moved, reply with only `[quiet] <what you checked>`.';
/**
 * How a mochi marks something useful it found by itself, unasked: the first
 * line of its message opens with this, then what it found. The core reads it
 * at the start of any line of a routine's or an event's final text block, in
 * any case, and lets one such finding a day go unanswered (`agents/routines.ts`).
 */
export const AGENT_SPOTTED_MARK = '[spotted]';
/** Whether a final text block carries a finding (`AGENT_SPOTTED_MARK` at the start of one of its lines). */
export function spottedText(text: string): boolean {
  return text.split('\n').some(line => line.trim().toLowerCase().startsWith(AGENT_SPOTTED_MARK));
}

/** A mochi's morning brief among routines, or undefined when it has none. */
export function agentMorningRoutine<R extends Pick<AgentRoutine, 'agentId' | 'builtin'>>(routines: Iterable<R>, agentId: string): R | undefined {
  for (const routine of routines) if (routine.agentId === agentId && routine.builtin === 'morning') return routine;
  return undefined;
}

/** The time a morning brief runs at, or null when there is none or it is off: what a `morningBrief` card compares. */
export function agentMorningTime(routine: Pick<AgentRoutine, 'enabled' | 'schedule'> | undefined): string | null {
  return routine?.enabled === true && routine.schedule.kind === 'daily' ? routine.schedule.time : null;
}

export const AGENT_TRIGGERS_MAX = 50;
export const AGENT_TRIGGER_WEBHOOK_ROUTE = '/hooks/mochi/';
export const AGENT_TRIGGER_PR_EVENTS = ['ci_failed', 'review_requested', 'changes_requested', 'conflict', 'merged'] as const;
export type AgentTriggerPrEvent = typeof AGENT_TRIGGER_PR_EVENTS[number];
export type AgentTriggerSource =
  | { kind: 'webhook' }
  | { kind: 'file'; projectId: string; patterns: string[]; debounceMs: number }
  | { kind: 'pr'; projectId: string; events: AgentTriggerPrEvent[] }
  /** New mail in one of the mochi's mailboxes (agent-mail.ts); `triage`: a model of its own reads each mail first. */
  | { kind: 'mail'; mailboxId: string; filter: AgentMailFilter; triage?: AgentMailTriage }
  /**
   * A change in the incident register of a granted project (incidents.ts, `incidents.changed`), while the
   * `incidents` experiment is on. `criticalOnly`: only changes that raise a P0 or P1 (`critical: true`).
   */
  | { kind: 'incidents'; projectId: string; criticalOnly: boolean };
/** At most this many incidents ride one wake; the rest are counted in `more`. */
export const AGENT_TRIGGER_INCIDENTS_PER_WAKE = 20;
/**
 * One incident change as a wake quotes it: numbers and enums only. Title and body are
 * free text an agent or a device wrote, so they never enter the prompt; the mochi reads
 * them with `boite incidents show <id> --project <projectId>`, as tool output.
 */
export interface AgentTriggerIncident {
  id: number;
  change: IncidentAction;
  status: IncidentStatus;
  priority: IncidentPriority;
  critical: boolean;
}
export type AgentTriggerEvent =
  | { kind: 'webhook'; summary: string; eventName?: string }
  | { kind: 'file'; paths: string[]; more?: number }
  | { kind: 'pr'; events: AgentTriggerPrEvent[]; url: string; additional?: { events: AgentTriggerPrEvent[]; url: string }[] }
  /** more: mails past the first ones, which the next wake brings. */
  | { kind: 'mail'; mails: AgentMailItem[]; more?: number }
  /** more: changes past `AGENT_TRIGGER_INCIDENTS_PER_WAKE` while the wake waited; `incidents.list` has them all. */
  | { kind: 'incidents'; projectId: string; incidents: AgentTriggerIncident[]; more?: number };
export interface AgentTriggerConfig {
  agentId: string;
  name: string;
  prompt: string;
  enabled: boolean;
  cooldownSeconds: number;
  source: AgentTriggerSource;
}
export interface AgentTrigger extends AgentRecord, AgentTriggerConfig {
  /** The record revision of the last config save. Older records use their current revision. */
  configRevision?: number;
  hasSecret: boolean;
  webhookPath: string | null;
  /** An enabled file trigger could not watch its project and will retry. */
  watchUnavailable?: true;
  /** Why a file trigger could not be watched when more specific than a missing folder. */
  watchUnavailableReason?: 'limit';
  lastFiredAt: number | null;
  lastOutcome: 'fired' | 'queued' | 'skipped' | 'error' | null;
  /** When `lastOutcome` was recorded, including queued, skipped or failed attempts. */
  lastOutcomeAt?: number | null;
}

/** At most this many remote accesses per mochi. */
export const AGENT_REMOTE_ACCESSES_MAX = 4;
/** Where an outside agent reaches a mochi over MCP: this, then the access id. */
export const AGENT_REMOTE_ROUTE = '/mcp/mochi/';
export const AGENT_REMOTE_ID = /^agt_remote_[0-9a-z]{20}$/;
export const AGENT_REMOTE_NAME_MAX = 40;
/** The text of a `boite mochi notice`, in characters. */
export const AGENT_REMOTE_NOTICE_MAX = 2000;
/**
 * How the last call or notice of a remote access went. `refused`: Boite
 * turned it away (a bad token, a rate limit, an address it may not post to);
 * `failed`: it went out and did not land. `status` is the HTTP status when
 * there was one.
 */
export interface AgentRemoteOutcome {
  at: number;
  outcome: 'ok' | 'refused' | 'failed';
  status?: number;
}
export interface AgentRemoteNotify {
  /** The outside agent's webhook URL, or null for no notice. */
  url: string | null;
  /** A header line is stored for the notices (owner-only file). */
  hasHeader: boolean;
  /** A notice goes out when a turn started by `send_to_mochi` ends. */
  onReply: boolean;
}
/**
 * An outside agent's way into one mochi over MCP (`/mcp/mochi/<id>`), with
 * the webhook Boite wakes it back with. Its token and notify header live in
 * an owner-only file, never in a record or an event.
 */
export interface AgentRemoteAccess extends AgentRecord {
  agentId: string;
  /** What the mochi calls it, 1 to `AGENT_REMOTE_NAME_MAX` characters. */
  name: string;
  enabled: boolean;
  /** The revision its last save wrote; a later call or notice stamp moves `revision` alone. */
  configRevision?: number;
  /** `/mcp/mochi/<id>`, below the core's public address. */
  endpointPath: string;
  notify: AgentRemoteNotify;
  lastCall: AgentRemoteOutcome | null;
  lastNotice: AgentRemoteOutcome | null;
  hasToken: boolean;
}
/**
 * A save of a remote access. `notifyHeader`: one header line as the outside
 * service shows it (`Authorization: Bearer abc`), null to remove it, left out
 * to keep the stored one.
 */
export interface AgentRemoteAccessConfig {
  agentId: string;
  name: string;
  enabled: boolean;
  notifyUrl: string | null;
  notifyHeader?: string | null;
  onReply: boolean;
}

/** How long a single-date routine stays listed once it ran, then the core removes it. */
export const AGENT_ONCE_KEPT_MS = 7 * 86_400_000;
/**
 * A single-date routine whose date passed: it ran, was skipped or its check
 * found nothing. It leaves the mochi's context block and the routine count,
 * and goes `AGENT_ONCE_KEPT_MS` after `lastScheduledAt`.
 */
export function spentAgentRoutine(routine: Pick<AgentRoutine, 'schedule' | 'nextAt' | 'lastScheduledAt'>): boolean {
  return routine.schedule.kind === 'once' && routine.nextAt === null && routine.lastScheduledAt !== null;
}

/** Stable identities are independent of provider processes and native sessions. */
export interface AgentRecord {
  id: string;
  revision: number;
  createdAt: number;
  updatedAt: number;
}
export interface AgentSelection {
  providerId: string;
  accountId: string;
  model: string | null;
  effort: string | null;
  permissionMode: PermissionMode;
}
export interface AgentProfile extends AgentRecord {
  name: string;
  domain: string;
  instructions: string;
  avatar: string;
  selection: AgentSelection;
  /** Paused: no wakes, the user can still write to it. Archived: its thread is read-only. */
  status: 'active' | 'paused' | 'archived';
  /**
   * Projects the owner entrusted to this agent. It reads their threads, starts,
   * steers, archives, moves and stops them, answers their questions, and is
   * woken when one it runs ends, fails, asks, waits on a permission or stalls.
   */
  projectIds?: string[];
  /**
   * A bot Boite ships rather than one the owner wrote. `contacts` is the
   * Contacts bot: the one thread that sends, receives and settles every
   * request between this owner's agents and a contact's (docs/internals/contacts.md).
   * Its `domain` and `instructions` are the core's and refuse an edit; its
   * name, robot, route and pause stay the owner's. It is never archived,
   * only reset (`agents.builtin.reset`). Missing on an owner's bot.
   */
  builtin?: AgentBuiltin;
  /**
   * Kept at the top of the bots list, on every client, and through a move to
   * another machine. A save that omits it keeps the bot's previous choice, so
   * a client that predates it never unpins one; `false` unpins. Missing on a
   * bot never pinned.
   */
  pinned?: boolean;
  /**
   * When it writes to the user on its own (`AGENT_NOTIFY`): `when-needed`,
   * missing on the profile, when the user must act, decide or read what they
   * asked for; `each-step` after each wake that moved something;
   * `morning-only` in its morning brief alone. Its context block says so. A
   * save that omits it keeps it.
   */
  notify?: AgentNotify;
  /**
   * How often its watching routines, those with a check, run, in minutes
   * (`AGENT_WATCH_MINUTES`): its context block says so and it keeps them at
   * that pace. Missing: each keeps its own. A save that omits it keeps it;
   * null clears it, and a stored profile never holds null.
   */
  watchMinutes?: number | null;
  /**
   * What it does alone, shows on a decision card and waits for, and never
   * does (`AgentRights`): instructions its context block carries. Only the
   * owner writes them; a card may add one line to `alone`. A save that omits
   * it keeps it; null or three empty lists clear it. A new mochi whose
   * creation names none starts from `AGENT_RIGHTS_PROPOSED`; one made before
   * has none until the owner writes them.
   */
  rights?: AgentRights | null;
}
export interface AgentMoveParams { agentId: string; machine: string; requestId?: string }
export interface AgentMoveResult {
  agentId: string;
  /** The target's core id. */
  machine: string;
  /** The bot's new thread on the target. */
  threadId: string;
  /** Its projects as the target holds them: local ids, or `<core-id>/<project-id>` for another machine's. */
  projectIds: string[];
  /** Those of the machine it left: they work while that machine keeps `groupBots` on. */
  groupProjects: string[];
}
/**
 * A move the owner asked while the bot worked (`agents.move.queue`): it runs
 * once the bot's thread and every thread below it are idle, and the bot's
 * routines, events and facts wait until then.
 */
export interface AgentQueuedMove {
  agentId: string;
  /** The target's core id. */
  machine: string;
  /** The `requestId` the move runs with: a retry by hand with it finishes that move rather than making a second bot. */
  requestId: string;
  /** When it was asked. */
  at: number;
}
/**
 * What the brain files a target older than `features.botMoveBrain` takes
 * (AGENTS.md, MEMORY.md and its archive) may weigh together, in UTF-8 bytes:
 * they ride in the move's payload itself, and that target refuses more. The
 * core and the fake client refuse past it before anything moves.
 */
export const MOVE_BRAIN_MAX = 96_000;
/** The entries one look at work folders reads (`WorkFolderCount`): files, folders and links together, a merge's folders summed. */
export const WORK_FOLDER_COUNT_MAX = 20_000;
/**
 * A mochi's work folder (`agent-workspaces/<id>/agent-<id>` under the data
 * folder), where its thread runs, its tools write and its routines' commands
 * run: it stays on its machine when the mochi moves or merges. Read without
 * following a link: `files` counts every entry but folders, a link as one file,
 * `bytes` the size of its plain files. `more`: the look stopped after
 * `WORK_FOLDER_COUNT_MAX` entries with more to read, so both are floors.
 */
export interface WorkFolderCount { files: number; bytes: number; more: boolean }

/**
 * What a move of a mochi would take and leave (`agents.move.preview`), for the
 * confirmation the owner reads before the click. Nothing is written.
 */
export interface AgentMovePreview {
  /** Up to three titles for the source owner. The destination receives only the count in left. */
  threadTitles?: string[];
  /**
   * Its brain folder, which goes whole and byte for byte to a machine with
   * `features.botMoveBrain`: every file, counted by kind. `files` and `bytes`
   * count all of them; `notebooks` the notebooks of `notebooks/`, `skills` the
   * skills of `skills/`, `openItems` the items of its open list, `runs` the
   * checkpoints of routines run apart, `others` any other file.
   */
  brain: { files: number; bytes: number; notebooks: number; skills: number; openItems: number; runs: number; others: number };
  /**
   * True when the brain holds only `AGENTS.md`, `MEMORY.md` and
   * `memories-archive.md`: a machine without `features.botMoveBrain` takes it
   * whole too. False: such a machine refuses it.
   */
  plain: boolean;
  /**
   * What does not go with it, by kind; zero or false when it has none.
   * `triggers` and `mailboxes` are removed on this machine (the mailboxes'
   * access revoked); `connectors` are the connector choices of this machine,
   * the target's own apply there; `decisions` the decision cards it kept;
   * `threads` the threads on its desk (started, followed or entrusted here);
   * `grants` the account grants that name it; `picture` its imported picture
   * when too large to travel; `merged` the names of the mochis it was made of
   * while its merge may still be undone here, which the move ends;
   * `messages` the messages of its conversation older than the excerpts that go.
   * `workFolder`: its work folder, which stays here, with its path on this
   * machine; absent when it is missing or holds no file. `checks`: the names
   * of its routines that run a command (`check`), which go with it and run
   * there in a new, empty work folder. Both absent from an older core.
   */
  left: {
    triggers: number; mailboxes: number; connectors: number; decisions: number; threads: number; grants: number; picture: boolean; merged: string[]; messages: number;
    workFolder?: WorkFolderCount & { path: string }; checks?: string[];
    /** Its remote accesses, removed with their tokens; absent from an older core. */
    remote?: number;
  };
  /** Why the brain cannot go as it is, naming the file, or null: a file or the whole past the caps, a link, a name the target cannot write. */
  problem: string | null;
}
/**
 * Why a mochi cannot join a merge now (`agents.merge.preview`): a built-in
 * one; one at work, its thread or one below it running or queued; one a
 * question, a decision card or a permission waits on, which archiving would
 * drop; or one moving to another machine or waiting to.
 */
export const AGENT_MERGE_BLOCKS = ['builtin', 'busy', 'waiting', 'moving'] as const;
export type AgentMergeBlock = typeof AGENT_MERGE_BLOCKS[number];
/** Permission modes from the strictest: a merged mochi runs in the strictest of theirs. */
export const PERMISSION_MODE_STRICTNESS: Readonly<Record<PermissionMode, number>> = { plan: 0, dontAsk: 1, default: 2, acceptEdits: 3, bypassPermissions: 4, yolo: 5 };
export function strictestPermissionMode(modes: readonly PermissionMode[]): PermissionMode {
  const rank = (mode: PermissionMode) => PERMISSION_MODE_STRICTNESS[mode] ?? PERMISSION_MODE_STRICTNESS.default;
  return modes.reduce((best, mode) => rank(mode) < rank(best) ? mode : best, modes[0] ?? 'default');
}
/** A mochi of this machine as the merge screen lists it. */
export interface AgentMergeCandidate {
  agentId: string;
  name: string;
  domain: string;
  avatar: string;
  status: 'active' | 'paused';
  /** Characters of its MEMORY.md and notebooks. */
  memory: number;
  /** Why it cannot be checked now; null when it can. */
  blocked: AgentMergeBlock | null;
}
/**
 * What refuses a merge as checked, before anything is written: a rights list
 * past `AGENT_RIGHTS_LINES_MAX` lines, more notebooks than a mochi keeps,
 * more skills than its context lists, more routines, triggers, mailboxes or
 * projects than a mochi holds, or brain rules (AGENTS.md) past what a turn
 * reads even once each one's rules went to its notebook (`rules`, which an
 * older core also sends for rules that a newer one moves to the notebooks).
 */
export type AgentMergeProblem =
  | { kind: 'rights'; list: 'alone' | 'ask' | 'never'; lines: number; max: number }
  | { kind: 'notebooks' | 'skills' | 'routines' | 'triggers' | 'mailboxes' | 'projects'; count: number; max: number }
  | { kind: 'rules'; characters: number; max: number };
/** The merge of the checked mochis, as it would go now. */
export interface AgentMergePlan {
  /** The checked mochis, `into` first. */
  agentIds: string[];
  /** The mochi whose face, route, account and ways of writing the merged one takes: the one whose menu opened the screen. */
  into: string;
  /** The notebooks of the merged mochi: one per old mochi, named after it, then each one's own, prefixed with its name where two share one. */
  notebooks: { name: string; from: string; characters: number }[];
  projects: number;
  routines: number;
  /** Triggers that follow, each with its address and secret unchanged. */
  triggers: number;
  /** Threads its desk takes over: those the old mochis started, follow or were entrusted. */
  threads: number;
  /** Names of the connectors linked to one of them, which the merged mochi keeps. */
  connectors: string[];
  /** Its daily budget: the sum of theirs, or null when one of them had no cap. */
  budgetUsd: number | null;
  /**
   * Its brain rules (`AGENTS.md`): `characters` as it would be written, `max`
   * what a turn reads of it, `shared` the marked blocks and sections several
   * of them held word for word, kept once. `split`: their rules together pass
   * `max`, so each one's rules go whole to the notebook of its domain (a
   * Brain rules section) and `AGENTS.md` keeps Boite's start, the shared
   * parts and one line per domain saying where its rules are. Absent from an
   * older core, whose plan has a `rules` problem instead.
   */
  rules?: { characters: number; max: number; shared: number; split: boolean };
  /**
   * The old mochis' work folders, which stay where they are while the merged
   * mochi starts in an empty one of its own: summed over those holding a file,
   * `mochis` how many, read within one `WORK_FOLDER_COUNT_MAX`. Absent when
   * none holds one, or from an older core.
   */
  workFolders?: WorkFolderCount & { mochis: number };
  /** How many of the routines it keeps run a command (`check`), which runs in its new folder from then on. Absent when none, or from an older core. */
  checks?: number;
  /** Empty when the merge may go. */
  problems: AgentMergeProblem[];
}
export interface AgentMergePreview {
  /** Every unarchived mochi of this machine, in the sidebar's order. */
  candidates: AgentMergeCandidate[];
  /** The plan for the checked mochis; null with fewer than two that may join. */
  plan: AgentMergePlan | null;
}
export interface AgentMergeParams {
  /** Two or more mochis of this machine. */
  agentIds: string[];
  /** One of them: see `AgentMergePlan.into`. */
  into: string;
  /** The merged mochi's name. */
  name: string;
  requestId?: string;
}
export interface AgentMergeResult {
  agentId: string;
  threadId: string;
  name: string;
  /** The names of the mochis it took over, `into` first. */
  from: string[];
}
/** Why `agents.merge.undo` refuses now: an old mochi was deleted or restored by hand, the merged one was merged again, or it is at work or waits on the user. */
export const AGENT_MERGE_UNDO_BLOCKS = ['gone', 'restored', 'merged-again', 'busy'] as const;
export type AgentMergeUndoBlock = typeof AGENT_MERGE_UNDO_BLOCKS[number];
/** On a merged mochi's status until its merge is undone. */
export interface AgentMergeInfo {
  at: number;
  from: { agentId: string; name: string }[];
  /** Why it cannot be undone now; null when it can. */
  undo: AgentMergeUndoBlock | null;
}
/** The bots Boite ships. One of each per core at most. */
export const AGENT_BUILTINS = ['contacts'] as const;
export type AgentBuiltin = typeof AGENT_BUILTINS[number];
/** The agent's own thread. One per agent, created with it. */
export interface AgentSession extends AgentRecord {
  agentId: string;
  threadId: string;
}
/**
 * An ordinary thread the owner handed to a persistent agent. The thread keeps
 * its own model and session; the agent's name and instructions join its turns
 * and a goal keeps it working. It sits on the agent's desk, and its outcome
 * wakes the agent. One agent per thread; entrusting again replaces it.
 */
export interface AgentEntrustment {
  threadId: string;
  agentId: string;
  /** The goal the thread works toward. */
  objective: string;
  at: number;
}
/** How an agent stands, for its row, header and desk. */
export interface AgentStatus {
  agentId: string;
  threadId: string | null;
  state: 'working' | 'queued' | 'waiting' | 'idle' | 'paused' | 'archived' | 'error';
  /** The step it is on while working, in a few words (the running tool's title), else null. */
  activity: string | null;
  /** Why it cannot run (its provider or account is gone or its provider turned off, its model left the catalog), else null. While its provider is off its wakes wait: they run once it is back or the bot moves to another model. */
  problem: string | null;
  /** The next routine occurrence, when one is scheduled. */
  nextWake: { at: number; routineId: string; label: string } | null;
  /** Unread turns of its thread on this core, the way the thread list counts them. */
  unread: number;
  /** The last answer it gave the user (not a quiet one), for its row. */
  last: { text: string; at: number } | null;
  /**
   * Its own turns since local midnight. `costUsd` is what its daily budget
   * counts: priced from usage the way `usage.history` prices it, its
   * subagents, workflow steps and memory pass included.
   */
  today: { turns: number; wakes: number; quiet: number; costUsd: number };
  /**
   * Its last memory pass: `threadId` is the core's own child conversation that
   * ran it, housekeeping clients leave out of subagent lists and notification
   * gates; `summary` says in one line what changed in MEMORY.md. Null before
   * the first pass.
   */
  memory?: { threadId: string; status: 'running' | 'done' | 'unchanged' | 'error'; summary: string | null; at: number } | null;
  /**
   * The passes of its routines run apart that are at work now
   * (`AgentRoutine.apart`): `threadId` is the core's own child conversation,
   * which clients leave out of subagent lists and notification gates as they
   * do a memory pass. Missing when none runs.
   */
  passes?: { threadId: string; routineId: string; startedAt: number }[];
  /** The move waiting for its turn to end (`agents.move.queue`); null or missing when none waits. */
  leaving?: AgentQueuedMove | null;
  /** The mochis it was merged from, while `agents.merge.undo` may put them back; missing otherwise. */
  merged?: AgentMergeInfo | null;
}
export interface AgentsSnapshot {
  revision: number;
  profiles: AgentProfile[];
  sessions: AgentSession[];
  routines: AgentRoutine[];
  /** Absent when connected to a core predating event triggers. */
  triggers?: AgentTrigger[];
  /** Absent when connected to a core predating Mail triggers. */
  mailboxes?: AgentMailbox[];
  /** Absent when connected to a core predating Remote access. A mochi reads its own, its notify URLs cut to their origin. */
  remoteAccesses?: AgentRemoteAccess[];
  status: AgentStatus[];
  /** Every agent's desk, open threads first, then the newest settled ones. */
  watches: AgentWatch[];
  accountGrants: AgentAccountGrant[];
  /** `paused` holds every wake on this core. */
  limits: { paused: boolean };
  entrusted: AgentEntrustment[];
  brainRoot: AgentBrainRoot;
}
/**
 * The folder every agent's brain lives under. `custom` is false for the
 * default, a folder per agent in the core's data directory; a chosen root
 * holds one folder per agent, named after it when it was first placed there.
 */
export interface AgentBrainRoot { path: string; custom: boolean }
export type AgentDraft<T extends AgentRecord> = Omit<T, keyof AgentRecord>;
export type AgentSave<T extends AgentRecord> = { id?: string; expectedRevision?: number; value: AgentDraft<T> };
export interface AgentsRpcMethods extends AgentDomainsRpcMethods {
  /**
   * `desk` narrows `watches` to one agent's desk, or to none with null: the
   * Agents page asks only the open agent's. Absent: every desk it may read.
   * An agent's own thread always reads its own desk.
   */
  'agents.snapshot': { params: { threadId?: string; desk?: string | null }; result: AgentsSnapshot };
  /**
   * Creates or edits an identity. Creating one creates its thread and starts a
   * first turn there: it introduces itself and schedules what its instructions
   * call for. Editing the instructions wakes it once to review its routines.
   */
  'agents.profile.save': { params: AgentSave<AgentProfile>; result: AgentProfile };
  /**
   * Stores a picture the owner imported for a bot, as a `data:` URL of a PNG,
   * JPEG, WebP or GIF of at most `AGENT_PICTURE_MAX_BYTES`. Returns the avatar
   * that names it (`img:<hash>`), which `agents.profile.save` then takes like a
   * robot code. The same bytes give the same avatar. An agent names its own
   * thread (`threadId`), as every agent call does; the owner needs none.
   */
  'agents.picture.put': { params: { dataUrl: string; threadId?: string }; result: { avatar: string } };
  /** The bytes of an imported picture as a `data:` URL, for the client that draws it. */
  'agents.picture.get': { params: { avatar: string }; result: { dataUrl: string } };
  /**
   * A thread dresses a bot at once, with no card (`boite settings mochi picture`):
   * the bot whose conversation it is, or `agent` by id or name. `avatar` is
   * what `agents.settings.request` takes for the key `avatar`: an `img:` picture
   * this machine holds, a robot code, one or two characters, or "" for the
   * robot its id draws. Returns the saved profile.
   */
  'agents.avatar.set': { params: { threadId: string; agent?: string; avatar: string }; result: AgentProfile };
  /**
   * A thread creates a bot the user asked for (`boite settings mochi create`),
   * as `agents.profile.save` creates one from the Bots page, with full access.
   * The model resolves as for `boite delegate`; omitted, the bot runs on the
   * calling thread's own route. Refused for a name a bot already holds, an
   * unknown model or project, or drafts.
   */
  'agents.create': { params: AgentCreateParams; result: AgentCreateResult };
  /** The owner approves a bot card: the bot is created as `agents.create` would have, checked again, and the card settles. Owner only. */
  'agents.create.approve': { params: AgentCreateApproveParams; result: AgentCreated };
  /**
   * The built-in bot of `kind` on this core, created when it is missing (the
   * Contacts switch turned on): its name, robot and route come filled in, its
   * thread starts with its introduction. Calling it again returns the same
   * bot, paused or not. `selection` picks its route and `name` its name on
   * creation only: the client names it in the language it speaks
   * (Operator, Standardiste). Owner only.
   */
  'agents.builtin.ensure': { params: { kind: AgentBuiltin; name?: string; selection?: AgentSelection }; result: AgentProfile };
  /**
   * A built-in bot back to how Boite ships it: default name, robot and route
   * (model, effort, permission mode), active again, its memory emptied, its
   * routines removed and a new thread, the old one archived. `selection`
   * replaces the default route; `name` is the
   * default name in the client's language. Owner only.
   */
  'agents.builtin.reset': { params: { agentId: string; name?: string; selection?: AgentSelection }; result: AgentProfile };
  /**
   * Moves a bot to another machine of the owner's group (`features.botMove`
   * there): its profile, its whole brain folder (`features.botMoveBrain`
   * there; a machine without it takes a brain of the three files only),
   * routines, the end of its conversation and
   * the facts waiting for it. The other machine creates it first; then this one
   * archives the old thread with a line naming where it went and removes the
   * bot. `machine` is the target's core id, a prefix of it or its name.
   * `requestId` makes a retry return the same result. Refused for this machine,
   * an unknown member, a turn in flight (`reason: 'turn-in-flight'`) and a
   * target without a signed-in account. Owner only.
   */
  'agents.move': { params: AgentMoveParams; result: AgentMoveResult };
  /**
   * What `agents.move` would take and leave now (`features.botMoveBrain`):
   * the brain counted by kind, what does not follow, and why the brain cannot
   * go when it cannot. `machine`, a member as `agents.move` names it, checks
   * the brain's file names against that machine's system; without it, against
   * the strictest. Writes nothing. Owner only.
   */
  'agents.move.preview': { params: { agentId: string; machine?: string }; result: AgentMovePreview };
  /**
   * `agents.move` once the bot is idle, for a bot at work (`features.botMoveQueue`).
   *
   * - **Now:** the same checks as `agents.move` (member, archived); then
   *   the move waits in `AgentStatus.leaving`.
   * - **While it waits:** the bot's routines, events and facts are held. The
   *   owner's messages and the letters it receives (its sub-threads' answers)
   *   still run, and the move waits for them too.
   * - **Start:** at the first scheduler pass that finds its thread and every
   *   thread below it idle, at once for an idle bot.
   * - **Failure:** a refusal leaves a line in the bot's thread, and the bot
   *   stays. A target that did not answer may hold the bot already: a line
   *   says so, and the move tries again with the same `requestId` until it
   *   ends or the owner cancels it.
   * - **One per bot:** asking again replaces it.
   *
   * Owner only.
   */
  'agents.move.queue': { params: AgentMoveParams; result: AgentQueuedMove };
  /** Drops the move `agents.move.queue` keeps for this bot: false when none waits, or once it started. Owner only. */
  'agents.move.cancel': { params: { agentId: string }; result: { cancelled: boolean } };
  /**
   * The merge screen: every unarchived mochi of this machine with why one
   * cannot join, and what merging `agentIds` would give, refusals included.
   * Writes nothing. `into` defaults to the first of `agentIds`. Owner only.
   */
  'agents.merge.preview': { params: { agentIds: string[]; into?: string }; result: AgentMergePreview };
  /**
   * Merges two or more mochis of this machine into a new one, all or nothing
   * (`docs/internals/mochis.md`, Merging mochis): a short map for memory, one
   * notebook per old mochi, their notebooks, open items, skills, projects,
   * routines, triggers, desk and connectors; the strictest of their
   * rights. The old ones are archived with everything they held, for
   * `agents.merge.undo`. Refused for a blocked mochi (`AgentMergeBlock`) or a
   * plan with problems. Owner only.
   */
  'agents.merge': { params: AgentMergeParams; result: AgentMergeResult };
  /**
   * Puts the merged mochis back as they were (status, triggers, entrusted
   * threads) and archives the merged one with its brain and
   * conversation. Refused with `AgentMergeUndoBlock` as `reason`. Owner only.
   */
  'agents.merge.undo': { params: { agentId: string; requestId?: string }; result: { agentIds: string[] } };
  /** The agent's thread, created again if it was lost. */
  'agents.open': { params: { agentId: string }; result: { threadId: string } };
  'agents.runtime.get': { params: { agentId: string }; result: AgentRuntimeConfig };
  'agents.runtime.configure': { params: { agentId: string; expectedRevision: number; config: AgentRuntimeConfig }; result: AgentProfile };
  'agents.accounts.set': { params: { grants: AgentAccountGrant[] }; result: AgentAccountGrant[] };
  /** `threadId`: an agent reads its own brain from its thread (`boite mochi memory`). */
  'agents.brain.get': { params: { agentId: string; threadId?: string }; result: AgentBrain };
  'agents.brain.save': { params: { agentId: string; expectedRevision: string; instructions: string; memory: string }; result: AgentBrain };
  /**
   * Choose the folder agents' brains live under, or null for the default.
   * Every existing brain moves there; a destination folder that already
   * holds files refuses the whole change before anything moves. Owner only.
   */
  'agents.brain.root': { params: { path: string | null }; result: AgentBrainRoot };
  /**
   * Adds a line to the agent's MEMORY.md, from its own thread (`boite mochi remember`) or the owner:
   * at the end, under the heading `section` names, or in place of the one line that starts with `replace`
   * (`placeMemoryNote`).
   */
  'agents.memory.note': { params: { threadId?: string; agentId?: string; text: string; replace?: string; section?: string }; result: AgentBrain };
  /**
   * The notebooks of the agent's brain (`notebooks/<name>.md`), one domain
   * each, which no turn reads by itself. From its own thread or the owner.
   */
  'agents.notebooks.list': { params: { threadId?: string; agentId?: string }; result: { folder: string; notebooks: AgentNotebook[] } };
  /** One notebook whole, refused when the brain has none of that name. */
  'agents.notebook.get': { params: { threadId?: string; agentId?: string; name: string }; result: AgentNotebookText };
  /**
   * `boite mochi remember --domain <name>`: a dated line in that notebook,
   * created at need, placed as `agents.memory.note` places one in MEMORY.md.
   * `about` (what it covers) becomes its first heading.
   */
  'agents.notebook.note': { params: { threadId?: string; agentId?: string; name: string; text: string; replace?: string; section?: string; about?: string }; result: AgentNotebookText & { created: boolean } };
  /**
   * `boite mochi recall <words>`: excerpts of the agent's notebooks, its older
   * notes, its earlier conversations (before its last compaction or new
   * conversation) and the final answers of the threads on its desk, best
   * first, at most `limit` of them (`AGENT_RECALL_DEFAULT` when absent, 1 to
   * `AGENT_RECALL_MAX`), `more` counting the rest. Reads only.
   */
  'agents.memory.recall': { params: { threadId?: string; agentId?: string; query: string; limit?: number }; result: { query: string; hits: AgentRecallHit[]; more: number } };
  /**
   * The mochi's open list (`OPEN.md`, `agent-open.ts`): what it follows, in
   * progress or waiting. `waiting`: the items that wait for the user alone.
   * From its own thread, a paired device or the owner.
   */
  'agents.open.list': { params: { threadId?: string; agentId?: string; waiting?: boolean }; result: AgentOpenList };
  /**
   * `boite mochi open add`: one item, with a new id, starting OPEN.md when
   * there is none. `waits` says who it waits for; left out, it is in
   * progress. `due`: a calendar day, YYYY-MM-DD. Only the mochi (its own
   * thread) and the owner write the list.
   */
  'agents.open.add': { params: { threadId?: string; agentId?: string; text: string; waits?: 'user' | 'other'; due?: string; blockedBy?: string; see?: string }; result: { item: AgentOpenItem; path: string; count: number } };
  /** `boite mochi open update <id>`: what it gives replaces; `waits: null` puts it back in progress, `null` clears `due`, `blockedBy` or `see`. */
  'agents.open.update': { params: { threadId?: string; agentId?: string; id: string; text?: string; waits?: 'user' | 'other' | null; due?: string | null; blockedBy?: string | null; see?: string | null }; result: { item: AgentOpenItem; path: string } };
  /** `boite mochi open close <id>`: the item leaves the list for `memories-archive.md`, dated, where `agents.memory.recall` finds it. */
  'agents.open.close': { params: { threadId?: string; agentId?: string; id: string; reason?: string }; result: { item: AgentOpenItem; archive: string; count: number } };
  /** The notes of the mochi's last nightly tidies, newest first, and whether the tidy is on. From its own thread, a paired device or the owner. */
  'agents.tidy.notes': { params: { threadId?: string; agentId?: string }; result: { enabled: boolean; running: boolean; notes: AgentTidyNote[] } };
  /** Starts the nightly tidy now, whatever the hour, unless the mochi works or a memory pass runs. The owner's. */
  'agents.tidy.run': { params: { agentId: string }; result: { threadId: string } };
  /**
   * Puts back the brain files one tidy rewrote (the newest, or the one of
   * `at`). Refused when one changed since, unless `force`: the files as they
   * stand then go beside the backup first, so nothing is lost.
   */
  'agents.tidy.undo': { params: { threadId?: string; agentId?: string; at?: number; force?: boolean }; result: { at: number; restored: string[] } };
  /**
   * Starts a new conversation on the mochi's thread: its next turn opens a
   * fresh provider session that carries none of the earlier messages, while
   * memory, routines, desk, settings and the visible history stay. A marker
   * in the thread says so. `note` (at most `AGENT_HANDOFF_MAX` characters)
   * reaches that first turn once, in its context block. Asked while a turn
   * runs, even by the mochi in its own turn, it applies when that turn ends
   * (`when: 'turn-end'`). From its own thread or the owner.
   */
  'agents.session.new': { params: { threadId?: string; agentId?: string; note?: string }; result: { agentId: string; threadId: string; when: 'done' | 'turn-end' } };
  'agents.routine.save': { params: AgentSave<AgentRoutine> & { threadId?: string }; result: AgentRoutine };
  'agents.routine.remove': { params: { routineId: string; threadId?: string }; result: { removed: true } };
  /**
   * Runs a routine now, as a turn on the agent's thread. Refused while that thread has a turn in flight.
   * A routine run apart starts its pass instead, whatever the agent's thread is doing; `turnId` is the pass's turn.
   */
  'agents.routine.run': { params: { routineId: string; requestId: string }; result: { turnId: string } };
  /**
   * The checkpoints the passes of the agent's routines run apart left, newest
   * first: with `routineId`, the last few of that routine with their text;
   * without, the last one of each routine, without text. From its own thread
   * (`boite mochi checkpoints`), the owner or a paired device.
   */
  'agents.checkpoints': { params: { threadId?: string; agentId?: string; routineId?: string }; result: AgentCheckpoint[] };
  /**
   * The owner's, or a mochi's on its own triggers from its own conversation
   * (`threadId`): never a webhook's secret, and a Mail trigger it creates or
   * points at another mailbox only as a Go on its plan card names it.
   */
  'agents.trigger.save': { params: { id?: string; expectedRevision?: number; value: AgentTriggerConfig; threadId?: string }; result: { trigger: AgentTrigger; secret?: string } };
  'agents.trigger.remove': { params: { triggerId: string; threadId?: string }; result: { removed: true } };
  'agents.trigger.test': { params: { triggerId: string; requestId: string; threadId?: string }; result: { outcome: NonNullable<AgentTrigger['lastOutcome']>; turnId: string | null } };
  'agents.trigger.rotateSecret': { params: { triggerId: string }; result: { trigger: AgentTrigger; secret: string } };
  /**
   * Creates or edits a mochi's remote access (owner only). A creation answers
   * its token once and needs an encrypted connection, as does a new notify
   * header. Refused while the `remote-access` experiment is off or the admin
   * policy's `mochiRemoteAccess` is false.
   */
  'agents.remote.save': { params: { id?: string; expectedRevision?: number; value: AgentRemoteAccessConfig }; result: { access: AgentRemoteAccess; token?: string } };
  /** A new token, answered once; the old one stops at once. Owner only, over an encrypted connection. */
  'agents.remote.rotateToken': { params: { accessId: string }; result: { access: AgentRemoteAccess; token: string } };
  /** Removes the access, its token, header, requests and replies. Owner only. */
  'agents.remote.remove': { params: { accessId: string }; result: { removed: true } };
  /** Posts a `test` notice to the access's notify URL and answers how it went. Owner only. */
  'agents.remote.testNotice': { params: { accessId: string }; result: { access: AgentRemoteAccess; outcome: AgentRemoteOutcome } };
  /**
   * `boite mochi notice`: from the mochi's own conversation, a notice its
   * remote accesses read with `read_mochi_replies`, then posted to each notify
   * URL. `access` names one by name or id; without, every enabled access with
   * a notify URL. Answers at once; the posts go on in the background.
   */
  'agents.remote.notice': { params: { threadId: string; text: string; access?: string }; result: { notices: { accessId: string; name: string; cursor: string }[] } };
  /**
   * An event from outside Boite (a CI job, a script) for a bot, named by id or
   * name: an urgent fact keyed `external:<key>` (default `external`), which a
   * second event with the same key replaces while it waits. `text` reaches the
   * bot quoted as data, with the caller named. The owner or a paired device,
   * never an agent token.
   */
  'agents.event': { params: { agent: string; key?: string; text: string }; result: { agentId: string; key: string } };
  /** Puts a thread on the agent's desk or takes it off. From the agent's thread or the owner. */
  'agents.watch': { params: { threadId?: string; agentId?: string; watchThreadId: string; watched: boolean; machine?: string }; result: AgentWatch | null };
  'agents.limits.set': { params: AgentsSnapshot['limits']; result: AgentsSnapshot['limits'] };
  /**
   * Hands an ordinary thread to an agent, or takes it back with `agentId: null`.
   * `objective` defaults to carrying the thread's work to a verified result.
   * Owner only.
   */
  'agents.entrust': { params: { threadId: string; agentId: string | null; objective?: string }; result: AgentEntrustment | null };
  /**
   * An agent's settings a card may propose a change to, with their values and
   * choices (`boite settings mochi`). Any thread reads them; a persistent
   * agent's thread reads its own without naming it.
   */
  'agents.settings.read': { params: AgentSettingsReadParams; result: AgentSettingsReading };
  /**
   * A card on the caller's thread asking the user to change one setting of an
   * agent, asked without stopping like `questions.ask`, with `reason` as its
   * text. Refused for an unknown key or agent, a value the agent's settings
   * would refuse, the value already set, or a card already open on that key.
   * The card settles when the setting moves, from Apply or from the agent's
   * settings; the thread reads `applied`, `changed` or `refused`.
   */
  'agents.settings.request': { params: AgentSettingRequestParams; result: { questionId: RequestId; setting: AgentSettingAsk } };
  /** Apply a pending agent setting card, or the user's edit of it. Owner only, like `agents.profile.save`. */
  'agents.settings.apply': { params: AgentSettingApplyParams; result: AgentProfile };
}
export interface AgentsRpcEvents {
  /** Invalidation only: clients fetch an authorized snapshot. Sent at most once a second while agents work. */
  'agents.changed': { revision: number };
}
