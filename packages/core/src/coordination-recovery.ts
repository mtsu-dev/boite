import { threadActive, type AgentLetter, type ThreadStatus } from '@boite/contracts';
import type { Core } from './core.ts';
import type { Journal } from './journal.ts';

export type AutoPauseReason = 'stop' | 'restart' | 'failure';
/** Settings key of the pause the core applied by itself, by thread; the owner's own pause has none. */
export const AUTO_PAUSE_PREFIX = 'coordination-autopause:';

/** Why a thread `heldByUser` may not write: `reason` is its automatic pause, none when the owner chose it. */
export function pausedRefusal(reason: unknown): string {
  return reason ? 'coordination paused: this conversation was stopped, and may write again once the user sends it a message'
    : 'coordination paused by the owner in Linked conversations';
}

function isRestartPause(reason: unknown): boolean {
  return reason === 'restart' || reason === true;
}

/** A new agent letter can lift a restart or failed wake, including an older automatic pause. */
export function wakesOnNewLetter(reason: unknown): boolean {
  return Boolean(reason) && reason !== 'stop';
}

/** Stop supersedes automatic pauses. A refused wake ends the restart delivery exception. */
export function replaceAutoPause(journal: Journal, pauseKey: string, reason: AutoPauseReason): void {
  if (reason === 'restart') return;
  const previous = journal.getSetting(pauseKey);
  if (reason === 'stop' ? wakesOnNewLetter(previous) : isRestartPause(previous)) journal.setSetting(pauseKey, reason);
}

/** The receipt survived before its wake. A restart pause holds the rest of the inbox. */
export function wakesAfterRestart(core: Core, letter: AgentLetter, localCoreId: string, pauseKey: string): boolean {
  if (letter.from.coreId !== localCoreId) return false;
  const reason = core.journal.getSetting(pauseKey);
  return isRestartPause(reason)
    && core.threads.spawns.answers(letter.from.threadId, letter.to, letter.id);
}

/**
 * Cores up to 2.2.0-nightly.20261224.1 recorded a turn their own restart cut as a Stop, so its agent
 * stayed silent until the user wrote. `since`: when that core's restart began at the earliest.
 */
function releaseRestartCuts(journal: Journal, since: number): void {
  const cut = journal.db.query(`SELECT s.key FROM settings s JOIN turns t
    ON t.rowid = (SELECT max(rowid) FROM turns WHERE thread_id = substr(s.key, length(?1) + 1))
    WHERE s.key GLOB ?1 || '*' AND s.value = '"stop"' AND t.status = 'stopped' AND t.stop_requested = 0 AND t.finished_at >= ?2`)
    .all(AUTO_PAUSE_PREFIX, since) as { key: string }[];
  for (const { key } of cut) journal.setSetting(key, 'restart' satisfies AutoPauseReason);
}

/** A restart keeps idle contacts reachable and holds interrupted work for a new wake. `olderCutsSince`: see `RestartHandoff`. */
export function pauseInterruptedCoordination(journal: Journal, pause: (threadId: string) => void, olderCutsSince?: number): void {
  const db = journal.db;
  if (olderCutsSince !== undefined) releaseRestartCuts(journal, olderCutsSince);
  const candidates = db.query(`SELECT settings.key, settings.value, threads.rowid FROM settings JOIN threads ON settings.key = 'coordination:' || threads.id
    WHERE threads.id NOT IN (SELECT thread_id FROM thread_deletions) AND (typeof(settings.value) <> 'text' OR NOT json_valid(settings.value))
    ORDER BY threads.rowid`).all() as { key: string; value: string; rowid: number }[];
  // Find the real parser error now; report it after the preceding recovery writes.
  const invalidConfig = candidates.find(({ value }) => { try { JSON.parse(value); return false; } catch { return true; } });
  const interrupted = db.query(`SELECT id, status, rowid FROM threads WHERE id NOT IN (SELECT thread_id FROM thread_deletions)
    AND (? IS NULL OR rowid <= ?) AND (status IN ('queued', 'running', 'waiting') OR rowid = ?
      OR id IN (SELECT thread_id FROM coordination_letters WHERE status IN ('queued', 'received', 'uncertain')))
    ORDER BY rowid`).all(invalidConfig?.rowid ?? null, invalidConfig?.rowid ?? null, invalidConfig?.rowid ?? null) as { id: string; status: ThreadStatus; rowid: number }[];
  for (const thread of interrupted) {
    if (thread.rowid === invalidConfig?.rowid) journal.getSetting(invalidConfig.key);
    // A retired team post can no longer wake the recipient, so it cannot hold their other mail either.
    const pending = db.query("SELECT 1 FROM coordination_letters WHERE thread_id = ? AND json_extract(data, '$.team') IS NULL AND (status IN ('queued', 'received') OR (status = 'uncertain' AND json_extract(data, '$.error') = 'Queued for provider delivery')) LIMIT 1").get(thread.id);
    if (pending || threadActive(thread.status)) pause(thread.id);
  }
}
