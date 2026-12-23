import type { AgentLetter, BackgroundTask, DelegatedAgent, ThreadSummary, MessagePart, DelegationResultPage, DelegationWaitResult, RpcParams, ThreadId, Turn, Usage } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { Connection } from '../router.ts';
import { invalidParams, messageOf, refused } from '../errors.ts';
import { spoken } from '../coordination-lookup.ts';
import { usageGroups } from '../journal/usage-sums.ts';
import { journalLocked } from '../journal/write-lock.ts';
import { usageTotal } from '../usage.ts';
import { awaitingChildResult, taskTurn } from './completion.ts';
import { clearComposerResult, hasComposerResult, pendingComposerResults } from './composer-results.ts';
import { worktreeLine } from './messages.ts';
import { sentBack } from '../workflows/follow-up.ts';

const DELEGATION_WAIT_DEFAULT_MS = 600_000;
const DELEGATION_WAIT_MAX_MS = 3_600_000;
const PAGE_CHARS = 16_000;

function delegationWaitTimeout(value: number | undefined): number {
  const timeout = value === undefined ? DELEGATION_WAIT_DEFAULT_MS : value;
  if (!Number.isInteger(timeout) || timeout < 0 || timeout > DELEGATION_WAIT_MAX_MS) throw invalidParams('timeoutMs: expected an integer from 0 to 3600000');
  return timeout;
}

export function directChildren(core: Core, threadId: ThreadId, agentId?: ThreadId): ThreadId[] {
  if (typeof threadId !== 'string' || !threadId) throw invalidParams('threadId: expected a nonempty string');
  if (agentId !== undefined && (typeof agentId !== 'string' || !agentId)) throw invalidParams('agentId: expected a nonempty string');
  const parent = core.threads.require(threadId);
  if (parent.parentThreadId) throw refused('threadId: expected the parent of direct delegated children');
  const rows = core.journal.db.query('SELECT thread_id FROM delegated_agents WHERE root_id = ? ORDER BY rowid').all(threadId) as { thread_id: string }[];
  // A child on another machine of the group, as that machine last reported it.
  const elsewhere = core.delegation.remote.childIds(threadId);
  if (agentId !== undefined && !rows.some(row => row.thread_id === agentId && core.journal.getThread(agentId)?.parentThreadId === threadId) && !elsewhere.includes(agentId)) throw refused('agentId: expected a direct delegated child of threadId');
  const ids = [...rows.map(row => row.thread_id), ...elsewhere];
  return agentId === undefined ? ids : ids.filter(id => id === agentId);
}

export function delegatedResultPage(core: Core, params: RpcParams<'delegation.result'>): DelegationResultPage {
  // A council member is no delegated agent, and a round's message names this command for the answer it cut.
  if (!core.council.memberOf(params.threadId, params.agentId)) directChildren(core, params.threadId, params.agentId);
  return resultPageOf(core, params.agentId, params.turnId, params.offset, params.limit);
}

/** The most characters of a final answer automatic mail and views carry, the note on the rest included. */
export const RESULT_TEXT = 4000;

/** The turns a child that owns a pull request answers quietly: that pull request's news and its own background work. */
const QUIET_OPERATIONS = new Set<string>(['pull-request', 'background']);

/**
 * Whether a child's result goes to its parent's conversation only (`AgentLetter.quiet`): it answers its pull
 * request's news or its own background work and still watches a pull request. The parent's agent wakes for what
 * the child writes to it, and for its result once it watches nothing (`docs/delegation.md`). Read when the result is
 * sent, after a worktree settles: a watch that ended meanwhile makes it a result that wakes.
 */
export function quietResult(core: Core, childId: ThreadId, turn: Turn): boolean {
  return turn.status === 'done' && QUIET_OPERATIONS.has(turn.execution?.operation ?? '') && core.pullRequestWatches.of(childId).length > 0;
}

