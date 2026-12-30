import type { ContractEnv, Scenario } from './scenarios.ts';

/* Conversation storage, the same on the real core and the in-memory client: the archive an audit queries. */

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const TRANSCRIPT_SCENARIOS: Record<string, Scenario> = {
  'the archive reads empty for an unknown conversation': async (env: ContractEnv) => {
    check((await env.call('transcripts.progress', {})).running === false, 'no pass runs by itself');

    const unknown = 'thr_no_such_conversation';
    check((await env.call('transcripts.list', { query: unknown })).length === 0, 'no archived conversation matches an unknown name');
    check((await env.call('transcripts.failures', { conversation: unknown })).length === 0, 'an unknown conversation lists no failure');
    const read = await env.call('transcripts.read', { conversation: unknown });
    check(read.sessionId === null && read.records.length === 0 && read.next === null, 'an unknown conversation reads empty');
  },
};
