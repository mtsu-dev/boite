import { RpcErrorCode, type ThreadSummary } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/* `threads.jobWake`, the same on the real core and the in-memory client. Holds, Stop and delivery order: packages/core/test/job-wakes.test.ts. */

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function echoThread(env: ContractEnv): Promise<ThreadSummary> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const project = await env.call('projects.add', { path: await env.newFolder(), name: 'wakes' });
  return env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'wakes' });
}

export const JOB_WAKE_SCENARIOS: Record<string, Scenario> = {
  'threads.jobWake refuses a malformed job id, ignores an unknown thread or empty text, takes a wake once and answers duplicate after': async (env: ContractEnv) => {
    const thread = await echoThread(env);
    let error: unknown = null;
    try { await env.call('threads.jobWake', { threadId: thread.id, job: 'j 1', text: 'build ok' }); } catch (caught) { error = caught; }
    check(error !== null, 'a job id with a space was taken');
    const refused = failure(error);
    check(refused.code === RpcErrorCode.InvalidParams && refused.data['field'] === 'job', `a bad job id answered ${refused.code} on ${String(refused.data['field'])}`);
    const unknown = await env.call('threads.jobWake', { threadId: 'thr_missing', job: 'j1', text: 'build ok' });
    check(unknown.outcome === 'ignored' && unknown.reason === 'unknown or deleted thread', `an unknown thread answered ${JSON.stringify(unknown)}`);
    const empty = await env.call('threads.jobWake', { threadId: thread.id, job: 'j0', text: '   ' });
    check(empty.outcome === 'ignored' && empty.reason === 'empty text', `empty text answered ${JSON.stringify(empty)}`);
    const first = await env.call('threads.jobWake', { threadId: thread.id, job: 'j1', text: 'build ok' });
    check(first.outcome === 'started' || first.outcome === 'queued', `the first wake answered ${JSON.stringify(first)}`);
    const again = await env.call('threads.jobWake', { threadId: thread.id, job: 'j1', text: 'build ok' });
    check(again.outcome === 'duplicate', `the same job again answered ${JSON.stringify(again)}`);
  },
};
