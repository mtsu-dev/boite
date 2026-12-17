import { RpcErrorCode, type ThreadSummary } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/* The host access methods, the same on the real core and the in-memory client. Who may ask, the grant and its stream: packages/core/test/host-access.test.ts. */

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function echoThread(env: ContractEnv): Promise<ThreadSummary> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const project = await env.call('projects.add', { path: await env.newFolder(), name: 'host' });
  return env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'host' });
}

async function refusal(call: Promise<unknown>): Promise<number> {
  try { await call; } catch (error) { return failure(error).code; }
  throw new Error('the call was taken');
}

export const HOST_ACCESS_SCENARIOS: Record<string, Scenario> = {
  'host access: an ordinary conversation never asks, has no card to answer, and closing nothing closes nothing': async (env: ContractEnv) => {
    const thread = await echoThread(env);
    const asked = await refusal(env.call('host.request', { threadId: thread.id, reason: 'The disk is full' }));
    check(asked === RpcErrorCode.Refused, `an ordinary conversation asking answered ${asked}`);
    const status = await env.call('host.status', { threadId: thread.id });
    check(status.access === null, `status answered ${JSON.stringify(status)}`);
    const list = await env.call('host.list', {});
    check(list.access.length === 0, `list answered ${JSON.stringify(list)}`);
    const answered = await refusal(env.call('host.answer', { threadId: thread.id, requestId: 'hst_none', decision: 'grant' }));
    check(answered === RpcErrorCode.NotFound, `answering no card answered ${answered}`);
    const closed = await env.call('host.close', { threadId: thread.id });
    check(!closed.closed && closed.access === null, `close answered ${JSON.stringify(closed)}`);
  },
  'host access: the owner turns the switch on with a boolean, and anything else is refused naming the field': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const selection = { providerId: provider.id, accountId: account.id, model: null, effort: null, permissionMode: 'default' as const };
    const value = { name: 'Host switch', domain: '', instructions: '', avatar: '', selection, status: 'paused' as const, projectIds: [] };
    let refused: { code: number; message: string } | null = null;
    try { await env.call('agents.profile.save', { value: { ...value, hostAccess: 'yes' as never } }); } catch (error) { refused = { code: failure(error).code, message: error instanceof Error ? error.message : String(error) }; }
    check(refused !== null, 'a hostAccess that is not a boolean was saved');
    check(refused.code === RpcErrorCode.InvalidParams && refused.message.includes('hostAccess: expected a boolean'), `a hostAccess that is not a boolean answered ${JSON.stringify(refused)}`);
    const saved = await env.call('agents.profile.save', { value: { ...value, hostAccess: true } });
    check(saved.hostAccess === true, `the switch saved as ${JSON.stringify(saved.hostAccess)}`);
  },
};