/** Send the result once the worktree outcome is known, keeping the branch note intact. */
export function sendChildResult(core: Core, turn: Turn, child: ThreadSummary, parentId: string, remote: boolean, live: BackgroundTask[], followUp: boolean): void {
  const delegation = core.delegation;
  const checkpoint = live.length > 0;
  const head = checkpoint
    ? `${child.title}: waiting on its background work (${[...new Set(live.map(task => task.description.trim() || task.kind))].join(', ').slice(0, 600)})\nCheckpoint, not its final result: that work wakes it and its final result follows.`
    : `${child.title}: ${turn.status}`;
  const worktree = checkpoint ? undefined : delegation.worktrees.get(child.id);
  const tail = worktree ? `\n${worktreeLine(worktree)}${remote ? ` It is on ${core.coordination.identity().name}, where the branch stays.` : ''}` : '';
  const result = delegation.result(turn, followUp && !delegation.delegated(child.id) ? 'thread' : 'delegate', RESULT_TEXT - head.length - 1 - tail.length);
  const text = `${`${head}\n${result ?? 'No text result was returned.'}`.slice(0, RESULT_TEXT - tail.length)}${tail}`;
  const requestId = `result:${turn.id}`;
  const owed = hasComposerResult(core, turn.id);
  const send = () => {
    if (remote) delegation.remote.letter(child.id, { origin: 'result', requestId, text, ...(checkpoint ? { checkpoint: true } : owed ? { owed: true } : {}) });
    else delegation.send({ threadId: child.id, toThreadId: parentId, requestId, text }, 'result', {
      ...(checkpoint ? { checkpoint: true } : {}), ...(quietResult(core, child.id, turn) ? { quiet: true } : {}),
    });
  };
  // Sent once however often it is tried: the request id names the turn.
  core.journal.unattended.run('subagent result', () => {
    try {
      if (owed) core.bus.afterCommit(() => core.journal.db.transaction(() => {
        send();
        clearComposerResult(core, turn.id);
      })());
      else send();
    } catch (error) {
      if (journalLocked(error)) throw error;
      core.log('warn', `delegation result ${child.id}: ${messageOf(error)}`);
    }
  });
}

/** Resolve the current recipient, dropping obligations for teams that can no longer receive them. */
function composerResultRoute(core: Core, turn: Turn, rootId?: string) {
  const child = core.journal.getThread(turn.threadId);
  if (rootId !== undefined && child?.parentThreadId !== rootId) return null;
  const parent = child?.parentThreadId ? core.journal.getThread(child.parentThreadId) : null;
  const link = child && !child.parentThreadId ? core.delegation.remote.parentOf(child.id) : undefined;
  const config = parent ? core.delegation.config(parent.id) : null;
  if (!child || child.archived || (parent ? parent.archived || !config?.enabled : !link)) {
    clearComposerResult(core, turn.id);
    return null;
  }
  return config?.paused ? null : { child, parentId: parent?.id ?? link!.parentId, remote: link !== undefined };
}

/** Finish pending result deliveries without stopping or settling any newer turn. */
export async function recoverComposerResults(core: Core, rootId?: string): Promise<void> {
  const recover = async (turn: Turn): Promise<void> => {
    let route = composerResultRoute(core, turn, rootId);
    if (!route) return;
    const { child } = route;
    const delegation = core.delegation;
    if ((child.status === 'idle' || child.status === 'error') && !delegation.hasMail(child.id) && taskTurn(core, child.id)?.id === turn.id) {
      await delegation.worktrees.settle(child.id);
      if (core.stopping || core.journal.isClosed()) return;
      route = composerResultRoute(core, turn, rootId);
    }
    if (route && hasComposerResult(core, turn.id)) sendChildResult(core, turn, route.child, route.parentId, route.remote, [], sentBack(core, child.id, turn));
  };
  // Resume may enqueue an explicit continuation before returning to the event loop.
  await Promise.resolve();
  if (core.stopping || core.journal.isClosed()) return;
  try { await Promise.all(pendingComposerResults(core).map(recover)); }
  catch (error) {
    if (!core.stopping && !core.journal.isClosed()) core.log('warn', `delegation results recovery failed: ${messageOf(error)}`);
  }
}

