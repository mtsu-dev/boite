import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const AGENT_CHANGES_SCENARIOS: Record<string, Scenario> = {
  'a conversation whose calls changed no file lists no change outside Git, and the diff of a file it never changed is refused on path': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'changes' });
    const { id: threadId } = await env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'changes' });
    await env.call('turns.start', { threadId, prompt: 'hello' });
    await until('the turn to finish', async () => !['queued', 'running', 'waiting'].includes((await env.call('threads.list', { includeArchived: true })).find(entry => entry.id === threadId)!.status));

    const { changes } = await env.call('files.changes', { threadId });
    check(Array.isArray(changes) && changes.length === 0, `expected no change, got ${JSON.stringify(changes)}`);

    let error: unknown = null;
    try { await env.call('files.changeDiff', { threadId, path: 'never-written.txt' }); } catch (caught) { error = caught; }
    check(error !== null, 'the diff of a file no call changed was answered');
    const { code, data } = failure(error);
    check(code === RpcErrorCode.Refused && data['field'] === 'path', `expected a refusal on path, got ${code} ${JSON.stringify(data)}`);
  },
};
