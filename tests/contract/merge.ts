import { agentFaceAvatar, RpcErrorCode, type AgentProfile } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const got = failure(error).code;
  check(got === code, `expected code ${code}, got ${got}`);
}

export const MERGE_SCENARIOS: Record<string, Scenario> = {
  'two mochis merge into a new one named after neither, the old ones archived with a notebook each; only the owner merges, and the undo brings them back': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
    const tag = Math.random().toString(36).slice(2, 7);
    const made: string[] = [];
    // Paused mochis: nothing runs, the merge only reads and writes their records and brains.
    const mochi = async (name: string): Promise<AgentProfile> => {
      const agent = await env.call('agents.profile.save', { value: { name, domain: `${name} work`, instructions: '', avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
      made.push(agent.id);
      return agent;
    };
    try {
      const ada = await mochi(`Ada${tag}`), bea = await mochi(`Bea${tag}`);
      // The core holds a paused mochi's first turn until it resumes; the fake client runs it at once, so the screen waits for it to end.
      await until('their first turns to end', async () => (await env.call('agents.snapshot', {})).status
        .filter(entry => entry.agentId === ada.id || entry.agentId === bea.id).every(entry => entry.state !== 'working' && entry.state !== 'queued'));
      const preview = await env.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: bea.id });
      const listed = preview.candidates.find(candidate => candidate.agentId === ada.id);
      check(listed?.blocked === null && listed.status === 'paused' && listed.name === `Ada${tag}`, `Ada as the screen lists her: ${JSON.stringify(listed)}`);
      const plan = preview.plan;
      check(plan !== null && plan.into === bea.id && plan.agentIds.join() === [bea.id, ada.id].join() && plan.problems.length === 0, `the plan: ${JSON.stringify(plan)}, the mochis: ${JSON.stringify(preview.candidates.map(candidate => [candidate.name, candidate.blocked]))}`);
      check(plan.notebooks.slice(0, 2).map(book => `${book.name}:${book.from}`).join() === `bea${tag}:Bea${tag},ada${tag}:Ada${tag}`, `a notebook per mochi, named after it: ${JSON.stringify(plan.notebooks)}`);
      check((await env.call('agents.merge.preview', { agentIds: [ada.id] })).plan === null, 'one mochi has a plan');
      await refused(env.call('agents.merge', { agentIds: [ada.id], into: ada.id, name: 'Solo' }), RpcErrorCode.Refused);
      await refused(env.call('agents.merge', { agentIds: [ada.id, 'agt_profile_elsewhere'], into: ada.id, name: 'Solo' }), RpcErrorCode.Refused);

      // A mochi never merges, its own or any other.
      const { threadId } = await env.call('agents.open', { agentId: ada.id });
      const agent = await env.peer({ agentThreadId: threadId });
      try {
        await refused(agent.call('agents.merge.preview', { agentIds: [ada.id, bea.id] }), RpcErrorCode.Refused);
        await refused(agent.call('agents.merge', { agentIds: [ada.id, bea.id], into: ada.id, name: 'Duo' }), RpcErrorCode.Refused);
      } finally { agent.disconnect(); }

      const params = { agentIds: [ada.id, bea.id], into: bea.id, name: `Duo${tag}`, requestId: `merge-${tag}-0001` };
      const merged = await env.call('agents.merge', params);
      made.push(merged.agentId);
      check(merged.name === `Duo${tag}` && merged.from.join() === `Bea${tag},Ada${tag}` && typeof merged.threadId === 'string', `the merge: ${JSON.stringify(merged)}`);
      check((await env.call('agents.merge', params)).agentId === merged.agentId, 'the same request merged twice');
      const after = await env.call('agents.snapshot', {});
      const status = (id: string) => after.profiles.find(profile => profile.id === id)?.status;
      check(status(merged.agentId) === 'paused' && status(ada.id) === 'archived' && status(bea.id) === 'archived', `after the merge: ${[merged.agentId, ada.id, bea.id].map(status).join()}`);
      // Bea chose no face: the merged mochi wears the robot her id draws, not the one its own id would.
      const face = after.profiles.find(profile => profile.id === merged.agentId)?.avatar;
      check(face === agentFaceAvatar(bea.id, '') && face !== agentFaceAvatar(merged.agentId, ''), `the merged mochi's face: ${face}`);
      const info = after.status.find(entry => entry.agentId === merged.agentId)?.merged;
      check(info?.undo === null && info.from.map(old => old.name).join() === `Bea${tag},Ada${tag}`, `the merged mochi's status: ${JSON.stringify(info)}`);
      const books = (await env.call('agents.notebooks.list', { agentId: merged.agentId })).notebooks.map(book => book.name);
      check(books.includes(`ada${tag}`) && books.includes(`bea${tag}`), `the merged mochi's notebooks: ${books.join()}`);
      await refused(env.call('agents.merge', { agentIds: [ada.id, bea.id], into: bea.id, name: 'Again' }), RpcErrorCode.Refused);

      check((await env.call('agents.merge.undo', { agentId: merged.agentId })).agentIds.join() === [bea.id, ada.id].join(), 'the undo names the mochis it brought back');
      const back = await env.call('agents.snapshot', {});
      const now = (id: string) => back.profiles.find(profile => profile.id === id)?.status;
      check(now(ada.id) === 'paused' && now(bea.id) === 'paused' && now(merged.agentId) === 'archived', `after the undo: ${[ada.id, bea.id, merged.agentId].map(now).join()}`);
      check(back.status.find(entry => entry.agentId === merged.agentId)?.merged == null, 'an undone merge still offers its undo');
      await refused(env.call('agents.merge.undo', { agentId: merged.agentId }), RpcErrorCode.Refused);
    } finally {
      const profiles = (await env.call('agents.snapshot', {})).profiles;
      for (const id of made) {
        const agent = profiles.find(profile => profile.id === id);
        if (agent && agent.status !== 'archived') await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
};
