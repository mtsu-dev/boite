import type { ThreadId, TurnId } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { TurnResult } from '../drivers/types.ts';

/** One line per driver attempt: how it ended and, for a failure, the cause the driver gave. */
export function logAttemptEnd(core: Core, threadId: ThreadId, turnId: TurnId, attempt: number, result: TurnResult, ms: number): void {
  const cause = result.status === 'error' ? `: ${result.diagnosticError ?? result.error ?? 'no reason given'}` : '';
  quiet(() => core.logs.record(result.status === 'error' ? 'warn' : 'info', `Attempt ${attempt} ended ${result.status} after ${Math.round(ms / 100) / 10} s${result.sessionLost ? ', the agent lost its session' : ''}${cause}`, {
    source: 'turns', event: 'turn.attempt.finished', threadId, turnId, durationMs: ms,
    data: { attempt, status: result.status, sessionLost: result.sessionLost === true, ...(result.usage ? { outputTokens: result.usage.outputTokens } : {}) },
  }));
}

/** A diagnostic storage failure must not break a turn: its result, its retries or its pause. */
export function quiet(write: () => void): void {
  try { write(); } catch { /* the turn goes on without the record */ }
}