/**
 * A delegated agent at rest whose last pull request watch ended without a wake (it merged or closed the pull
 * request itself, or someone unwatched it): its last result went to the parent quietly, so it goes again, this
 * time to the parent's agent. Called before the watch change is announced, which may retire the agent.
 */
export function resendQuietResult(core: Core, childId: ThreadId): void {
  const thread = core.journal.getThread(childId);
  if (!thread?.parentThreadId || thread.archived || thread.status !== 'idle' || !core.delegation.delegated(childId) || core.pullRequestWatches.of(childId).length > 0) return;
  const row = core.journal.db.query("SELECT data FROM delegation_messages WHERE sender_id = ? AND recipient_id = ? AND request_id LIKE 'result:%' ORDER BY created_at DESC, rowid DESC LIMIT 1").get(childId, thread.parentThreadId) as { data: string } | null;
  const last = row ? JSON.parse(row.data) as AgentLetter : null;
  if (!last?.quiet) return;
  try {
    core.delegation.send({ threadId: childId, toThreadId: thread.parentThreadId, requestId: `result:${last.id}:watch-ended`, text: last.text }, 'result');
  } catch (error) { core.log('warn', `delegation result ${childId}: ${messageOf(error)}`); }
}

/**
 * How a reader of a cut answer reaches the rest: `delegate`, the child's
 * parent with `boite delegate result`; `thread`, any thread allowed to read
 * the child with `boite threads read --entry`.
 */
export type ResultRest = 'delegate' | 'thread';

/**
 * The final answer of a finished turn, or its error, in at most `max`
 * characters. A longer answer ends on a note that names its length and the
 * exact command and offset of the rest, so nothing past the cut is lost.
 */
export function turnResult(core: Core, turn: Turn | null, rest: ResultRest = 'delegate', max = RESULT_TEXT): string | null {
  if (!turn || turn.status === 'queued' || turn.status === 'running') return null;
  // Each message's first 4,001 characters: the answer shown is the last message that says something.
  const rows = core.journal.db.query(`SELECT id, rowid AS position, substr((SELECT group_concat(substr(json_extract(value, '$.text'), 1, 4001), char(10))
    FROM json_each(messages.parts) WHERE json_extract(value, '$.type') = 'text'), 1, 4001) AS answer
    FROM messages WHERE thread_id = ? AND turn_id = ? AND role = 'assistant'
    AND json_extract(parts, '$[0].proof') IS NULL
    AND NOT (json_array_length(parts) = 1 AND json_extract(parts, '$[0].type') = 'artifact')
    ORDER BY rowid DESC LIMIT 8`).all(turn.threadId, turn.id) as { id: string; position: number; answer: string | null }[];
  for (const row of rows) {
    const answer = row.answer?.trim();
    if (!answer) continue;
    // Lengths in characters (code points), as `delegation.result` counts them, summed in SQLite: the whole text never reaches here.
    const text = `SELECT m.rowid AS position, json_extract(p.value, '$.text') AS text FROM messages m, json_each(m.parts) p
      WHERE m.thread_id = ?1 AND m.turn_id = ?2 AND m.role = 'assistant' AND json_extract(p.value, '$.type') = 'text'
      AND json_extract(p.value, '$.proof') IS NULL`;
    const size = core.journal.db.query(`WITH parts AS (${text}) SELECT
      COALESCE(SUM(CASE WHEN position = ?3 THEN length(text) END), 0) + MAX(SUM(position = ?3) - 1, 0) AS own,
      COALESCE(SUM(CASE WHEN position < ?3 THEN length(text) + 1 END), 0) AS before,
      COALESCE(SUM(length(text)), 0) + MAX(COUNT(*) - 1, 0) AS total FROM parts`).get(turn.threadId, turn.id, row.position) as { own: number; before: number; total: number };
    if ([...row.answer!].length >= size.own && answer.length <= max) return answer;
    // `delegate` counts characters from the start of the turn's answer; `thread`, UTF-16 units of the
    // message as `threads read` shows it, errors included, so the cut is taken from that text.
    const raw = rest === 'delegate' ? row.answer! : spoken(JSON.parse((core.journal.db.query('SELECT parts FROM messages WHERE id = ?').get(row.id) as { parts: string }).parts) as MessagePart[]).slice(0, 4001);
    const lead = raw.length - raw.trimStart().length;
    const note = (at: number) => rest === 'delegate'
      ? `\n[Cut at character ${at} of ${size.total}. The rest: boite delegate result ${turn.threadId} ${turn.id} ${at}]`
      : `\n[Cut at character ${at} of this message. The rest: boite threads read ${turn.threadId} --entry ${row.id} --offset ${at}]`;
    let kept = raw.trim().slice(0, Math.max(0, max - note(Number.MAX_SAFE_INTEGER).length));
    const last = kept.charCodeAt(kept.length - 1);
    if (last >= 0xd800 && last <= 0xdbff) kept = kept.slice(0, -1);
    return `${kept}${note(rest === 'delegate' ? size.before + lead + [...kept].length : lead + kept.length)}`;
  }
  return turn.error ?? null;
}

