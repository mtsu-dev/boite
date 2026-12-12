import type { Database } from 'bun:sqlite';
import { DEFAULT_DELEGATION_CONFIG, type AgentLetter, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { Journal } from '../journal.ts';
import { AUTO_COMPACT } from '../threads/auto-compact.ts';

export const INCOMPLETE_PROVIDER_DELIVERY = 'Provider turn did not complete; not retried automatically';

/** Older journals can retain a queued marker after the turn has already run. */
export function stoppedQueuedLetter(journal: Journal, letter: AgentLetter): Pick<AgentLetter, 'status' | 'error'> | undefined {
  const prefix = 'Queued for provider turn ';
  if (!letter.error?.startsWith(prefix)) return undefined;
  const turn = journal.getTurn(letter.error.slice(prefix.length));
  if (turn?.threadId === letter.to.threadId) {
    if (turn.status === 'done') return { status: 'delivered', error: null };
    if (turn.startedAt !== null) return { status: 'uncertain', error: INCOMPLETE_PROVIDER_DELIVERY };
  }
  return { status: 'rejected', error: 'Agent stopped before provider delivery' };
}

/** A turn's delivery marker must match before the inbox page limit applies. */
export function delegationLetters(db: Database, threadId: string, status: AgentLetter['status'], { limit = 100, error }: { limit?: number; error?: string } = {}): AgentLetter[] {
  const rows = db.query(`SELECT data FROM delegation_messages WHERE recipient_id = ?1 AND status = ?2
    AND (?3 IS NULL OR json_extract(data, '$.error') = ?3) ORDER BY created_at, rowid LIMIT ?4`)
    .all(threadId, status, error ?? null, limit) as { data: string }[];
  return rows.map(row => JSON.parse(row.data) as AgentLetter);
}

/**
 * A recipient's received letters, oldest first: the page `delegationLetters`
 * reads, plus beyond it the mail that ends a result hold (any letter but a
 * result, and the newest one), so 100 held results never hide a question.
 */
export function inboxLetters(db: Database, threadId: string): AgentLetter[] {
  const page = delegationLetters(db, threadId, 'received');
  if (page.length < 100) return page;
  const rows = db.query(`SELECT data FROM (SELECT data FROM delegation_messages WHERE recipient_id = ?1 AND status = 'received'
    AND request_id NOT GLOB 'result:*' ORDER BY created_at, rowid LIMIT 100)
    UNION ALL SELECT data FROM (SELECT data FROM delegation_messages WHERE recipient_id = ?1 AND status = 'received' ORDER BY created_at DESC, rowid DESC LIMIT 1)`)
    .all(threadId) as { data: string }[];
  const letters = new Map(page.map(letter => [letter.id, letter]));
  for (const row of rows) { const letter = JSON.parse(row.data) as AgentLetter; if (!letters.has(letter.id)) letters.set(letter.id, letter); }
  return [...letters.values()].sort((a, b) => a.createdAt - b.createdAt);
}

/** Ordinary letters must still expire while paused; results wait without being materialized. */
export function pendingMail(db: Database): { root_id: string; recipient_id: string; data: string | null }[] {
  return db.query(`SELECT m.root_id, m.recipient_id, CASE WHEN m.request_id GLOB 'result:*' THEN NULL ELSE m.data END AS data
    FROM delegation_messages m LEFT JOIN settings s ON s.key = 'delegation:' || m.root_id
    WHERE m.status = 'received' AND (m.request_id NOT GLOB 'result:*' OR (
      CASE WHEN s.key IS NULL THEN ?1 ELSE json_extract(s.value, '$.enabled') END = 1
      AND COALESCE(json_extract(s.value, '$.paused'), ?2) = 0))`)
    .all(DEFAULT_DELEGATION_CONFIG.enabled ? 1 : 0, DEFAULT_DELEGATION_CONFIG.paused ? 1 : 0) as { root_id: string; recipient_id: string; data: string | null }[];
}

/** Expires stale mail and collects recipients whose teams are enabled and unpaused. */
export function sweepPendingMail(
  db: Database,
  configOf: (rootId: string) => { enabled: boolean; paused: boolean },
  expire: (letter: AgentLetter) => void,
): { pending: number; recipients: Set<string> } {
  const rows = pendingMail(db);
  const recipients = new Set<string>(), configs = new Map<string, { enabled: boolean; paused: boolean }>();
  for (const row of rows) {
    const letter = row.data === null ? null : JSON.parse(row.data) as AgentLetter;
    if (letter && letter.expiresAt <= Date.now()) { expire(letter); continue; }
    if (recipients.has(row.recipient_id)) continue;
    let config = configs.get(row.root_id);
    if (config === undefined) configs.set(row.root_id, config = configOf(row.root_id));
    if (config.enabled && !config.paused) recipients.add(row.recipient_id);
  }
  return { pending: rows.length, recipients };
}

/**
 * The letters one prompt carries, in order, at most `cap`: other mail first,
 * then the newest letter, then the oldest results, so the question, message or
 * last result that ends a hold is in the batch it sends.
 */
export function mailBatch(letters: AgentLetter[], cap = 4): AgentLetter[] {
  if (letters.length <= cap) return letters;
  const taken = new Set([...new Set([...letters.filter(letter => letter.origin !== 'result'), letters.at(-1)!, ...letters])].slice(0, cap));
  return letters.filter(letter => taken.has(letter));
}

/** `maxMs`: how long the oldest result an idle parent holds waits at most. Mutable for tests. */
export const RESULT_HOLD = { maxMs: 5 * 60_000 };
/** The status line of a held result. */
export const HELD_RESULT = 'Held until the other subagents finish, 5 min at most';
/** The child states that still owe their parent a result. */
const WORKING = new Set<ThreadSummary['status']>(['queued', 'running', 'waiting']);

/**
 * Until when an idle parent's results wait for a sibling at work, or null to
 * deliver them now: never past the oldest one's cap, nor the minute before the
 * parent's prompt cache lapses (the margin automatic compaction keeps). Read
 * from the letters' `createdAt`, so a restarted core holds them as long.
 */
export function resultHoldUntil(parent: ThreadSummary, letters: AgentLetter[], now = Date.now()): number | null {
  const oldest = Math.min(...letters.map(letter => letter.createdAt));
  let until = oldest + RESULT_HOLD.maxMs;
  const cache = parent.promptCache ?? null;
  const lapse = cache === null ? null : cache.at + cache.ttlSeconds * 1000;
  // A cache already cold when the first result came has nothing left to save.
  if (lapse !== null && lapse > oldest) until = Math.min(until, lapse - AUTO_COMPACT.cacheMarginMs);
  return until > now ? until : null;
}

/**
 * Whether an idle parent's waiting letters are all results that wait for a
 * sibling still at work, so children finishing minutes apart open one parent
 * turn (`docs/internals/delegation.md#results-for-an-idle-parent`). Their
 * senders do not count; a stopped, paused or failed child is not at work, one
 * whose worktree settles is. `held` marks each letter with why once.
 */
export function holdResults(core: Core, parent: ThreadSummary, waiting: AgentLetter[], held: (letter: AgentLetter, why: string) => void): boolean {
  const delegation = core.delegation;
  if (parent.status !== 'idle' || parent.parentThreadId || delegation.remote.parentOf(parent.id)) return false;
  if (waiting.length === 0 || waiting.some(letter => letter.origin !== 'result')) return false;
  // A result before a letter already sent, in inbox order (created_at, rowid), was left over by a full prompt: it
  // goes in the next turn, held no more. A quiet letter is delivered when journaled, never in a prompt, so it does not count.
  if (core.journal.db.query(`SELECT 1 FROM delegation_messages sent, delegation_messages kept WHERE kept.id = ?2 AND sent.recipient_id = ?1
    AND sent.status IN ('delivered', 'uncertain') AND COALESCE(json_extract(sent.data, '$.quiet'), 0) = 0
    AND (sent.created_at > kept.created_at OR (sent.created_at = kept.created_at AND sent.rowid > kept.rowid)) LIMIT 1`).get(parent.id, waiting[0]!.id)) return false;
  const senders = new Set(waiting.map(letter => letter.from.threadId));
  const rows = core.journal.db.query('SELECT thread_id FROM delegated_agents WHERE root_id = ?').all(parent.id) as { thread_id: string }[];
  const working = rows.some(({ thread_id: id }) => {
    if (senders.has(id) || delegation.childStopped(id)) return false;
    const child = core.journal.getThread(id);
    return child !== null && !child.archived && (WORKING.has(child.status) || delegation.worktrees.isSettling(id));
    // A child elsewhere reports its worktree `active` until it settles after its turn, when its result follows.
  }) || delegation.remote.members(parent.id).some(agent => !senders.has(agent.thread.id) && !agent.thread.archived && (WORKING.has(agent.thread.status) || agent.worktree?.state === 'active'));
  if (!working || resultHoldUntil(parent, waiting) === null) return false;
  // The delegation tick looks again each second while mail waits, so the cap needs no timer of its own.
  for (const letter of waiting) if (letter.error !== HELD_RESULT) held(letter, HELD_RESULT);
  return true;
}
