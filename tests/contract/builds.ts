import type { Scenario } from './scenarios.ts';

export const BUILDS_SCENARIOS: Record<string, Scenario> = {
  'builds.list says why a machine does not lend itself, and builds.runs names no run for a conversation without one': async env => {
    const { fleet, lends, machines } = await env.call('builds.list', {});
    if (lends && !fleet) throw new Error('a machine without a fleet lends itself');
    const wrong = machines.find(machine => machine.lends === (machine.why !== undefined));
    if (wrong) throw new Error(`a reason goes with a machine that does not lend itself, and with no other: ${JSON.stringify(wrong)}`);
    const provider = (await env.call('providers.list', {})).loaded.find(entry => entry.protocol === 'echo');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider?.id);
    if (!provider || !account) throw new Error('no echo account');
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'builds' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: provider.id, accountId: account.id, title: 'builds' });
    const runs = await env.call('builds.runs', { threadId: thread.id });
    if (runs.length !== 0) throw new Error(`a new conversation has runs: ${JSON.stringify(runs)}`);
  },
};
