import { errorText } from './errors';
import { RpcErrorCode, type AgentProfile, type AgentStatus, type AgentsSnapshot, type RpcParams, type RpcResult, type AgentMailRpcMethods, type AgentsRpcMethods, type ThreadSummary } from '@boite/contracts';
import { RpcFailure } from './rpc-error';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { describeTool, type ToolFamily } from './tool-summary';
import { experimentOn } from './experiments.svelte';
import { noteUpkeep } from './agent-upkeep';
import { agentDirectory } from './agent-directory.svelte';
import { confirm } from './confirm.svelte';
import { pendingWait } from './background';

/**
 * A persistent agent is a thread with an identity: its conversation is its
 * own thread, opened in the ordinary chat view. What this module adds is the
 * agents snapshot of each machine (profiles, status, routines, desks) and the
 * way from an agent to its thread.
 */

/** What the agents page draws in its card when no agent thread is open: a form, or the engine settings. */
export type AgentFocus = { kind: 'new' } | { kind: 'engine' };

/** One row of the agents list: the agent, how it stands, and when it last did something the user would see. */
export interface AgentRowData {
  profile: AgentProfile;
  status: AgentStatus | null;
  /** The newest of its last answer and its last change: what the list sorts by. */
  at: number;
}

/** How an agent stands, from its snapshot's status, or idle when an older core sent none. */
export function statusOf(snapshot: AgentsSnapshot | null, agentId: string): AgentStatus | null {
  return snapshot?.status?.find(s => s.agentId === agentId) ?? null;
}

/** The agent whose own thread this is. */
export function agentOfThread(snapshot: AgentsSnapshot | null, threadId: string | null | undefined): AgentProfile | null {
  if (!snapshot || !threadId) return null;
  const agentId = snapshot.sessions.find(s => s.threadId === threadId)?.agentId ?? snapshot.status?.find(s => s.threadId === threadId)?.agentId;
  return agentId ? snapshot.profiles.find(a => a.id === agentId) ?? null : null;
}

/** The thread an agent talks in, once the core made it. */
export function threadOfAgent(snapshot: AgentsSnapshot | null, agentId: string): string | null {
  return snapshot?.sessions.find(s => s.agentId === agentId)?.threadId ?? statusOf(snapshot, agentId)?.threadId ?? null;
}

/** Every agent not archived, the one that spoke last first, the way a messenger lists its chats. */
export function agentRows(snapshot: AgentsSnapshot | null): AgentRowData[] {
  if (!snapshot) return [];
  return snapshot.profiles.filter(a => a.status !== 'archived').map(profile => {
    const status = statusOf(snapshot, profile.id);
    return { profile, status, at: Math.max(status?.last?.at ?? 0, profile.createdAt) };
  }).sort((a, b) => b.at - a.at || a.profile.name.localeCompare(b.profile.name));
}

/**
 * How an agent stands, as the ring around its robot says it: at work, waiting
 * for a slot, needing the user, failed, with answers not read yet, resting,
 * or asleep (paused: nothing wakes it).
 */
export type AgentMood = 'working' | 'queued' | 'waiting' | 'error' | 'unread' | 'idle' | 'asleep';

/** The ring of a state (`liveState`), with answers not read yet over a rest. */
/**
 * Resets a built-in bot once the owner confirmed it in the app's dialog: Boite's
 * name in the language the app speaks, its robot, an empty memory and a new
 * conversation. Null when the owner cancelled or the core refused (the view shows why).
 */
export async function resetBuiltin(view: AgentsView, agent: AgentProfile): Promise<AgentProfile | null> {
  if (!agent.builtin) return null;
  const labels = strings.agents.builtin;
  const yes = await confirm.ask({ title: fill(labels.resetTitle, { name: agent.name }), body: labels.resetBody, confirmLabel: labels.reset, cancelLabel: strings.common.cancel, danger: true });
  if (!yes) return null;
  return await view.call('agents.builtin.reset', { agentId: agent.id, name: labels.name[agent.builtin] });
}

export function moodOf(state: AgentStatus['state'], unread = 0): AgentMood {
  if (state === 'paused') return 'asleep';
  if (state === 'archived') return 'idle';
  return state === 'idle' && unread > 0 ? 'unread' : state;
}

/** What kind of step an agent is on, for the glyph beside it: a tool's family, a pause, or a phase of its turn. */
export type ActivityKind = ToolFamily | 'sleep' | 'thinking' | 'compacting' | 'starting' | 'retrying' | 'provider' | 'writing';

