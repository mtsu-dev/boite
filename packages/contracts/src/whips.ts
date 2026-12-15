/**
 * The Whip's tally (docs/internals/whips.md): every crack of the Whip is kept
 * in the journal of the core that owns the conversation open at that moment,
 * with that conversation's title, project and the model it runs. The Usage
 * page draws it per day, conversation and model, and the rich presence can
 * show today's count.
 */

import type { ProjectId, ProviderId, ThreadId, Timestamp } from './ids';

/** A year of days plus the closing edge, as `usage.history`. */
export const WHIP_EDGES_MAX = 367;
/** How many conversations and models each ranking of `whips.stats` keeps. */
export const WHIP_RANKING = 10;

/** One conversation's cracks over a `whips.stats` range. */
export interface WhipThreadCount {
  threadId: ThreadId;
  /** Its title when it was last whipped: a conversation removed since keeps its name. */
  title: string;
  projectId: ProjectId | null;
  /** The provider and model it ran on its last crack. */
  providerId: ProviderId;
  model: string | null;
  count: number;
  /** Its last crack in the range. */
  lastAt: Timestamp;
}

/** One model's cracks: the conversation it ran in was open when the whip cracked. */
export interface WhipModelCount {
  providerId: ProviderId;
  /** Null: the provider's default, named by none of its turns yet. */
  model: string | null;
  count: number;
}

export interface WhipStats {
  /** The edges asked for. */
  edges: Timestamp[];
  /** Cracks in `[edges[i], edges[i + 1])`, one per bucket. */
  buckets: number[];
  /** Every crack of the range. */
  total: number;
  /** Cracks of the range with no conversation open, or on a private one, which names none. */
  unattributed: number;
  /** The most whipped conversations of the range, most first, `WHIP_RANKING` at most. */
  threads: WhipThreadCount[];
  /** Every model whipped in the range, most first: machines add theirs before a page keeps `WHIP_RANKING`. */
  models: WhipModelCount[];
  /** Every crack this core ever kept, the range aside. */
  allTime: number;
  /** The last crack this core kept, null before the first. */
  lastAt: Timestamp | null;
}

export interface WhipsRpcMethods {
  /**
   * One crack, on the conversation open now or on none (`null`). The core
   * reads the conversation's title, project and the model of its latest turn
   * itself; a private conversation, or one below it, is kept as no
   * conversation.
   */
  'whips.record': { params: { threadId: ThreadId | null }; result: { at: Timestamp } };
  /** The cracks over strictly ascending `edges`, like `usage.history`'s days. */
  'whips.stats': { params: { edges: Timestamp[] }; result: WhipStats };
}

/** The one problem with `whips.record` params, or null. */
export function whipRecordProblem(params: unknown): { field: string; message: string } | null {
  if (typeof params !== 'object' || params === null || !('threadId' in params)) return { field: 'threadId', message: 'whips.record.threadId: expected a thread id or null' };
  const threadId = (params as { threadId: unknown }).threadId;
  if (threadId !== null && (typeof threadId !== 'string' || !threadId.trim())) return { field: 'threadId', message: 'whips.record.threadId: expected a thread id or null' };
  return null;
}

/** The one problem with `whips.stats` params, or null. */
export function whipStatsProblem(params: unknown): { field: string; message: string } | null {
  const edges = (params as { edges?: unknown } | null)?.edges;
  const valid = Array.isArray(edges) && edges.length >= 2 && edges.length <= WHIP_EDGES_MAX
    && edges.every((edge, index) => typeof edge === 'number' && Number.isFinite(edge) && (index === 0 || edge > (edges[index - 1] as number)));
  return valid ? null : { field: 'edges', message: `whips.stats.edges: expected 2 to ${WHIP_EDGES_MAX} strictly ascending timestamps in milliseconds` };
}
