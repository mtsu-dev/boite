import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const DEFAULT_SUBAGENT_ROUTE_SCENARIOS: Record<string, Scenario> = {
  'the owner default subagent model is saved for every conversation, a malformed one is refused, and null clears it': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const { models } = await env.call('providers.probe', { providerId: provider.id, accountId: account.id });
    const model = models.find(entry => !entry.legacy);
    check(model, 'no echo model');
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'default-route' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'default route' });

    const route = { providerId: provider.id, accountId: account.id, model: model.id, effort: null };
    const saved = await env.call('delegation.defaultRoute.set', { route });
    check(JSON.stringify(saved.route) === JSON.stringify(route), `the saved route: ${JSON.stringify(saved.route)}`);
    const view = await env.call('delegation.get', { threadId: thread.id });
    check(view.defaultRoute?.model === model.id && view.defaultApplies === true, `the view: ${JSON.stringify({ defaultRoute: view.defaultRoute, defaultApplies: view.defaultApplies })}`);

    let refusal: unknown = null;
    try { await env.call('delegation.defaultRoute.set', { route: { ...route, model: ' ' } }); } catch (error) { refusal = error; }
    check(refusal !== null && failure(refusal).code === RpcErrorCode.InvalidParams, `a blank model: ${refusal === null ? 'accepted' : failure(refusal).code}`);
    check((await env.call('delegation.get', { threadId: thread.id })).defaultRoute?.model === model.id, 'a refused route replaced the saved one');

    check((await env.call('delegation.defaultRoute.set', { route: null })).route === null, 'null did not clear the route');
    const cleared = await env.call('delegation.get', { threadId: thread.id });
    check(cleared.defaultRoute === null && cleared.defaultApplies === false, `the cleared view: ${JSON.stringify({ defaultRoute: cleared.defaultRoute, defaultApplies: cleared.defaultApplies })}`);
  },
};