/** A tool's name alone, the way some drivers report the running call ("Bash"), with no word on what it does. */
const BARE_TOOL = /^[A-Za-z][\w.-]*$/;
/** The core's activity for a call with no title: `<tool>: <what it is about>`. */
const NAMED_STEP = /^([A-Za-z][\w.-]*): (.+)$/;

/** The first word of a call's title, when no tool name comes with it: "Run the tests", "Read App.svelte". */
const VERBS: Record<string, ToolFamily> = {
  run: 'command', ran: 'command', runs: 'command', running: 'command', execute: 'command', install: 'command', build: 'command', test: 'command', start: 'command',
  read: 'read', reads: 'read', reading: 'read', view: 'read', open: 'read',
  edit: 'edit', edits: 'edit', editing: 'edit', update: 'edit', fix: 'edit', change: 'edit', apply: 'edit',
  write: 'write', writes: 'write', create: 'write', add: 'write',
  search: 'search', find: 'search', list: 'search', grep: 'search', look: 'search', check: 'search',
  fetch: 'fetch', download: 'fetch', browse: 'fetch',
};

function kindOfTool(name: string): ActivityKind {
  if (/^(sleep|wait)/i.test(name)) return 'sleep';
  const family = describeTool(name, {}).family;
  return family === 'other' ? VERBS[name.toLowerCase()] ?? 'other' : family;
}

/**
 * What the agent is doing this second, as words and a kind: the step its
 * running turn is on. Its thread's row, live when this client follows it,
 * gives the phase; the snapshot gives the call's title (`AgentStatus.activity`)
 * that a bare tool name lacks, so a row reads "Run the UI tests" rather than
 * "Bash". Null when neither says anything.
 */
export function liveActivity(status: AgentStatus | null, thread: ThreadSummary | null | undefined): { kind: ActivityKind; text: string } | null {
  const labels = strings.agents.activity;
  const progress = thread?.status === 'running' ? thread.progress ?? null : null;
  if (progress && progress.phase !== 'tool') {
    const kind = ({ thinking: 'thinking', compacting: 'compacting', starting: 'starting', retrying: 'retrying', waiting: 'provider', working: 'writing' } as const)[progress.phase];
    return { kind, text: labels[kind] };
  }
  const activity = status?.activity?.trim() || null;
  const named = activity ? NAMED_STEP.exec(activity) : null;
  const detail = progress?.detail?.trim() || null;
  const bare = detail !== null && BARE_TOOL.test(detail);
  const tool = bare ? detail : named?.[1] ?? null;
  const kind = tool ? kindOfTool(tool) : kindOfTool((detail ?? activity ?? '').split(/\s/)[0] ?? '');
  const text = (detail && !bare ? detail : null) ?? (named ? named[2]! : activity) ?? (tool ? fill(labels.tool[kind as keyof typeof labels.tool] ?? labels.tool.other, { tool }) : null);
  if (text) return { kind, text };
  return progress ? { kind: 'other', text: labels.tool.unnamed } : null;
}

/** What the agent is doing this second, in a few words (`liveActivity`). */
export function liveStep(status: AgentStatus | null, thread: ThreadSummary | null | undefined): string | null {
  return liveActivity(status, thread)?.text ?? null;
}

/** What the agent's thread waits on: the question it asked, else the permission it needs. */
export function waitingOn(store: Pick<Store, 'pendingQuestions' | 'pendingPermissions'>, threadId: string | null | undefined): string | null {
  return pendingWait(store, threadId)?.what ?? null;
}

/**
 * How the agent stands this second, for its header and its desk. Its
 * thread's own row wins over the snapshot: it moves with every event, the
 * snapshot at most once a second.
 */
export function liveState(agent: Pick<AgentProfile, 'status'>, status: AgentStatus | null, thread: Pick<ThreadSummary, 'status'> | null | undefined, waiting: boolean): AgentStatus['state'] {
  if (agent.status === 'archived') return 'archived';
  if (thread?.status === 'running') return 'working';
  if (thread?.status === 'queued') return 'queued';
  if (thread?.status === 'waiting' || waiting) return 'waiting';
  if (status?.state === 'error' || status?.problem) return 'error';
  if (agent.status === 'paused') return 'paused';
  return status?.state === 'working' || status?.state === 'queued' || status?.state === 'waiting' ? status.state : 'idle';
}

/** The newest `openAgent` per machine: an older answer arriving after it opens nothing. */
const agentOpens = new WeakMap<Store, {
  client: NonNullable<Store['client']>;
  navigation: number;
  threadId: string | null;
  rollback: (() => void) | undefined;
}>();

/**
 * Opens an agent's thread on the machine that owns it: the core hands the
 * thread (making it again if it was lost), and the store opens it the usual
 * way, which lands on the Agents page. A newer open, another thread or
 * another page asked meanwhile wins over it.
 */
