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

/** Paused mochis on the echo provider: nothing runs, a merge only reads and writes their records and brains. Each one's id goes to `made`. */
async function pausedMochis(env: ContractEnv, made: string[]): Promise<(name: string) => Promise<AgentProfile>> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
  return async (name: string): Promise<AgentProfile> => {
    const agent = await env.call('agents.profile.save', { value: { name, domain: `${name} work`, instructions: '', avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
    made.push(agent.id);
    return agent;
  };
}

/** The core holds a paused mochi's first turn until it resumes; the fake client runs it at once, so the screen waits for it to end. */
async function firstTurnsEnded(env: ContractEnv, agentIds: readonly string[]): Promise<void> {
  await until('their first turns to end', async () => (await env.call('agents.snapshot', {})).status
    .filter(entry => agentIds.includes(entry.agentId)).every(entry => entry.state !== 'working' && entry.state !== 'queued'));
}

async function archiveMade(env: ContractEnv, made: readonly string[]): Promise<void> {
  const profiles = (await env.call('agents.snapshot', {})).profiles;
  for (const id of made) {
    const agent = profiles.find(profile => profile.id === id);
    if (agent && agent.status !== 'archived') await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
  }
}

export const MERGE_SCENARIOS: Record<string, Scenario> = {
  'two mochis merge into a new one named after neither, the old ones archived with a notebook each; only the owner merges, and the undo brings them back': async (env: ContractEnv) => {
    const tag = Math.random().toString(36).slice(2, 7);
    const made: string[] = [];
    const mochi = await pausedMochis(env, made);
    try {
      const ada = await mochi(`Ada${tag}`), bea = await mochi(`Bea${tag}`);
      await firstTurnsEnded(env, [ada.id, bea.id]);
      // Ada's routine runs a command in her work folder, which stays: the plan counts it and the map names it. Neither folder holds a file.
      await env.call('agents.routine.save', { value: { agentId: ada.id, name: 'Sunday', prompt: 'Do Sunday.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, check: 'git status --short', nextAt: null, lastTurnId: null, lastScheduledAt: null } });
      const preview = await env.call('agents.merge.preview', { agentIds: [ada.id, bea.id], into: bea.id });
      const listed = preview.candidates.find(candidate => candidate.agentId === ada.id);
      check(listed?.blocked === null && listed.status === 'paused' && listed.name === `Ada${tag}`, `Ada as the screen lists her: ${JSON.stringify(listed)}`);
      const plan = preview.plan;
      check(plan !== null && plan.into === bea.id && plan.agentIds.join() === [bea.id, ada.id].join() && plan.problems.length === 0, `the plan: ${JSON.stringify(plan)}, the mochis: ${JSON.stringify(preview.candidates.map(candidate => [candidate.name, candidate.blocked]))}`);
      check(plan.notebooks.slice(0, 2).map(book => `${book.name}:${book.from}`).join() === `bea${tag}:Bea${tag},ada${tag}:Ada${tag}`, `a notebook per mochi, named after it: ${JSON.stringify(plan.notebooks)}`);
      check(plan.checks === 1 && plan.workFolders === undefined, `what stays in their work folders: ${JSON.stringify({ checks: plan.checks, workFolders: plan.workFolders })}`);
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
      const map = (await env.call('agents.brain.get', { agentId: merged.agentId })).memory;
      check(map.includes(`\n- Ada${tag}'s routines that run a command: "Ada${tag}: Sunday"; check that each works from your work folder before its next run.\n`) && !map.includes(`Bea${tag}'s routines`) && !map.includes('work folder stays'),
        `the merged mochi's map: ${map}`);
      await refused(env.call('agents.merge', { agentIds: [ada.id, bea.id], into: bea.id, name: 'Again' }), RpcErrorCode.Refused);

      check((await env.call('agents.merge.undo', { agentId: merged.agentId })).agentIds.join() === [bea.id, ada.id].join(), 'the undo names the mochis it brought back');
      const back = await env.call('agents.snapshot', {});
      const now = (id: string) => back.profiles.find(profile => profile.id === id)?.status;
      check(now(ada.id) === 'paused' && now(bea.id) === 'paused' && now(merged.agentId) === 'archived', `after the undo: ${[ada.id, bea.id, merged.agentId].map(now).join()}`);
      check(back.status.find(entry => entry.agentId === merged.agentId)?.merged == null, 'an undone merge still offers its undo');
      await refused(env.call('agents.merge.undo', { agentId: merged.agentId }), RpcErrorCode.Refused);
    } finally {
      await archiveMade(env, made);
    }
  },

  'rules past what a turn reads go whole to the notebook of each one\'s domain and the merged AGENTS.md says where; shared rules too long to fit even so are a problem': async (env: ContractEnv) => {
    const tag = Math.random().toString(36).slice(2, 7);
    const made: string[] = [];
    const mochi = await pausedMochis(env, made);
    try {
      const ada = await mochi(`Ada${tag}`), bea = await mochi(`Bea${tag}`);
      await firstTurnsEnded(env, [ada.id, bea.id]);
      const save = async (agentId: string, instructions: string) => {
        const brain = await env.call('agents.brain.get', { agentId });
        await env.call('agents.brain.save', { agentId, expectedRevision: brain.revision, instructions, memory: brain.memory });
      };
      const agentIds = [ada.id, bea.id];
      // The same marked block in both, kept once: with Boite's start and the line that says where each one's own went, past what the file may hold.
      const house = `<!-- house -->\n${'h'.repeat(31_900)}\n<!-- /house -->`;
      for (const id of agentIds) await save(id, house);
      const crowded = (await env.call('agents.merge.preview', { agentIds, into: ada.id })).plan;
      const problem = crowded?.problems.find(entry => entry.kind === 'rules');
      check(problem?.kind === 'rules' && problem.characters > 32_000 && problem.max === 32_000 && crowded!.rules?.split === true && crowded!.rules.shared === 1,
        `shared rules past the cap: ${JSON.stringify({ rules: crowded?.rules, problems: crowded?.problems })}`);
      await refused(env.call('agents.merge', { agentIds, into: ada.id, name: `Duo${tag}` }), RpcErrorCode.Refused);

      // Each one's own past the cap together: whole in the notebook of its domain, a problem for none.
      const own = (name: string, fill: string) => `## ${name}\n\n${fill.repeat(20_000)}`;
      await save(ada.id, own('Ada', 'a'));
      await save(bea.id, own('Bea', 'b'));
      const plan = (await env.call('agents.merge.preview', { agentIds, into: ada.id })).plan;
      check(plan?.problems.length === 0 && plan.rules?.split === true && plan.rules.shared === 0, `their own rules past the cap: ${JSON.stringify({ rules: plan?.rules, problems: plan?.problems })}`);
      const merged = await env.call('agents.merge', { agentIds, into: ada.id, name: `Duo${tag}`, requestId: `merge-${tag}-0002` });
      made.push(merged.agentId);
      const rules = (await env.call('agents.brain.get', { agentId: merged.agentId })).instructions;
      check(rules.length <= 32_000 && rules.includes('\n## Rules of each domain\n') && !rules.includes('a'.repeat(100))
        && rules.includes(`- Ada${tag}'s rules (domain ada${tag}): notebook ada${tag}`) && rules.includes(`- Bea${tag}'s rules (domain bea${tag}): notebook bea${tag}`),
      `the merged AGENTS.md: ${rules.slice(0, 1_000)}`);
      for (const [name, slug, fill] of [[`Ada${tag}`, `ada${tag}`, 'a'], [`Bea${tag}`, `bea${tag}`, 'b']] as const) {
        const book = (await env.call('agents.notebook.get', { agentId: merged.agentId, name: slug })).text;
        const section = `\n## Brain rules\n\n${name}'s own rules from its AGENTS.md, whole: follow them when you act in this domain.\n\n${own(fill === 'a' ? 'Ada' : 'Bea', fill)}\n`;
        check(book.includes(section), `${name}'s rules in notebook ${slug}: ${book.replace(/(.)\1{99,}/g, '$1…').slice(0, 1_000)}`);
      }
    } finally {
      await archiveMade(env, made);
    }
  },
};
