/** A mochi's notebooks, open list and nightly tidy behave alike on the real core and the in-memory client (`docs/internals/mochis.md`). */
import { RpcErrorCode, type AgentProfile } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

function check(ok: unknown, reason: string): asserts ok { if (!ok) throw new Error(reason); }
function same(actual: unknown, expected: unknown, what: string): void {
  check(JSON.stringify(actual) === JSON.stringify(expected), `${what}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
}
/** The call failed with `code`. */
async function refused(call: Promise<unknown>, code: number, what: string): Promise<void> {
  let failure: unknown = null;
  try { await call; } catch (error) { failure = error; }
  const e = failure as { code?: number; rpc?: { code: number } } | null;
  check(failure !== null, `${what}: expected code ${code}, the call succeeded`);
  check((e?.rpc?.code ?? e?.code) === code, `${what}: expected code ${code}, got ${String(failure)}`);
}

/** A paused mochi on the echo provider, which nothing wakes, and a word only this run writes. */
async function mochi(env: ContractEnv): Promise<{ agent: AgentProfile; word: string }> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
  const tag = Math.random().toString(36).slice(2, 8).replace(/[^a-z]/g, 'q');
  const agent = await env.call('agents.profile.save', { value: { name: `Memo ${tag}`, domain: '', instructions: '', avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
  return { agent, word: `cedar${tag}` };
}
const archive = (env: ContractEnv, agent: AgentProfile) =>
  env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);

export const MOCHI_MEMORY_SCENARIOS: Record<string, Scenario> = {
  'a mochi notes in a notebook, reads it back and recalls the line': async (env: ContractEnv) => {
    const { agent, word } = await mochi(env);
    try {
      same((await env.call('agents.notebooks.list', { agentId: agent.id })).notebooks.length, 0, 'notebooks of a new mochi');
      const first = await env.call('agents.notebook.note', { agentId: agent.id, name: 'billing', text: `Invoices use the ${word} rate` });
      same([first.name, first.created], ['billing', true], 'a first note');
      same((await env.call('agents.notebook.note', { agentId: agent.id, name: 'billing', text: 'Totals round to the cent' })).created, false, 'a second note in the same notebook');
      const page = await env.call('agents.notebook.get', { agentId: agent.id, name: 'billing' });
      check(page.text.includes(word) && page.text.includes('Totals round to the cent'), `the notebook lacks a note: ${page.text}`);
      same((await env.call('agents.notebooks.list', { agentId: agent.id })).notebooks.map(n => n.name), ['billing'], 'notebooks after two notes');
      const found = await env.call('agents.memory.recall', { agentId: agent.id, query: word });
      same(found.hits.map(hit => [hit.source, hit.where]), [['notebook', 'billing']], 'what recall finds');
    } finally {
      await archive(env, agent);
    }
  },
  'a mochi keeps an open list, recalls what it closed and reports its tidy setting': async (env: ContractEnv) => {
    const { agent, word } = await mochi(env);
    let current = agent;
    try {
      const empty = await env.call('agents.open.list', { agentId: agent.id });
      same([empty.items.length, empty.count, empty.waiting], [0, 0, 0], 'the list of a new mochi');
      const asked = await env.call('agents.open.add', { agentId: agent.id, text: `Send the ${word} invoice`, waits: 'user' });
      same([asked.item.state, asked.count], ['waits user', 1], 'an item for the user');
      const doing = await env.call('agents.open.add', { agentId: agent.id, text: 'Check the build' });
      same([doing.item.state, doing.count], ['doing', 2], 'an item of its own');
      check(asked.item.id !== doing.item.id, 'two items share an id');
      const waiting = await env.call('agents.open.list', { agentId: agent.id, waiting: true });
      same([waiting.items.map(item => item.id), waiting.count, waiting.waiting], [[asked.item.id], 2, 1], 'the items that wait for the user');
      same((await env.call('agents.open.update', { agentId: agent.id, id: doing.item.id, waits: 'other' })).item.state, 'waits other', 'an item now waiting on someone else');
      await refused(env.call('agents.open.update', { agentId: agent.id, id: doing.item.id }), RpcErrorCode.Refused, 'an update that changes nothing');
      const closed = await env.call('agents.open.close', { agentId: agent.id, id: asked.item.id, reason: 'sent' });
      same([closed.count, closed.archive.endsWith('memories-archive.md')], [1, true], 'a closed item');
      await refused(env.call('agents.open.close', { agentId: agent.id, id: asked.item.id }), RpcErrorCode.Refused, 'closing it twice');
      same((await env.call('agents.memory.recall', { agentId: agent.id, query: word })).hits.map(hit => hit.source), ['archive'], 'recall of a closed item');

      same(await env.call('agents.tidy.notes', { agentId: agent.id }), { enabled: true, running: false, notes: [] }, 'the tidy of a new mochi');
      const config = await env.call('agents.runtime.get', { agentId: agent.id });
      current = await env.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: { ...config, nightlyTidy: false } });
      same((await env.call('agents.tidy.notes', { agentId: agent.id })).enabled, false, 'the tidy turned off alone');
      same((await env.call('agents.runtime.get', { agentId: agent.id })).autoMemory, true, 'the memory pass after the tidy is off');
      // An archived mochi tidies nothing, and one never tidied has nothing to undo. The in-memory client runs no tidy at all.
      current = await env.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...current, status: 'archived' } });
      await refused(env.call('agents.tidy.run', { agentId: agent.id }), RpcErrorCode.Refused, 'a tidy of an archived mochi');
      await refused(env.call('agents.tidy.undo', { agentId: agent.id }), RpcErrorCode.Refused, 'undoing a tidy that never ran');
    } finally {
      await archive(env, current);
    }
  },
};