/** What a team's children and the parent's delegation turns spent on this machine. */
export function teamUsage(core: Core, rootId: string): Usage {
  return usageTotal(core, usageGroups(core.journal.db, { where: `t.thread_id IN (SELECT thread_id FROM delegated_agents WHERE root_id = ?)
    OR (t.thread_id = ? AND json_extract(t.execution, '$.operation') = 'delegation')` }, rootId, rootId));
}

/** Validate a page before reading it here or asking another machine for it. */
export function resultPageParams(turnId: unknown, offsetParam?: unknown, limitParam?: unknown): { turnId: string; offset: number; limit: number } {
  if (typeof turnId !== 'string' || !turnId) throw invalidParams('turnId: expected a nonempty string');
  const offset = offsetParam === undefined ? 0 : offsetParam;
  const limit = limitParam === undefined ? PAGE_CHARS : limitParam;
  if (typeof offset !== 'number' || !Number.isInteger(offset) || offset < 0) throw invalidParams('offset: expected a nonnegative integer');
  if (typeof limit !== 'number' || !Number.isInteger(limit) || limit < 1 || limit > PAGE_CHARS) throw invalidParams('limit: expected an integer from 1 to 16000');
  return { turnId, offset, limit };
}

/** A page of a child's answer to one turn: read here for a parent here, or for its parent on another machine. */
export function resultPageOf(core: Core, agentId: ThreadId, turnIdParam: unknown, offsetParam?: unknown, limitParam?: unknown): DelegationResultPage {
  const { turnId, offset, limit } = resultPageParams(turnIdParam, offsetParam, limitParam);
  const turn = core.journal.getTurn(turnId);
  if (!turn || turn.threadId !== agentId || turn.status === 'queued' || turn.status === 'running') throw refused('turnId: expected a terminal turn of the named direct child');
  // Slice in SQLite before crossing into JS: tool payloads and the unbounded
  // complete answer never become RPC response or process-memory strings.
  const parts = `SELECT m.rowid AS message_order, CAST(p.key AS INTEGER) AS part_order, json_extract(p.value, '$.text') AS text
    FROM messages m, json_each(m.parts) p WHERE m.thread_id = ?1 AND m.turn_id = ?2
    AND m.role = 'assistant' AND json_extract(p.value, '$.type') = 'text' AND json_extract(p.value, '$.proof') IS NULL`;
  const count = core.journal.db.query(`WITH parts AS (${parts}) SELECT COALESCE(SUM(length(text)), 0) + MAX(COUNT(*) - 1, 0) AS total FROM parts`).get(agentId, turnId) as { total: number };
  if (offset > count.total) throw invalidParams(`offset: expected an integer from 0 to ${count.total}`);
  const row = core.journal.db.query(`WITH parts AS (${parts}), segments AS (
    SELECT message_order, part_order, CASE WHEN ROW_NUMBER() OVER (ORDER BY message_order, part_order) = 1 THEN text ELSE char(10) || text END AS text FROM parts
  ), positions AS (
    SELECT *, COALESCE(SUM(length(text)) OVER (ORDER BY message_order, part_order ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING), 0) AS start FROM segments
  ) SELECT COALESCE(group_concat(piece, ''), '') AS text FROM (
    SELECT substr(text, MAX(1, ?3 - start + 1), MIN(?4 - MAX(0, start - ?3), length(text) - MAX(0, ?3 - start))) AS piece
    FROM positions WHERE start < ?3 + ?4 AND start + length(text) > ?3 ORDER BY message_order, part_order
  )`).get(agentId, turnId, offset, limit) as { text: string };
  let text = row.text.slice(0, PAGE_CHARS);
  // Never end a bounded page halfway through a surrogate pair.
  const last = text.charCodeAt(text.length - 1);
  if (last >= 0xd800 && last <= 0xdbff) text = text.slice(0, -1);
  const next = offset + Array.from(text).length;
  return { resultRef: { agentId, turnId }, text, offset, nextOffset: next < count.total ? next : null, total: count.total };
}

