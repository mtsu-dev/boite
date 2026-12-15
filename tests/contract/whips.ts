import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/* `whips.record` and `whips.stats`, the same on the real core and the in-memory client. */

async function refused(call: Promise<unknown>, code: number, field: string): Promise<void> {
  let answer: unknown;
  try { answer = await call; } catch (error) {
    const { code: got, data } = failure(error);
    if (got !== code || data['field'] !== field) throw new Error(`expected code ${code} on ${field}, got code ${got} on ${String(data['field'])}`);
    return;
  }
  throw new Error(`expected code ${code} on ${field}, the call answered ${JSON.stringify(answer)}`);
}

export const WHIP_SCENARIOS: Record<string, Scenario> = {
  'whips.record names a conversation, keeps a private one and no conversation unnamed, and whips.stats sums them': async (env: ContractEnv) => {
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder() });
    const named = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Whipped' });
    const drafts = await env.call('projects.drafts', {});
    const hidden = await env.call('threads.create', { projectId: drafts.id, providerId: 'echo', accountId: account.id, incognito: true });
    const child = await env.call('delegation.spawn', { threadId: hidden.id, task: 'Private task', requestId: 'whip-child' });
    const start = Date.now() - 1;
    await env.call('whips.record', { threadId: named.id });
    await env.call('whips.record', { threadId: named.id });
    await env.call('whips.record', { threadId: hidden.id });
    await env.call('whips.record', { threadId: child.thread.id });
    await env.call('whips.record', { threadId: null });
    const stats = await env.call('whips.stats', { edges: [start, Date.now() + 1000] });
    const facts = { buckets: stats.buckets, total: stats.total, unattributed: stats.unattributed, threads: stats.threads.map(entry => [entry.threadId, entry.title, entry.count]) };
    const expected = { buckets: [5], total: 5, unattributed: 3, threads: [[named.id, 'Whipped', 2]] };
    if (JSON.stringify(facts) !== JSON.stringify(expected)) throw new Error(`expected ${JSON.stringify(expected)}, got ${JSON.stringify(facts)}`);
    if (stats.allTime < 5 || stats.lastAt === null || stats.lastAt < start) throw new Error(`all time ${stats.allTime}, last crack ${String(stats.lastAt)}`);
  },
  'whips refuse a conversation that does not exist and edges out of order': async (env: ContractEnv) => {
    await refused(env.call('whips.record', { threadId: 'thr_missing_whip' as never }), RpcErrorCode.NotFound, 'threadId');
    await refused(env.call('whips.stats', { edges: [5] }), RpcErrorCode.InvalidParams, 'edges');
    await refused(env.call('whips.stats', { edges: [9, 3] }), RpcErrorCode.InvalidParams, 'edges');
  },
};
