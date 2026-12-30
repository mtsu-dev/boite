/**
 * Conversation storage, after `packages/core/src/transcripts/engine.ts`. No
 * file here: one conversation is archived from the start, and nothing else is
 * ever compacted.
 */
import { RpcErrorCode, TRANSCRIPT_READ_MAX_RECORDS, type ArchivedTranscript, type TranscriptProgress } from '@boite/contracts';
import { RpcFailure } from '../client';
import { T0 } from './shared';
import type { FakeContext, FakeMethods } from './context';

type TranscriptMethods = 'transcripts.progress' | 'transcripts.list' | 'transcripts.failures' | 'transcripts.read';

const DAY_MS = 86_400_000;
const ARCHIVED: ArchivedTranscript = {
  threadId: 't-archived-audit', title: 'Fix the flaky upload test', projectPath: 'C:\\src\\boite', provider: 'claude', model: 'claude-sonnet-5-5',
  createdAt: T0 - 40 * DAY_MS, updatedAt: T0 - 39 * DAY_MS, deletedAt: T0 - 20 * DAY_MS, compactedAt: T0 - 13 * DAY_MS, sessions: 2, records: 4, bytes: 18_240, failures: 1,
};
const RECORDS = [
  { k: 'user', t: T0 - 40 * DAY_MS, text: 'The upload test fails one run in five.' },
  { k: 'call', t: T0 - 40 * DAY_MS + 4000, call: 'c1', tool: 'Bash', input: { command: 'bun test upload' } },
  { k: 'result', t: T0 - 40 * DAY_MS + 9000, call: 'c1', out: 'error: expected 200, received 503', exit: 1 },
  { k: 'assistant', t: T0 - 40 * DAY_MS + 15_000, text: 'The retry reads the body twice: fixed.' },
];

export function transcriptMethods(ctx: FakeContext): Pick<FakeMethods, TranscriptMethods> {
  const progress: TranscriptProgress = { running: false, compacted: 0, erased: 0, freedBytes: 0, remaining: 0, lastError: null, finishedAt: null };
  const owner = (method: string): void => {
    if (ctx.bus.principal !== 'owner') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${method} is the owner's` });
  };
  const matches = (query: string | undefined, text: string): boolean => query === undefined || text.toLowerCase().includes(query.toLowerCase());
  return {
    'transcripts.progress': async () => { owner('transcripts.progress'); return progress; },
    'transcripts.list': async ({ query, limit } = {}) => {
      const hit = matches(query, ARCHIVED.title) || matches(query, ARCHIVED.projectPath ?? '') || ARCHIVED.threadId === query;
      return hit ? [structuredClone(ARCHIVED)].slice(0, Math.min(Math.max(1, limit ?? 50), 500)) : [];
    },
    'transcripts.failures': async ({ conversation, query, limit } = {}) => {
      if (conversation !== undefined && conversation !== ARCHIVED.threadId) return [];
      const failure = { threadId: ARCHIVED.threadId, sessionId: 'journal', line: 3, at: T0 - 40 * DAY_MS + 9000, kind: 'tool', tool: 'Bash', text: 'error: expected 200, received 503' };
      const hit = matches(query, failure.text) || matches(query, failure.tool) || matches(query, failure.kind);
      return hit ? [failure].slice(0, Math.min(Math.max(1, limit ?? 100), 1000)) : [];
    },
    'transcripts.read': async params => {
      const { conversation, sessionId, kinds, query, after, limit } = params ?? ({} as typeof params);
      if (typeof conversation !== 'string' || conversation.length === 0) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'conversation must be the id of an archived conversation; transcripts.list gives them', data: { field: 'conversation' } });
      if (conversation !== ARCHIVED.threadId && sessionId === undefined) return { sessionId: null, sessions: [], records: [], next: null };
      if (conversation !== ARCHIVED.threadId || (sessionId !== undefined && sessionId !== 'journal')) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `no session ${String(sessionId)} in the archive of ${conversation}`, data: { field: 'sessionId', expected: conversation === ARCHIVED.threadId ? ['journal'] : [] } });
      }
      const found = RECORDS.map((record, index) => ({ line: index + 1, record }))
        .filter(item => item.line > (after ?? 0) && (kinds === undefined || kinds.length === 0 || kinds.includes(item.record.k)) && matches(query, JSON.stringify(item.record)));
      const records = found.slice(0, Math.min(Math.max(1, limit ?? 100), TRANSCRIPT_READ_MAX_RECORDS));
      return { sessionId: 'journal', sessions: ['journal'], records, next: found.length > records.length ? records.at(-1)!.line : null };
    },
  };
}
