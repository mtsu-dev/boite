import type { AgentModelRequest, AgentModelResult } from './agent-model';
import type { ContextPreset, ContextRequest } from './context-mode';
import type { AgentAddress } from './coordination';
import type { ProjectId, ProviderId, ThreadId, TurnId } from './ids';
import type { SettingsReading } from './setting-requests.ts';
import type { ThreadSummary } from './threads';

/**
 * Who a connection is. The owner said hello with the core token itself, which
 * only the shell, the tests and `boite-core pair` hold, or with the key of a
 * pairing whose role was `owner`; a session said hello with a token the core
 * minted for a `device` pairing; an agent said hello with the per-thread token
 * the core put in the environment of a process that thread launched, and is
 * held to `AGENT_METHODS` on that one thread. Minting grants and revoking
 * sessions are the owner's alone.
 */
/**
 * Who a connection speaks as. `plugin`: a schema 2 plugin's process, holding
 * the token the core minted for that plugin, which reaches only the
 * permissions its manifest declares (`PLUGIN_PERMISSIONS`).
 */
export type Principal = 'owner' | 'session' | 'agent' | 'plugin';

// ---------------------------------------------------------------------------
// The agent's door. Every process a thread launches carries these variables
// and the `boite` CLI on its PATH. The CLI says hello with the token, becomes
// the `agent` principal of that thread, and every call it makes names that
// thread: a call that names another one is refused.
// ---------------------------------------------------------------------------

export const AGENT_ENV = {
  threadId: 'BOITE_THREAD_ID',
  coreUrl: 'BOITE_CORE_URL',
  token: 'BOITE_AGENT_TOKEN',
} as const;

/** Where the agent is, as `agent.where` answers and the CLI prints it. */
export interface AgentWhere {
  threadId: ThreadId;
  title: string;
  projectId: ProjectId | null;
  projectPath: string | null;
  /** The thread's working directory: the project, or its worktree. */
  cwd: string;
  branch: string | null;
  worktree: boolean;
  worktreeStart?: ThreadSummary['worktreeStart'];
  providerId: ProviderId;
  model: string;
}

/** One project of `agent.projects`: what an agent names in `delegate spawn --project` or `thread move`. */
export interface AgentProject {
  id: ProjectId;
  name: string;
  path: string;
  /** The folder holds a `.git`: `--worktree` works there. */
  repository: boolean;
  /** The drafts project, where a thread gets a new folder of its own. */
  drafts: boolean;
  /** The calling thread's own project. */
  current: boolean;
  /** The name of the project's category (`agent.projectCategories`), absent when it has none. */
  category?: string;
}

/**
 * What `agent.projectCategories` does: `list` reads the categories; the others
 * change them as the owner does in the sidebar. Categories and projects are
 * named by id or by name, without case.
 */
export type AgentCategoryAction =
  | { kind: 'list' }
  | { kind: 'add'; name: string }
  | { kind: 'rename'; category: string; name: string }
  | { kind: 'remove'; category: string }
  | { kind: 'order'; categories: string[] }
  | { kind: 'set'; project: string; category: string | null };

/** A category as an agent reads it: its projects by name, in no particular order. */
export interface AgentCategory {
  id: string;
  name: string;
  projects: string[];
}

/** The answer of `agent.addProject`: the project, and whether this call registered it. */
export interface AgentProjectAdded extends AgentProject {
  /** False when the folder was already a project; nothing changed then. */
  added: boolean;
  /** The other machine of the group it is a project of, as `--machine` names it, when it is not this one. */
  machine?: string;
  /**
   * Set when a bot asked: whether the project is among those entrusted to it.
   * One this call added is entrusted at once; one that was already a project
   * keeps whether the bot held it, and the bot asks for one it does not hold
   * with a `projects` card.
   */
  entrusted?: boolean;
}

/**
 * One end of `agent.spawn`. On the new thread's first prompt as `startedBy`
 * (the thread whose agent started it), and on a system line of the starting
 * thread as `started` (the thread it started).
 */
