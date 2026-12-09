import { RpcErrorCode, type ThreadSummary } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refusedOn(call: Promise<unknown>, field: string): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected a refusal on ${field}, the call succeeded`);
  const { code, data } = failure(error);
  check(code === RpcErrorCode.Refused && data['field'] === field, `expected a refusal on ${field}, got ${code} ${JSON.stringify(data)}`);
}

async function echoThread(env: ContractEnv): Promise<ThreadSummary> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const project = await env.call('projects.add', { path: await env.newFolder(), name: 'snooze' });
  return env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'snooze' });
}

export const THREAD_SNOOZE_SCENARIOS: Record<string, Scenario> = {
  'a thread put off for later comes back unread on time, null brings it back at once, and a past time or an archived thread is refused': async (env: ContractEnv) => {
    const thread = await echoThread(env);
    const threadId = thread.id;
    const later = Date.now() + 3_600_000;
    const put = await env.call('threads.snooze', { threadId, until: later });
    check(put.snoozedUntil === later, `the snoozed row: ${put.snoozedUntil}`);
    const listed = (await env.call('threads.list', {})).find(row => row.id === threadId);
    check(listed?.snoozedUntil === later, `the listed row: ${listed?.snoozedUntil}`);
    const shown = await env.call('threads.snooze', { threadId, until: null });
    check(shown.snoozedUntil == null && shown.unread === thread.unread, `the row shown again: ${JSON.stringify({ snoozedUntil: shown.snoozedUntil, unread: shown.unread })}`);

    let back: ThreadSummary | null = null;
    const off = env.on('thread.updated', row => { if (row.id === threadId && row.snoozedUntil === null) back = row; });
    try {
      await env.call('threads.snooze', { threadId, until: Date.now() + 200 });
      await until('the row to come back on time', () => back !== null);
      check((back as ThreadSummary | null)?.unread === true, 'the row came back read');
    } finally { off(); }

    await refusedOn(env.call('threads.snooze', { threadId, until: Date.now() - 1000 }), 'until');
    await refusedOn(env.call('threads.snooze', { threadId, until: Date.now() + 400 * 24 * 3_600_000 }), 'until');
    await env.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 });
    const archived = await env.call('threads.archive', { threadId, archived: true });
    check(archived.snoozedUntil == null, 'an archived row is still put off');
    await refusedOn(env.call('threads.snooze', { threadId, until: Date.now() + 3_600_000 }), 'threadId');
  },
};
