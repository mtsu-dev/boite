/**
 * Time `sessionReferenced`, asked before each provider session file is
 * removed, on a turns table the size of a busy journal.
 * Run: bun bench/session-referenced.ts [turns=200000] [asks=20]
 * The journal lives in a fresh temp directory; no provider process starts.
 */
import { startTestCore } from '../packages/core/test/harness.ts';
import { sessionReferenced, TURN_CHECKPOINT_SESSION, TURN_EXECUTION_SESSION } from '../packages/core/src/threads/native-sessions.ts';

const numbers = process.argv.slice(2).filter(value => /^\d+$/.test(value)).map(Number);
const turnCount = numbers[0] ?? 200_000;
const asks = numbers[1] ?? 20;
const h = await startTestCore();
try {
  const db = h.core.journal.db;
  const add = db.query("INSERT INTO turns (id, thread_id, status, queued_at, started_at, finished_at, usage, execution, checkpoint) VALUES (?, ?, 'done', ?, ?, ?, ?, ?, ?)");
  const usage = JSON.stringify({ inputTokens: 120_000, outputTokens: 4_000, cacheReadTokens: 90_000, cacheWriteTokens: 3_000, costUsd: 0.42 });
  db.transaction(() => {
    for (let i = 0; i < turnCount; i++) {
      const sessionId = crypto.randomUUID();
      add.run(`turn${i}`, `thread${i % 2_000}`, i, i, i + 1, usage,
        JSON.stringify({ providerId: 'claude', accountId: 'acct', model: 'claude-opus-5-5', effort: 'high', sessionId, cwd: '/home/user/projects/app/.boite/worktrees/wt-abcdefgh' }),
        i % 3 === 0 ? JSON.stringify({ sessionId, messageId: crypto.randomUUID() }) : null);
    }
  })();
  // What the first start of a core with the session indexes spends building them on this journal.
  db.exec('DROP INDEX IF EXISTS turns_execution_session; DROP INDEX IF EXISTS turns_checkpoint_session');
  const built = performance.now();
  db.exec(`CREATE INDEX turns_execution_session ON turns ${TURN_EXECUTION_SESSION}`);
  db.exec(`CREATE INDEX turns_checkpoint_session ON turns ${TURN_CHECKPOINT_SESSION}`);
  const indexBuildMs = performance.now() - built;
  db.exec('ANALYZE');
  const ids = Array.from({ length: asks }, () => crypto.randomUUID());
  const times = ids.map(id => { const s = performance.now(); sessionReferenced(db, id); return performance.now() - s; }).sort((a, b) => a - b);
  const total = times.reduce((sum, t) => sum + t, 0);
  console.log(JSON.stringify({ date: new Date().toISOString(), turns: turnCount, asks, medianMs: +times[asks >> 1]!.toFixed(1), maxMs: +times.at(-1)!.toFixed(1), totalMs: +total.toFixed(0), indexBuildMs: +indexBuildMs.toFixed(0), bun: Bun.version }));
} finally { await h.stop(); }