export async function openAgent(store: Store, agentId: string): Promise<string | null> {
  const client = store.client;
  if (!client) return null;
  const known = threadOfAgent(AgentsView.of(store).snapshot, agentId) ?? threadOfAgent(agentDirectory(store).snapshot, agentId);
  const previous = agentOpens.get(store);
  const preview = previous?.client === client && previous.navigation === store.navigationGeneration ? previous : undefined;
  // A second press can share the preview. A different target starts from the last confirmed conversation.
  if (preview && preview.threadId !== known) preview.rollback?.();
  const rollback = (preview?.threadId === known ? preview.rollback : undefined) ?? (known ? store.previewAgentThread(known) : undefined);
  const request = { client, navigation: store.navigationGeneration, threadId: known, rollback };
  agentOpens.set(store, request);
  const current = () => store.client === client && agentOpens.get(store) === request && store.navigationGeneration === request.navigation;
  const release = known && typeof store.preload === 'function' ? store.preload(known) : null;
  let threadId = known;
  try {
    try {
      threadId = (await client.call('agents.open', { agentId })).threadId;
    } catch (error) {
      // An older core without `agents.open` still lists the thread in its sessions; any other refusal is the answer.
      if (!known || !(error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound)) {
        if (current()) { rollback?.(); store.error = errorText(error); }
        return null;
      }
    }
    if (!current()) return null;
    if (!threadId) { rollback?.(); return null; }
    lastAgent.set(store, agentId);
    await store.open(threadId);
    return threadId;
  } finally {
    if (agentOpens.get(store) === request) agentOpens.delete(store);
    release?.();
  }
}

const DESK_SEEN_KEY = 'boite:agent-desk-seen';
/**
 * Whether this is the first time this device shows the agent: its desk opens
 * by itself then, once, on a wide window. Remembered per agent in
 * `localStorage`, the newest 200.
 */
export function firstDeskVisit(agentId: string): boolean {
  let seen: string[] = [];
  try { const stored = JSON.parse(localStorage.getItem(DESK_SEEN_KEY) ?? '[]'); if (Array.isArray(stored)) seen = stored.filter((id): id is string => typeof id === 'string'); } catch { /* A damaged list starts over. */ }
  if (seen.includes(agentId)) return false;
  try { localStorage.setItem(DESK_SEEN_KEY, JSON.stringify([...seen, agentId].slice(-200))); } catch { /* Storage full or off: the desk opens again next time. */ }
  return true;
}

/** The agent each machine last showed, reopened when the user comes back to the Agents page. */
const lastAgent = new WeakMap<Store, string>();
export function lastOpenedAgent(store: Store): string | null { return lastAgent.get(store) ?? null; }
export function rememberAgent(store: Store, agentId: string): void { lastAgent.set(store, agentId); }

/** Whether a thread is a persistent agent's own, drawn on the Agents page. */
export function isAgentThread(thread: Pick<ThreadSummary, 'agentSessionId'> | null | undefined): boolean {
  return !!thread?.agentSessionId && experimentOn('resident-agents');
}

export { avatarText, tintOf } from './robots';

