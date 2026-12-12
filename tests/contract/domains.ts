import { agentFaceAvatar, mergedInstructionsParts, RpcErrorCode, type AgentProfile } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

/** The code and data of a refused call. */
async function refusal(call: Promise<unknown>): Promise<{ code: number; data: Record<string, unknown> }> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, 'the call succeeded');
  return failure(error);
}

export const DOMAIN_SCENARIOS: Record<string, Scenario> = {
  'a merged mochi lists a domain per mochi it was made of; a card renames one and rewrites its notebook\'s sections, refused once the notebook changed; only the owner saves': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
    const tag = Math.random().toString(36).slice(2, 7);
    const made: string[] = [];
    // Paused mochis: nothing runs, a merge only reads and writes their records and brains.
    const mochi = async (name: string, instructions = ''): Promise<AgentProfile> => {
      const agent = await env.call('agents.profile.save', { value: { name, domain: `${name} work`, instructions, avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
      made.push(agent.id);
      return agent;
    };
    try {
      const ada = await mochi(`Ada${tag}`, 'Ship on Fridays'), bea = await mochi(`Bea${tag}`);
      check((await env.call('agents.domains.list', { agentId: ada.id })).domains.length === 0, 'a mochi that is not merged has domains');
      await until('their first turns to end', async () => (await env.call('agents.snapshot', {})).status
        .filter(entry => entry.agentId === ada.id || entry.agentId === bea.id).every(entry => entry.state !== 'working' && entry.state !== 'queued'));
      const merged = await env.call('agents.merge', { agentIds: [ada.id, bea.id], into: bea.id, name: `Duo${tag}` });
      made.push(merged.agentId);
      const profile = (await env.call('agents.snapshot', {})).profiles.find(entry => entry.id === merged.agentId);
      check(profile?.domain === `Bea${tag}, Ada${tag}`, `the merged mochi's role: ${profile?.domain}`);
      const start = mergedInstructionsParts(profile.instructions);
      check(start !== null && start.own === '' && start.domains.map(domain => `${domain.from}:${domain.notebook}`).join() === `Bea${tag}:bea${tag},Ada${tag}:ada${tag}`, `Boite's start of its instructions: ${profile.instructions}`);

      const listed = await env.call('agents.domains.list', { agentId: merged.agentId });
      check(typeof listed.at === 'number' && listed.domains.length === 2, `its domains: ${JSON.stringify(listed)}`);
      const [first, second] = listed.domains;
      check(first!.name === `Bea${tag}` && first!.notebook === `bea${tag}` && first!.agentId === bea.id && first!.avatar === agentFaceAvatar(bea.id, '') && first!.role === `Bea${tag} work` && first!.instructions === '' && first!.rules === null && first!.problem === null,
        `Bea's domain: ${JSON.stringify(first)}`);
      check(second!.from === `Ada${tag}` && second!.instructions === 'Ship on Fridays' && second!.parts.length === 0, `Ada's domain: ${JSON.stringify(second)}`);

      // A card: a new name its card shows, a role and instructions its notebook holds.
      const saved = await env.call('agents.domain.save', { agentId: merged.agentId, notebook: `ada${tag}`, expectedRevision: second!.revision, name: 'Garden', role: 'Plants and seeds', instructions: 'Water on Mondays.\nNever on Sundays.' });
      check(saved.name === 'Garden' && saved.from === `Ada${tag}` && saved.notebook === `ada${tag}` && saved.role === 'Plants and seeds' && saved.instructions === 'Water on Mondays.\nNever on Sundays.' && saved.revision !== second!.revision, `the saved card: ${JSON.stringify(saved)}`);
      const book = (await env.call('agents.notebook.get', { agentId: merged.agentId, name: `ada${tag}` })).text;
      check(book.startsWith(`# ada${tag}: domain of Ada${tag}\n\n`) && book.includes('\n## Role\n\nPlants and seeds\n\n## Instructions\n\nWater on Mondays.\nNever on Sundays.\n\n## Memory\n'), `the notebook: ${book}`);
      const again = await env.call('agents.domains.list', { agentId: merged.agentId });
      check(again.domains.map(domain => domain.name).join() === `Bea${tag},Garden` && again.domains[1]!.revision === saved.revision, `the list after the save: ${JSON.stringify(again.domains.map(domain => [domain.name, domain.revision]))}`);

      // What its card read is no longer what the notebook holds: refused, nothing written.
      const stale = await refusal(env.call('agents.domain.save', { agentId: merged.agentId, notebook: `ada${tag}`, expectedRevision: second!.revision, name: 'Garden', role: 'Old', instructions: '' }));
      check(stale.code === RpcErrorCode.Refused && stale.data.reason === 'changed', `a stale card: ${JSON.stringify(stale)}`);
      await env.call('agents.notebook.note', { agentId: merged.agentId, name: `bea${tag}`, text: 'The gate code changed' });
      const noted = await refusal(env.call('agents.domain.save', { agentId: merged.agentId, notebook: `bea${tag}`, expectedRevision: first!.revision, name: 'Ops', role: '', instructions: '' }));
      check(noted.code === RpcErrorCode.Refused && noted.data.reason === 'changed', `a card the mochi's note made stale: ${JSON.stringify(noted)}`);
      const fresh = (await env.call('agents.domains.list', { agentId: merged.agentId })).domains[0]!;
      // A line that would end its section, and a text past what its notebook holds, are refused.
      const clash = await refusal(env.call('agents.domain.save', { agentId: merged.agentId, notebook: `bea${tag}`, expectedRevision: fresh.revision, name: 'Ops', role: '', instructions: 'Keep this\n## Memory\nand that' }));
      check(clash.code === RpcErrorCode.Refused && clash.data.field === 'instructions', `a heading in the instructions: ${JSON.stringify(clash)}`);
      const full = await refusal(env.call('agents.domain.save', { agentId: merged.agentId, notebook: `bea${tag}`, expectedRevision: fresh.revision, name: 'Ops', role: '', instructions: 'x'.repeat(40_000) }));
      check(full.code === RpcErrorCode.Refused && full.data.reason === 'full' && full.data.max === 32_000 - `# bea${tag}: domain of Bea${tag}`.length - 3 && typeof full.data.characters === 'number' && full.data.characters > 40_000, `past the cap: ${JSON.stringify(full)}`);
      const unknown = await refusal(env.call('agents.domain.save', { agentId: merged.agentId, notebook: 'garden', expectedRevision: fresh.revision, name: 'Ops', role: '', instructions: '' }));
      check(unknown.code === RpcErrorCode.Refused && unknown.data.field === 'notebook', `a notebook that is no domain: ${JSON.stringify(unknown)}`);
      check((await env.call('agents.domains.list', { agentId: merged.agentId })).domains[0]!.revision === fresh.revision, 'a refused save wrote the notebook');

      // A mochi neither reads nor saves its domains' cards: the owner does.
      const { threadId } = await env.call('agents.open', { agentId: merged.agentId });
      const agent = await env.peer({ agentThreadId: threadId });
      try {
        check((await refusal(agent.call('agents.domains.list', { agentId: merged.agentId }))).code === RpcErrorCode.Refused, 'a mochi listed its domains');
        check((await refusal(agent.call('agents.domain.save', { agentId: merged.agentId, notebook: `bea${tag}`, expectedRevision: fresh.revision, name: 'Ops', role: '', instructions: '' }))).code === RpcErrorCode.Refused, 'a mochi saved a card');
      } finally { agent.disconnect(); }

      // The undo still brings them back after the cards changed.
      check((await env.call('agents.merge.undo', { agentId: merged.agentId })).agentIds.join() === [bea.id, ada.id].join(), 'the undo after a card was saved');
    } finally {
      const profiles = (await env.call('agents.snapshot', {})).profiles;
      for (const id of made) {
        const agent = profiles.find(entry => entry.id === id);
        if (agent && agent.status !== 'archived') await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
};