export interface ThreadLink {
  threadId: ThreadId;
  title: string;
  projectId: ProjectId;
  /** The project's name when the link was made. */
  project: string;
  /** The other machine of the group the thread is on, by its name, when it is not this one. */
  machine?: string;
  /**
   * Set when a bot asked: whether the project is among those entrusted to it.
   * One this call added is entrusted at once; one that was already a project
   * keeps whether the bot held it, and the bot asks for one it does not hold
   * with a `projects` card.
   */
  entrusted?: boolean;
}

/** What `agent.spawn` answers: the new thread, its first turn and how to reach its agent. */
export interface AgentSpawn {
  thread: ThreadSummary;
  turnId: TurnId;
  /** Its address for `collaboration.send`. */
  address: AgentAddress;
  /** The project's name. */
  project: string;
  /** The other machine of the group the thread started on, as `--machine` and `<machine>/<thread-id>` name it, when it is not this one. */
  machine?: string;
  /**
   * Set when a bot asked: whether the project is among those entrusted to it.
   * One this call added is entrusted at once; one that was already a project
   * keeps whether the bot held it, and the bot asks for one it does not hold
   * with a `projects` card.
   */
  entrusted?: boolean;
}

/** What `agent.move` answers: where the thread goes, and when. */
export interface AgentMove {
  threadId: ThreadId;
  projectId: ProjectId;
  /** The target project's name. */
  project: string;
  /** The target project's folder. */
  projectPath: string;
  /**
   * The folder the next turn starts in: known now for a plain project folder,
   * null while a turn runs and the move will make a worktree or a draft folder.
   */
  cwd: string | null;
  /** `turn-end`: a turn runs and the move waits for it to end. `done`: the thread moved on the spot. */
  when: 'turn-end' | 'done';
  /** Background work the agent left running stops when the move happens. */
  stopsBackground: boolean;
}

/** What `agent.done` answers: when the thread goes to Done. */
export interface AgentDone {
  threadId: ThreadId;
  /**
   * `turn-end`: a turn runs and Done waits for it to end, then for the user to
   * read the answer when they have not yet. `read`: Done waits for the user to
   * read the agent's last answer. `done`: the thread is in Done now.
   */
  when: 'turn-end' | 'read' | 'done';
}

export interface AgentDoorRpcMethods {

  // -- The agent's own methods: the CLI, and the owner's UI behind the same surfaces.

