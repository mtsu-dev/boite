import { RpcErrorCode, type AgentProfile } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const raw = error as { code?: number; rpc?: { code?: number } };
  const got = (raw.rpc ?? raw).code;
  check(got === code, `expected code ${code}, got ${String(got)}`);
}

export const NOTEBOOK_SCENARIOS: Record<string, Scenario> = {
  'a mochi\'s notebooks are written, listed, read and recalled by name, and a call through its thread acts for it alone': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
    const tag = Math.random().toString(36).slice(2, 7);
    const mochis: AgentProfile[] = [];
    // Paused mochis: nothing runs, only their brains are read and written.
    const mochi = async (name: string) => {
      const agent = await env.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
      mochis.push(agent);
      return agent;
    };
    try {
      const ada = await mochi(`Ada${tag}`), bea = await mochi(`Bea${tag}`);
      const listed = async (agentId: string) => (await env.call('agents.notebooks.list', { agentId })).notebooks;
      check((await listed(ada.id)).length === 0, 'a new mochi has a notebook');

      const started = await env.call('agents.notebook.note', { agentId: ada.id, name: 'Release Train', text: 'Freeze on Monday quillwort', about: 'freeze dates' });
      check(started.name === 'release-train' && started.created && started.about === 'freeze dates', `the first note starts the notebook: ${JSON.stringify(started)}`);
      const placed = await env.call('agents.notebook.note', { agentId: ada.id, name: 'release-train', text: 'Lin signs', section: 'Owners' });
      check(!placed.created && /\n\n## Owners\n- \S+ Lin signs\n$/.test(placed.text), `a missing section is added with the line: ${JSON.stringify(placed.text)}`);
      check((await env.call('agents.notebook.get', { agentId: ada.id, name: 'Release-Train' })).text === placed.text, 'the notebook read back differs');
      const books = await listed(ada.id);
      check(books.length === 1 && books[0]!.name === 'release-train' && books[0]!.characters === placed.text.length, `the listing: ${JSON.stringify(books)}`);
      const found = await env.call('agents.memory.recall', { agentId: ada.id, query: 'quillwort' });
      check(found.hits.length === 1 && found.hits[0]!.source === 'notebook' && found.hits[0]!.where === 'release-train' && found.more === 0, `recall: ${JSON.stringify(found)}`);
      check((await env.call('agents.memory.recall', { agentId: bea.id, query: 'quillwort' })).hits.length === 0, 'another mochi recalls Ada\'s notebook');

      await refused(env.call('agents.notebook.note', { agentId: ada.id, name: '../MEMORY', text: 'x' }), RpcErrorCode.Refused);
      await refused(env.call('agents.notebook.get', { agentId: ada.id, name: 'garden' }), RpcErrorCode.Refused);
      await refused(env.call('agents.memory.recall', { agentId: ada.id, query: '  ' }), RpcErrorCode.InvalidParams);

      // A call through a mochi's thread reads its notebooks and never writes another mochi's.
      const { threadId } = await env.call('agents.open', { agentId: ada.id });
      check((await env.call('agents.notebooks.list', { threadId })).notebooks.length === 1, 'Ada\'s thread lists her notebook');
      await refused(env.call('agents.notebook.note', { threadId, agentId: bea.id, name: 'garden', text: 'x' }), RpcErrorCode.Refused);
      check((await listed(bea.id)).length === 0, 'a refused note wrote a notebook');
    } finally {
      const profiles = (await env.call('agents.snapshot', {})).profiles;
      for (const made of mochis) {
        const agent = profiles.find(profile => profile.id === made.id) ?? made;
        await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
};