/** A message as a one-line preview: markdown marks out, every run of blanks one space. */
export function previewOf(text: string): string {
  return text.replace(/```[^\n]*\n?/g, ' ').replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1').replace(/[`*_~#>|]+/g, '').replace(/\s+/g, ' ').trim();
}

const VIEWS = new WeakMap<Store, AgentsView>();

/**
 * One snapshot of a machine's agents per Store, kept between visits. It
 * carries one desk at most: the open agent's (`showDesk`), none otherwise,
 * since every desk of every agent is most of a full snapshot's bytes; every
 * desk while the sidebar's Mochis category lists them (`AgentDirectory.allDesks`).
 * On screen it also feeds the machine's directory, which then fetches nothing.
 */
export class AgentsView {
  snapshot = $state.raw<AgentsSnapshot | null>(null);
  error = $state('');
  loadError = $state('');
  /** While this is true, the snapshot on screen can still carry old unread counts. */
  refreshing = $state(false);
  pending = $state(false);
  private disposed = false;
  private dirty = false;
  private loading: Promise<void> | null = null;
  private client: Store['client'] = null;
  private off: (() => void) | null = null;
  /** Users on screen: changes refresh the snapshot. Off screen the last one is kept for the next visit. */
  private users = 0;
  /** The agent whose desk the snapshot carries, null for none. */
  private desk: string | null = null;
  constructor(readonly store: Store) {
    // Reuse the directory's snapshot (already populated for the rail) so the first visit draws profiles immediately.
    const directory = agentDirectory(store).snapshot;
    if (directory) this.snapshot = directory;
  }
  /**
   * The view of this store, kept between visits: the page draws the last
   * snapshot at once and refreshes it, instead of starting from "loading".
   */
  static of(store: Store): AgentsView {
    let view = VIEWS.get(store);
    // A closed view never loads again: the next visit gets a fresh one.
    if (view?.disposed) view = undefined;
    if (!view) { view = new AgentsView(store); VIEWS.set(store, view); }
    return view;
  }
  start(): void {
    this.users++;
    // A failure of an earlier visit is not news on this one.
    if (this.users === 1) {
      this.error = '';
      this.loadError = '';
      if (!this.snapshot) {
        const directory = agentDirectory(this.store).snapshot;
        if (directory) this.snapshot = directory;
      }
      agentDirectory(this.store).feed(true);
    }
    this.listen();
    void this.refresh();
  }
  /** Off screen: no snapshot is fetched for changes nobody sees. */
  pause(): void {
    if (this.users === 0) return;
    this.users -= 1;
    if (this.users > 0) return;
    this.off?.(); this.off = null;
    agentDirectory(this.store).feed(false);
  }
  /** Sets the initial desk before `start()` so the first snapshot carries it in one RPC. */
  primeDesk(agentId: string | null): void {
    if (this.users === 0) this.desk = agentId;
  }
  /** The agent whose desk is on screen, or null: a change reads the snapshot again with that desk only. */
  showDesk(agentId: string | null): void {
    if (this.desk === agentId) return;
    this.desk = agentId;
    if (this.users > 0) void this.refresh();
  }
  private listen(): void {
    if (this.off || this.users === 0) return;
    this.off = this.client?.on('agents.changed', () => { void this.refresh(); }) ?? null;
  }
  refresh(): Promise<void> {
    if (this.disposed) return Promise.resolve();
    if (this.client !== this.store.client) {
      this.off?.(); this.off = null;
      this.client = this.store.client;
      this.listen();
    }
    this.dirty = true;
    if (!this.loading) {
      this.refreshing = true;
      this.loading = this.load().finally(() => { this.loading = null; this.refreshing = false; });
    }
    return this.loading;
  }
  private async load(): Promise<void> {
    try {
      while (this.dirty && !this.disposed) {
        this.dirty = false;
        const client = this.client;
        const snapshot = await client?.call('agents.snapshot', agentDirectory(this.store).allDesks ? {} : { desk: this.desk });
        if (snapshot && !this.disposed && client === this.store.client) {
          this.snapshot = snapshot; this.loadError = ''; noteUpkeep(this.store, snapshot);
          agentDirectory(this.store).adopt(snapshot, client);
        }
      }
    } catch (error) { if (!this.disposed) this.loadError = errorText(error); }
  }
  async call<M extends keyof AgentsRpcMethods | keyof AgentMailRpcMethods>(method: M, params: RpcParams<M>): Promise<RpcResult<M> | null> {
    if (this.pending || this.disposed) return null;
    this.pending = true; this.error = '';
    try {
      if (!this.store.client) throw new Error(strings.connection.unavailable);
      const result = await this.store.client.call(method, $state.snapshot(params) as RpcParams<M>);
      await this.refresh();
      return result;
    } catch (error) {
      const details = error instanceof RpcFailure && error.data && typeof error.data === 'object' ? error.data as Record<string, unknown> : null;
      this.error = details?.kind === 'trigger' && typeof details.expectedRevision === 'number'
        ? strings.agents.triggers.conflict
        : errorText(error);
      return null;
    }
    finally { this.pending = false; }
  }
  private saves: Promise<unknown> = Promise.resolve();
  /**
   * A settings card's save. Unlike `call`, it is never dropped while another
   * call is pending and it throws when refused. Saves run one at a time, each
   * building its params when its turn comes, after the snapshot the previous
   * save refreshed: two cards of one agent never send the same revision.
   * Building them may read the core first; a refusal there fails the save.
   */
  save<M extends keyof AgentsRpcMethods>(method: M, params: () => RpcParams<M> | Promise<RpcParams<M>>): Promise<RpcResult<M>> {
    const run = this.saves.then(async () => {
      const client = this.store.client;
      if (!client || this.disposed) throw new Error(strings.connection.unavailable);
      const result = await client.call(method, $state.snapshot(await params()) as RpcParams<M>);
      await this.refresh();
      return result;
    });
    this.saves = run.catch(() => undefined);
    return run;
  }
  close(): void { if (this.users > 0) { this.users = 1; this.pause(); } this.disposed = true; }
}