  /** Where the calling thread is. */
  'agent.where': { params: { threadId: ThreadId }; result: AgentWhere };
  /**
   * The agent moves its own thread to another project, named by id, name or
   * folder. A process cannot change folder in the middle of a turn, so while
   * one runs the move waits for it to end (`when: 'turn-end'`), then goes
   * through what `threads.move` does; an idle thread moves on the spot. The
   * agent asked, so its next message carries no `MoveNotice` note: the thread
   * records a system message whose text part has `moved` with `by: 'agent'`.
   * Background work stops at the move. Refused for an unknown project, the
   * thread's own project, and every refusal of `threads.move` that already
   * holds when asked; one that only appears at the end of the turn is a system
   * message saying the move did not happen. A core restart before the turn
   * ends drops a waiting move.
   */
  'agent.move': { params: { threadId: ThreadId; project: string }; result: AgentMove };
  /** Read the selection or request a same-account change after the active turns succeed. */
  'agent.model': { params: AgentModelRequest; result: AgentModelResult };
  /** Ask the owner to pick a destination in the group. The agent cannot accept. */
  'agent.proposeMachineMove': { params: { threadId: ThreadId; reason: string }; result: { ok: true } };
  /**
   * The agent puts its own conversation in Done, as the user's Mark done
   * would: what Boite asks once every pull request of the thread is merged or
   * closed. While a turn runs it waits for that turn to end (`when:
   * 'turn-end'`), so the answer that asked is written first; an idle thread
   * goes on the spot. A refusal that only appears at the end of the turn (the
   * user wrote again, background work still runs) is a system message on the
   * thread, which stays open. Refused for a sub-thread, a bot's thread and an
   * archived one. A core restart before the turn ends drops the request.
   * `now`: the user asked the agent to close the thread, so Done does not wait
   * for the user to read the last answer (never `read`); it still waits for
   * the turn's end and goes through the same refusals.
   */
  'agent.done': { params: { threadId: ThreadId; now?: boolean }; result: AgentDone };
  /**
   * The unarchived projects the owner added, the caller's own marked
   * `current`: the names `delegation.spawn` and `agent.move` accept.
   */
  'agent.projects': { params: { threadId: ThreadId }; result: AgentProject[] };
  /**
   * The project categories of the sidebar's custom order, read or changed as
   * the owner does it (`projects.addCategory` and the others): the answer is
   * the list after the change. `order` names some categories; the others
   * follow in their order. `add` with a name already used changes nothing.
   * A mochi puts only the projects entrusted to it. Refused for a delegated
   * child and in a build without the `project-categories` experiment, except
   * `list`.
   */
  'agent.projectCategories': { params: { threadId: ThreadId; action: AgentCategoryAction }; result: AgentCategory[] };
  /**
   * The settings an agent may ask about (`REQUESTABLE_SETTINGS`, then the
   * experiments of the app the user last used), each with its value, the page
   * it sits on and its name in that app, so it reads before it proposes. `app`
   * says which language the user reads Boite in.
   */
  'agent.settings': { params: { threadId: ThreadId }; result: SettingsReading };
  /**
   * The agent registers an existing folder as a project, as the owner does
   * from the sidebar, so `agent.spawn` and `agent.move` can name it. `path` is
   * absolute; `name` defaults to the folder's name. A folder that is already a
   * project answers it with `added: false` and changes nothing, an archived
   * one included. Refused under the same Communication settings as
   * `agent.spawn` across projects (off, paused, restricted to its own
   * project), for a
   * delegated child or a persistent agent session, and for a thread an agent
   * started until the user has written in it. The caller's timeline gets a
   * system line naming the project.
   *
   * `machine` (a member's name or core id prefix) adds a folder of another
   * machine of the caller's group there, once that machine's owner turned on
   * `groupThreads`. `path` is then that machine's, absolute and checked
   * there; the caller's gates apply as across projects, and a folder already
   * a project there is answered only while the switch is on.
   */
  'agent.addProject': { params: { threadId: ThreadId; path: string; name?: string; machine?: string }; result: AgentProjectAdded };
  /**
   * The agent starts a new top-level thread in a project the owner added
   * (id, name or absolute folder), on its own provider, account, model,
   * effort and permission mode, and sends `prompt` as the first message,
   * marked `startedBy`. `worktree` puts it on a new branch of its own. The
   * new thread's first answer returns to the caller as an agent message.
   * Refused when the caller's coordination is off or paused, across projects
   * when it is restricted to its own, past an hourly budget (3 in Brief, 12 in
   * Team), for a delegated child or a persistent agent session, and for a
   * thread an agent started until the user has written in it. `requestId`
   * makes a retry return the same thread.
   *
   * `machine` (a member's name or core id prefix) starts it on another
   * machine of the caller's group, in a project named there, once that
   * machine's owner turned on `groupThreads`. The same gates apply on the
   * caller's side, and that machine across projects in every case.
   *
   * Without `model`, `effort` and `speed` the thread runs on the caller's
   * agent (on another machine, on its default model when it lacks the
   * caller's). `model` is matched as `delegation.spawn` matches it
   * (`provider/model`, a model id, a unique part) against this machine's
   * models, or the member's with `machine`, read live each time; `effort` and
   * `speed` are checked on that model, the caller's when `model` is left out.
   * A miss is refused with the `expected` list and starts nothing; a member
   * then starts on exactly that model or refuses.
   * A bot names a project of another machine entrusted to it as
   * `<machine>/<name>`, or with `machine`; that machine starts it while its
   * owner turned on `groupBots`, and the thread goes on the bot's desk.
   */
  'agent.spawn': { params: { threadId: ThreadId; project: string; prompt: string; title?: string; worktree?: boolean; context?: ContextRequest | ContextPreset; requestId: string; machine?: string; model?: string; effort?: string; speed?: string }; result: AgentSpawn };
}
