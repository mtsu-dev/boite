import { AGENT_REMOTE_ROUTE, RpcErrorCode, type AgentSelection } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

/*
 * A mochi's remote accesses (docs/internals/mochis.md, Remote access), the
 * same on the real core and the in-memory client: the experiment gate, a
 * token answered once, a revision-checked edit, a rotation, the refusals of
 * Test notice and `boite mochi notice` with no notify URL, and a removal.
 * No notify URL is set, so nothing is posted anywhere.
 */

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const raw = error as { code?: number; rpc?: { code?: number } };
  const got = raw.rpc?.code ?? raw.code;
  check(got === code, `expected code ${code}, got ${String(got)} (${error instanceof Error ? error.message : String(error)})`);
}

async function echoSelection(env: ContractEnv): Promise<AgentSelection> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider !== undefined, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account !== undefined, 'no echo account');
  const model = provider.models.find(entry => entry.default === true) ?? provider.models[0];
  check(model !== undefined, 'the echo provider lists no model');
  return { providerId: provider.id, accountId: account.id, model: model.id, effort: null, permissionMode: 'default' };
}

export const REMOTE_ACCESS_SCENARIOS: Record<string, Scenario> = {
  'a remote access needs its experiment, answers its token once, checks revisions, rotates, refuses a notice with no notify URL and is removed': async (env) => {
    const selection = await echoSelection(env);
    const agent = await env.call('agents.profile.save', { value: { name: 'Juniper', domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
    const { threadId } = await env.call('agents.open', { agentId: agent.id });
    const value = { agentId: agent.id, name: 'Helper bot', enabled: true, notifyUrl: null, onReply: false };
    const before = await env.call('settings.get', {});
    try {
      await env.call('settings.set', { remoteAccess: false });
      await refused(env.call('agents.remote.save', { value }), RpcErrorCode.Refused);
      await env.call('settings.set', { remoteAccess: true });

      await refused(env.call('agents.remote.save', { value: { ...value, name: '' } }), RpcErrorCode.InvalidParams);
      const created = await env.call('agents.remote.save', { value });
      check(typeof created.token === 'string' && created.token.length > 0, 'a creation answers its token');
      const { access } = created;
      check(access.agentId === agent.id && access.name === 'Helper bot', 'the access belongs to the mochi under its name');
      const preview = await env.call('agents.move.preview', { agentId: agent.id });
      check(preview.left.remote === 1, 'a move leaves one remote access behind');
      check(access.endpointPath === AGENT_REMOTE_ROUTE + access.id, `endpoint path ${access.endpointPath}`);
      check(access.hasToken && access.notify.url === null, 'a token and no notify URL');
      await refused(env.call('agents.remote.save', { value: { ...value, enabled: false } }), RpcErrorCode.Refused);

      const edited = await env.call('agents.remote.save', { id: access.id, expectedRevision: access.revision, value: { ...value, enabled: false } });
      check(edited.token === undefined, 'an edit answers no token');
      check(edited.access.enabled === false && edited.access.revision > access.revision, 'the edit is kept under a new revision');
      await refused(env.call('agents.remote.save', { id: access.id, expectedRevision: access.revision, value }), RpcErrorCode.Refused);

      const rotated = await env.call('agents.remote.rotateToken', { accessId: access.id });
      check(rotated.token.length > 0 && rotated.token !== created.token, 'a rotation answers a new token');
      check(rotated.access.id === access.id, 'the rotation keeps the access');

      await refused(env.call('agents.remote.testNotice', { accessId: access.id }), RpcErrorCode.Refused);
      await refused(env.call('agents.remote.notice', { threadId, text: 'Done.' }), RpcErrorCode.Refused);

      check((await env.call('agents.remote.remove', { accessId: access.id })).removed === true, 'removed');
      let gone = false;
      try { await env.call('agents.remote.rotateToken', { accessId: access.id }); } catch { gone = true; }
      check(gone, 'a removed access takes no rotation');
    } finally {
      await env.call('settings.set', { remoteAccess: before.remoteAccess ?? false });
    }
  },
};
