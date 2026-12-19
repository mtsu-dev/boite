/**
 * The journal's part of `boite mochi recall` (`recall.ts`), run by the journal's
 * reader worker (`journal-reads.ts`) on its own read-only connection. It reads
 * the message search index the app's search keeps (`journal/message-search.ts`),
 * no index of its own, and grades each match as that search does
 * (`gradeMessage`): every word must be in the message.
 *
 * Two kinds of message: the mochi's own thread before what its session still
 * holds (before its last compaction or its last new conversation, whichever
 * is later; nothing when neither happened), and the final answers (the last
 * assistant message of a turn) of the threads on its desk.
 */
import type { Database } from 'bun:sqlite';
import { gradeMessage, messageSearchTerms } from '@boite/contracts';

/** Matches read at most before grading, the newest first. */
const SCAN_MAX = 500;
/** How every driver writes a compaction part (`journal/thread-stats.ts`). */
const COMPACTION = '{"type":"compaction","trigger":"';
const TEXT = "(SELECT group_concat(coalesce(value->>'displayText', value->>'text'), char(10)) FROM json_each(CASE WHEN json_valid(m.parts) AND json_type(m.parts) = 'array' THEN m.parts ELSE '[]' END) WHERE value->>'type' = 'text')";

export interface RecallScan {
  query: string;
  /** The mochi's own thread, and when its current conversation began (`history-start:`), if it ever started a new one. */
  own: { threadId: string; startedAt: number | null } | null;
  desk: string[];
}
export interface RecallRow { threadId: string; role: 'user' | 'assistant'; at: number; snippet: string; score: number; own: boolean }

/** What the session of the own thread no longer holds: messages before this time; null when it holds them all. */
function ownBefore(db: Database, own: NonNullable<RecallScan['own']>): number | null {
  const compacted = db.query<{ at: number | null }, [string, string]>("SELECT max(created_at) AS at FROM messages WHERE thread_id = ? AND role <> 'user' AND instr(parts, ?) > 0").get(own.threadId, COMPACTION)?.at ?? null;
  const bounds = [compacted, own.startedAt].filter((at): at is number => at !== null);
  return bounds.length ? Math.max(...bounds) : null;
}

export function scanRecall(db: Database, scan: RecallScan): RecallRow[] {
  const terms = messageSearchTerms(scan.query);
  if (!terms.length) return [];
  const before = scan.own === null ? null : ownBefore(db, scan.own);
  if (before === null && !scan.desk.length) return [];
  // As the app's search: a quoted phrase as it is, a word of three letters or more as a prefix too.
  const match = terms.map(({ words, exact }) => `"${words.join(' ')}"${!exact && Array.from(words[0]!).length >= 3 ? '*' : ''}`).join(' AND ');
  const rows = db.query<{ threadId: string; role: 'user' | 'assistant'; at: number; body: string }, [string, string, number, string, number]>(`
    SELECT k.thread_id AS threadId, k.role AS role, k.created_at AS at, COALESCE(${TEXT}, '') AS body
    FROM messages_fts
    JOIN message_search_keys k ON k.id = messages_fts.rowid
    JOIN messages m ON m.id = k.message_id
    WHERE messages_fts MATCH ?1 AND (
      (k.thread_id = ?2 AND k.created_at < ?3)
      OR (k.role = 'assistant' AND k.thread_id IN (SELECT value FROM json_each(?4))
        AND NOT EXISTS (SELECT 1 FROM messages later WHERE later.thread_id = m.thread_id AND later.turn_id = m.turn_id
          AND later.role = 'assistant' AND later.created_at > m.created_at
          AND NOT (json_array_length(later.parts) = 1 AND json_extract(later.parts, '$[0].type') IN ('artifact', 'file'))))
    )
    ORDER BY messages_fts.rowid DESC LIMIT ?5`).all(match, scan.own?.threadId ?? '', before ?? -1, JSON.stringify(scan.desk), SCAN_MAX);
  return rows.flatMap(row => {
    const grade = gradeMessage(row.body, terms);
    return grade ? [{ threadId: row.threadId, role: row.role, at: row.at, own: row.threadId === scan.own?.threadId, ...grade }] : [];
  });
}
