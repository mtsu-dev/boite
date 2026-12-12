import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number, keys: string[]): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const { code: got, data } = failure(error);
  check(got === code, `expected code ${code}, got ${got}`);
  for (const key of keys) check(key in data, `the refusal's data has no ${key}: ${JSON.stringify(data)}`);
}

export const REWIND_SCENARIOS: Record<string, Scenario> = {
  'a rewind with keep is put back once with the same messages, and a rewind without keep leaves nothing to put back': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'rewind' });
    const { id: threadId } = await env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'rewind' });
    const idle = async () => !['queued', 'running', 'waiting'].includes((await env.call('threads.list', { includeArchived: true })).find(entry => entry.id === threadId)!.status);
    for (const prompt of ['first', 'second']) {
      await env.call('turns.start', { threadId, prompt });
      await until('the turn to finish', idle);
    }
    await env.call('threads.subscribe', { threadId });
    const shown = (await env.call('threads.get', { threadId })).messages.map(message => message.id);
    const messageId = (await env.call('threads.get', { threadId })).messages.findLast(message => message.role === 'user')!.id;

    const cut = await env.call('threads.rewind', { threadId, messageId, keep: true });
    check(!cut.thread.messages.some(message => message.id === messageId), 'the rewind left the message');
    const restored: unknown[] = [];
    const off = env.on('message.restored', payload => restored.push(payload));
    try {
      const back = await env.call('threads.unrewind', { threadId, messageId });
      check(JSON.stringify(back.thread.messages.map(message => message.id)) === JSON.stringify(shown), `the same messages come back: ${JSON.stringify(back.thread.messages.map(message => message.id))}`);
      check(back.files.status === 'restored' || back.files.status === 'unchanged', `files: ${JSON.stringify(back.files)}`);
      await until('message.restored', () => restored.length === 1);
      check(JSON.stringify(restored[0]) === JSON.stringify({ threadId, messageId }), `message.restored: ${JSON.stringify(restored[0])}`);
    } finally { off(); }
    await refused(env.call('threads.unrewind', { threadId, messageId }), RpcErrorCode.Refused, ['field', 'expected']);

    await env.call('threads.rewind', { threadId, messageId });
    await refused(env.call('threads.unrewind', { threadId, messageId }), RpcErrorCode.Refused, ['field', 'expected']);
  },
};
