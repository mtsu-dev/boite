import { RpcErrorCode, watchOrigin, type AgentBrain, type AgentDomainsFile, type AgentProfile, type AgentRoutine, type AgentRuntimeConfig, type AgentSelection, type AgentWatch, type Thread, type Turn } from '@boite/contracts';
import { RpcFailure } from './client';
import type { FakeAgents } from './fake-agents';

/** A runtime config without the retired `eventWakes`: a mochi wakes only for the threads it started, was entrusted or watches. */
export function withoutWakes(config: AgentRuntimeConfig): AgentRuntimeConfig {
  const { eventWakes: _wakes, ...rest } = config as AgentRuntimeConfig & { eventWakes?: boolean };
  return rest;
}

/** What the fake core around the agents does for them: their threads and the turns started there. */
export interface AgentRunner {
  /** Whether this core may start or reset a Contacts mochi. */
  assertContacts?: () => void;
  /** Makes the agent's own thread, projectless, and returns its id. */
  create: (agent: AgentProfile, sessionId: string) => string;
  /** Starts a wake on the agent's thread: a turn the core opens by itself, labelled in the conversation. */
  wake: (threadId: string, prompt: string, operation: 'routine' | 'event', label: string) => Turn;
  thread?: (threadId: string) => Thread | undefined;
  /** A question or a permission waits on the user in that thread. */
  waiting?: (threadId: string) => boolean;
  /** The oldest question waiting in that thread, as a desk card answers it. */
  question?: (threadId: string) => AgentWatch['question'];
  /** Starts the thread's goal, or removes it with `null`. */
  goal?: (threadId: string, objective: string | null) => void;
  /** Whether a folder on this core already holds files: a brain never moves into one, it takes the next name. */
  occupied?: (path: string) => boolean;
  /** Validate new choices against the host catalog while retaining previously approved choices. */
  checkRoute?: (value: AgentSelection, previous?: Pick<AgentSelection, 'providerId' | 'accountId' | 'model' | 'effort'>) => void;
  /** Moves the agent's thread to its new route, as the core does after a save that changes it; settles once the thread is there. */
  move?: (threadId: string, selection: AgentSelection) => Promise<void>;
  /** Archives a thread, as a built-in bot's reset does to its old one. */
  archive?: (threadId: string) => void;
  /** Brings an archived thread back, as an undone merge does to its mochis' own threads. */
  restore?: (threadId: string) => void;
  /** Names of the connectors linked to one of these mochis, and the merged one's choices for them (the core's McpRegistry.linkedTo and gatherChoices). */
  connectors?: (agentIds: readonly string[]) => string[];
  gatherConnectors?: (agentId: string, from: readonly string[]) => void;
  /** The route a new thread takes on this core: a built-in bot created with none named runs there. */
  defaultRoute?: () => AgentSelection | null;
  /** Resolve a group member or report the calling method's machine field. */
  member?: (machine: string, method: 'agents.move' | 'agents.watch') => FakeMember;
  /** This core's name in its group, as a moved bot's note says where it came from. */
  selfName?: () => string;
  /** Why this live built-in bot may not be archived, or null: a copy the group does not use goes (the core's `ContactBotHome.retire`). */
  spare?: (agent: AgentProfile) => string | null;
  /** Why the agent's route cannot run on this core (its provider is turned off), as the core's status says it; null when it can. */
  problem?: (agent: AgentProfile, thread: Thread | undefined) => string | null;
  /** Whether the project is active here: present, not archived, not drafts. */
  project?: (projectId: string) => boolean;
  /** Whether the Remote access experiment is on on this core (`remoteAccess` in its settings). */
  remoteAccess?: () => boolean;
}

/** Read local watches from this runner and leave another machine's last report intact. */
export function fakeWatch(runner: AgentRunner | undefined, watch: AgentWatch): AgentWatch | null {
  if (watch.coreId !== undefined || !runner?.thread) return structuredClone(watch);
  const thread = runner.thread(watch.threadId);
  if (!thread) return null;
  const question = runner.question?.(watch.threadId) ?? null;
  const working = thread.status === 'running' || thread.status === 'waiting';
  const state: AgentWatch['state'] = thread.archived ? (thread.doneAt != null ? 'done' : 'archived')
    : question || runner.waiting?.(watch.threadId) ? 'needs-you'
    : working ? 'working' : thread.status === 'queued' ? 'queued' : thread.status === 'error' ? 'failed' : 'idle';
  // A stall holds while the turn runs; the core clears it when the turn speaks again or ends.
  const stalledSince = working ? watch.stalledSince : null;
  return { ...structuredClone(watch), title: thread.title, projectId: thread.projectId, createdAt: thread.createdAt, state, question, stalledSince, lastActivityAt: thread.updatedAt ?? watch.lastActivityAt };
}

/** Take the initial report from the owning runner before marking a remote watch as a snapshot. `held` is the same thread already on the desk. */
export function followedWatch(runner: AgentRunner | undefined, agentId: string, threadId: string, owner: boolean, held?: AgentWatch, peer?: FakeMember): AgentWatch | null {
  if (!runner?.thread) return null;
  const since = Date.now();
  const report = fakeWatch(runner, { agentId, threadId, title: '', projectId: null, origin: watchOrigin(held?.origin, 'followed', owner), since, state: 'idle', stalledSince: held?.stalledSince ?? null, lastActivityAt: since, pullRequest: held?.pullRequest ?? null, question: null });
  return report && peer ? { ...report, coreId: peer.coreId, machine: peer.name } : report;
}

/** A member of the group as a move sees it: its name, whether it takes bots, and its agents. */
export interface FakeMember { coreId: string; name: string; botMove: boolean; botMoveBrain: boolean; agents: FakeAgents | undefined }

/** What a move carries from one fake core to another. */
export interface BotParcel {
  profile: AgentProfile;
  brain: AgentBrain | undefined;
  routines: AgentRoutine[];
  config: AgentRuntimeConfig | undefined;
  from: string;
  /** The move's `requestId`: the target answers it again with the thread it made the first time. */
  requestId: string;
  /** The imported picture the profile wears, as a `data:` URL, as the core's `bot.move` carries it. */
  picture?: string;
  /** The rest of its brain folder, as a machine with `features.botMoveBrain` takes it: its notebooks, its open list and the archive of closed items. */
  notebooks?: { name: string; text: string }[];
  open?: { file: string | undefined; archived: readonly string[] };
  /** Its `domains.json`, when it is a merged mochi that has one. */
  domains?: AgentDomainsFile;
}

/** As the core's `refuse_taken`: a mochi that gets a name, or comes back from the archive, never shares it with a live one. */
export function checkedName(value: { name: string; status?: AgentProfile['status'] }, previous: AgentProfile | null, live: readonly AgentProfile[]): void {
  const refuse = (message: string, data?: object): never => { throw new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data && { data }) }); };
  if (typeof value.name !== 'string' || !value.name.trim()) refuse('name: expected nonempty text');
  const name = value.name.trim().toLowerCase();
  if ((value.status ?? previous?.status) === 'archived' || (previous && previous.status !== 'archived' && previous.name.toLowerCase() === name)) return;
  const twin = live.find(a => a.id !== previous?.id && a.name.toLowerCase() === name);
  if (twin) refuse(`Another mochi is already named ${twin.name}. Choose another name, or rename that one first.`, { says: 'mochi-name', name: twin.name, field: 'name' });
}
