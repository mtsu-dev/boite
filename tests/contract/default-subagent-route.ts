import { type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const DEFAULT_SUBAGENT_ROUTE_SCENARIOS: Record<string, Scenario> = {
  'a subagent inherits the current selection without a global override': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const { models } = await env.call('providers.probe', { providerId: provider.id, accountId: account.id });
    const model = models.find(entry => !entry.legacy);
    check(model, 'no echo model');
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'default-route' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, model: model.id, title: 'Inherited selection' });

    const view = await env.call('delegation.get', { threadId: thread.id });
    check(!('defaultRoute' in view) && !('defaultApplies' in view), 'the view still exposes a global override');
    const { thread: child } = await env.call('delegation.spawn', { threadId: thread.id, task: 'Report progress', requestId: 'inherit-route' });
    check(child.accountId === thread.accountId && child.providerId === thread.providerId && child.model === thread.model, 'the child did not inherit the conversation model');
  },
};