/** Event-driven waits own no provider input and have no effect on automatic mail. */
export class DelegationWaits {
  readonly #pending = new Set<() => void>();
  #closed = false;
  /** `settling`: a child whose turn ended while its worktree is still being looked at has not answered yet. */
  readonly #core: Core;
  readonly #agents: (threadId: ThreadId) => DelegatedAgent[];
  readonly #settling: (threadId: ThreadId) => boolean;

  constructor(core: Core, agents: (threadId: ThreadId) => DelegatedAgent[], settling: (threadId: ThreadId) => boolean = () => false) {
    this.#core = core;
    this.#agents = agents;
    this.#settling = settling;
  }
  get size(): number { return this.#pending.size; }

  wait(params: RpcParams<'delegation.wait'>, connection?: Connection): Promise<DelegationWaitResult> {
    const timeout = delegationWaitTimeout(params.timeoutMs);
    directChildren(this.#core, params.threadId, params.agentId);
    if (this.#closed || this.#core.stopping) return Promise.reject(refused('delegation.wait: the core is stopping'));
    return new Promise((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      let off = () => {};
      let offClose = () => {};
      let settled = false;
      const cleanup = () => { settled = true; offClose(); off(); if (timer !== undefined) clearTimeout(timer); this.#pending.delete(cancel); };
      const cancel = () => { cleanup(); reject(refused('delegation.wait: the core is stopping')); };
      const inspect = (timedOut = false) => {
        if (settled) return;
        try {
          directChildren(this.#core, params.threadId, params.agentId);
          const agents = this.#agents(params.threadId).filter(agent => params.agentId === undefined || agent.thread.id === params.agentId);
          // A child that ended its turn to wait on its background work has not answered yet.
          const waiting = (params.agentId === undefined && this.#core.council.running(params.threadId)) || agents.some(agent =>
            (agent.machine !== undefined && this.#core.delegation.remote.child(params.threadId, agent.thread.id)?.state?.restarting === true)
            || awaitingChildResult(this.#core, agent) || this.#settling(agent.thread.id));
          // A child stopped on a question or an approval waits on someone: its running turn would hold the wait to its timeout.
          const asks = agents.some(agent => agent.needsInput?.some(need => need.kind === 'permission' || need.blocking));
          if (waiting && !asks && !timedOut) return;
          cleanup();
          resolve({ state: asks ? 'needs_input' : waiting ? 'waiting_for_children' : params.agentId && agents.some(agent => agent.settlement === 'result_available') ? 'result_available' : 'settled', timedOut: timedOut && !asks, agents });
        } catch (error) { cleanup(); reject(error); }
      };
      this.#pending.add(cancel);
      off = this.#core.bus.onCommitted(name => {
        if (name === 'turn.finished' || name === 'delegation.changed' || name === 'thread.removed' || name === 'council.changed') inspect();
      });
      timer = setTimeout(() => inspect(true), timeout);
      timer.unref?.();
      offClose = connection?.onClose?.(() => { cleanup(); reject(refused('delegation.wait: connection closed')); }) ?? (() => {});
      // Register first: completion between admission and this read cannot be missed.
      inspect();
    });
  }

  close(): void { this.#closed = true; for (const cancel of [...this.#pending]) cancel(); }
}
