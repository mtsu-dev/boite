import { RpcErrorCode, type ThreadSummary, type WorkflowRun } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function failsWith(call: Promise<unknown>, code: number, what: string): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected ${what} to fail, the call succeeded`);
  const got = failure(error).code;
  check(got === code, `expected ${what} to fail with ${code}, got ${got}`);
}

async function echoThread(env: ContractEnv): Promise<ThreadSummary> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const project = await env.call('projects.add', { path: await env.newFolder(), name: 'checkpoints' });
  return env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'checkpoints' });
}

const status = (run: WorkflowRun, id: string) => run.nodes.find(node => node.id === id)?.status;

export const WORKFLOW_SCENARIOS: Record<string, Scenario> = {
  'a checkpoint holds the steps after it while a step that has not started changes or is skipped, then continue lets the run end': async (env: ContractEnv) => {
    const { id: threadId } = await echoThread(env);
    const plan = { name: 'Checkpoints', steps: [
      { id: 'first', task: 'First.', checkpoint: true },
      { id: 'second', after: ['first'], task: 'Second.' },
      { id: 'third', after: ['second'], task: 'Third.' },
    ] };
    const { id: runId } = await env.call('workflows.start', { threadId, plan, requestId: 'start' });
    const get = () => env.call('workflows.get', { threadId, runId });
    await until('the checkpoint to end', async () => status(await get(), 'first') === 'done');
    const held = await get();
    check(held.status === 'running' && status(held, 'second') === 'waiting' && held.nodes.find(n => n.id === 'second')?.instances.length === 0, `the run after the checkpoint: ${JSON.stringify(held.nodes.map(n => [n.id, n.status]))}`);

    const edited = await env.call('workflows.edit', { threadId, runId, step: { id: 'second', task: 'Second, changed.' }, requestId: 'edit' });
    check(edited.plan.steps.find(step => step.id === 'second')?.task === 'Second, changed.', 'the edit did not change the task');
    const again = await env.call('workflows.edit', { threadId, runId, step: { id: 'second', task: 'Second, changed.' }, requestId: 'edit' });
    check(again.id === runId, 'the same request answered another run');
    await failsWith(env.call('workflows.edit', { threadId, runId, step: { id: 'second', task: 'Other.' }, requestId: 'edit' }), RpcErrorCode.Refused, 'a requestId reused for other content');
    await failsWith(env.call('workflows.edit', { threadId, runId, step: { id: 'first', task: 'Late.' }, requestId: 'late' }), RpcErrorCode.Refused, 'an edit of a step that ran');
    await failsWith(env.call('workflows.edit', { threadId, runId, step: { id: 'nope', task: 'Nope.' }, requestId: 'nope' }), RpcErrorCode.InvalidParams, 'an edit of a step the run lacks');
    await failsWith(env.call('workflows.edit', { threadId, runId, step: { id: 'second', after: ['third'] }, requestId: 'cycle' }), RpcErrorCode.InvalidParams, 'an edit that makes a cycle');

    const skipped = await env.call('workflows.control', { threadId, runId, action: 'skip', stepId: 'third' });
    check(status(skipped, 'third') === 'skipped', `the skipped step: ${status(skipped, 'third')}`);
    await failsWith(env.call('workflows.control', { threadId, runId, action: 'skip', stepId: 'first' }), RpcErrorCode.Refused, 'a skip of a step that ran');
    await failsWith(env.call('workflows.control', { threadId, runId, action: 'skip' }), RpcErrorCode.InvalidParams, 'a skip that names no step');
    await failsWith(env.call('workflows.control', { threadId, runId, action: 'continue', stepId: 'second' }), RpcErrorCode.Refused, 'a continue of a step that is no checkpoint');

    await env.call('workflows.control', { threadId, runId, action: 'continue' });
    await until('the run to end', async () => (await get()).status === 'done');
    const done = await get();
    check(status(done, 'second') === 'done', `the step after the checkpoint: ${status(done, 'second')}`);
    await failsWith(env.call('workflows.control', { threadId, runId, action: 'continue' }), RpcErrorCode.Refused, 'a continue once the run ended');
  },
};
