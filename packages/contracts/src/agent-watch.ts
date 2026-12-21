/** A pull request a desk thread opened, as its last watch saw it. */
export interface AgentWatchPullRequest {
  number: number;
  url: string;
  state: 'draft' | 'open' | 'merged' | 'closed';
  checks: 'pending' | 'passing' | 'failing' | null;
}
/**
 * A thread on an agent's desk: one it started, one entrusted to it, one it or
 * the owner watches (`followed`), or one it only wrote to or answered for
 * (`touched`, upgraded to `followed` by a watch). It stays while the thread is
 * open and leaves a day after the thread is done or archived, or when the
 * agent or the owner drops it.
 */
export interface AgentWatch {
  agentId: string;
  threadId: string;
  title: string;
  projectId: string | null;
  origin: 'started' | 'entrusted' | 'followed' | 'touched';
  /** When the follow was last recorded: a local thread's moves each time the bot touches it again. */
  since: number;
  /**
   * When the thread was created, the order the desk lists its threads in. Absent
   * for a thread of another machine and on older cores, which fall back to `since`.
   */
  createdAt?: number;
  /** Read from the thread itself, never from what the agent said. */
  state: 'working' | 'queued' | 'needs-you' | 'failed' | 'idle' | 'done' | 'archived';
  /** Since when a running turn has produced nothing; set past the stall delay, when the agent was woken about it. */
  stalledSince: number | null;
  lastActivityAt: number;
  pullRequest: AgentWatchPullRequest | null;
  /** The pending question when `state` is `needs-you` on a question, answerable from the desk. */
  question: { id: string; text: string; options: string[] } | null;
  /**
   * A thread of another machine of the group: its core id and its name as
   * `--machine` takes it. The row is the one that machine last sent.
   */
  coreId?: string;
  machine?: string;
  /** Why that machine did not answer the last time it was asked; its events arrive once it is back. */
  unreachable?: string;
}

/**
 * How firmly an origin holds a thread on a desk, weakest first. An entrustment
 * holds by its grant, which ends with it, so the origin alone is the weakest.
 */
const FIRMNESS: Record<AgentWatch['origin'], number> = { entrusted: 0, touched: 1, followed: 2, started: 3 };
/** Whether `origin` holds a thread more firmly than `than`. */
export const firmerWatch = (origin: AgentWatch['origin'], than: AgentWatch['origin']): boolean => FIRMNESS[origin] > FIRMNESS[than];
/**
 * The origin of a thread followed again: the first one stays, except that a
 * watch turns a `touched` follow into `followed`, and the owner's watch an
 * `entrusted` one, which then outlives the entrustment.
 */
export const watchOrigin = (first: AgentWatch['origin'] | undefined, origin: AgentWatch['origin'], owner = false): AgentWatch['origin'] =>
  first === undefined ? origin : (first === 'touched' && origin === 'followed') || (first === 'entrusted' && owner) ? 'followed' : first;
