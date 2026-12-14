import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number, field?: string): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const raw = error as { code?: number; data?: { field?: unknown }; rpc?: { code?: number; data?: { field?: unknown } } };
  const got = raw.rpc ?? raw;
  check(got.code === code, `expected code ${code}, got ${String(got.code)}`);
  if (field !== undefined) check(got.data?.field === field, `expected field ${field}, got ${String(got.data?.field)}`);
}

export const MCP_SCENARIOS: Record<string, Scenario> = {
  'mcp.* manages servers, validates params, emits mcp.changed, and refuses agent peers': async (env: ContractEnv) => {
    let changed = 0;
    const stop = env.on('mcp.changed', () => { changed += 1; });
    try {
      const initial = await env.call('mcp.list', {});
      check(initial.encrypted === true, 'loopback contract link must report encrypted: true');
      check(initial.presets.length > 0, 'mcp.list must include curated presets');

      const saved = await env.call('mcp.save', {
        name: 'Contract HTTP',
        transport: 'http',
        url: 'https://example.test/mcp',
        enabled: true,
        scope: 'global',
        projectIds: [],
        secretHeaders: { Authorization: 'Bearer contract-token' },
      });
      check(saved.id === 'contract-http', `expected slug id contract-http, got ${saved.id}`);
      check(saved.enabled === true, 'new MCP server should start enabled');
      check(saved.secretHeaderKeys.includes('Authorization'), 'saved MCP server should expose secret header key only');
      check(changed >= 1, 'mcp.save should emit mcp.changed');

      const toggled = await env.call('mcp.toggle', { id: saved.id, enabled: false });
      check(toggled.enabled === false, 'mcp.toggle should disable the server');
      const edited = await env.call('mcp.save', {
        id: saved.id, name: 'Edited HTTP', transport: 'http', url: saved.url, scope: 'global', projectIds: [],
      });
      check(edited.enabled === false && edited.name === 'Edited HTTP', 'editing a disabled server should keep it disabled');
      await refused(env.call('mcp.save', { ...edited, enabled: null as unknown as boolean }), RpcErrorCode.InvalidParams, 'enabled');
      await refused(env.call('mcp.toggle', { id: saved.id, enabled: 'yes' as unknown as boolean }), RpcErrorCode.InvalidParams, 'enabled');
      await refused(env.call('mcp.toggle', { id: 'missing-server', enabled: true }), RpcErrorCode.InvalidParams, 'id');
      await refused(env.call('mcp.test', { id: 'missing-server' }), RpcErrorCode.InvalidParams, 'id');

      const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
      const project = await env.call('projects.add', { path: await env.newFolder(), name: 'MCP contract' });
      const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Agent peer' });
      const agent = await env.peer({ agentThreadId: thread.id });
      await refused(agent.call('mcp.list', {}), RpcErrorCode.Refused);
      await refused(agent.call('mcp.save', { name: 'Denied', transport: 'http', url: 'https://example.test/mcp', enabled: true, scope: 'global', projectIds: [] }), RpcErrorCode.Refused);
      await refused(agent.call('mcp.toggle', { id: saved.id, enabled: true }), RpcErrorCode.Refused);
      await refused(agent.call('mcp.test', { id: saved.id }), RpcErrorCode.Refused);
      await refused(agent.call('mcp.remove', { id: saved.id }), RpcErrorCode.Refused);

      const removed = await env.call('mcp.remove', { id: saved.id });
      check(removed.removed === true, 'mcp.remove should report removed: true');
      await refused(env.call('mcp.remove', { id: saved.id }), RpcErrorCode.InvalidParams, 'id');
    } finally {
      stop();
    }
  },
  'mcp.agent.* gives one mochi its own switch over the scope, keeps it through edits and refuses agent peers': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider !== undefined, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account !== undefined, 'no echo account');
    const model = provider.models.find(entry => entry.default === true) ?? provider.models[0];
    const selection = { providerId: provider.id, accountId: account.id, model: model?.id ?? null, effort: null, permissionMode: 'default' as const };
    const mochi = await env.call('agents.profile.save', { value: { name: 'Connector mochi', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
    const other = await env.call('agents.profile.save', { value: { name: 'Other mochi', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'MCP mochi contract' });
    // A command this machine has: a new stdio server whose command is missing is saved switched off.
    const stdio = { transport: 'stdio' as const, command: process.execPath, args: [] };
    const global = await env.call('mcp.save', { ...stdio, name: 'Mochi global', enabled: true, scope: 'global', projectIds: [] });
    const scoped = await env.call('mcp.save', { ...stdio, name: 'Mochi scoped', enabled: true, scope: 'projects', projectIds: [project.id] });
    const of = async (agentId: string, id: string) => (await env.call('mcp.agent.list', { agentId })).connectors.find(entry => entry.server.id === id)!;
    try {
      const listed = (await env.call('mcp.agent.list', { agentId: mochi.id })).connectors;
      check(listed.map(entry => entry.server.id).join() === [global.id, scoped.id].join(), 'mcp.agent.list follows the order of mcp.list');
      check(listed[0]!.on && !listed[1]!.on, 'a mochi with no choice gets what its projectless thread got: global servers only');
      check(listed.every(entry => entry.tools === null), 'an untested server lists no tools');

      const off = await env.call('mcp.agent.toggle', { id: global.id, agentId: mochi.id, enabled: false });
      check(!off.on && off.server.agents?.[mochi.id] === false, 'turning a global server off records the mochi\'s choice');
      check((await of(other.id, global.id)).on, 'another mochi keeps the server');
      const edited = await env.call('mcp.save', { ...stdio, id: global.id, name: 'Mochi global', command: 'contract-mcp-2', scope: 'global', projectIds: [] });
      check(edited.agents?.[mochi.id] === false, 'an edit keeps the mochis\' choices');
      const back = await env.call('mcp.agent.toggle', { id: global.id, agentId: mochi.id, enabled: true });
      check(back.on && back.server.agents === undefined, 'turning it back drops the choice');

      const on = await env.call('mcp.agent.toggle', { id: scoped.id, agentId: mochi.id, enabled: true });
      check(on.on && on.server.agents?.[mochi.id] === true, 'a project server can be given to one mochi');
      check(!(await of(other.id, scoped.id)).on, 'another mochi still follows the scope');
      await env.call('mcp.toggle', { id: scoped.id, enabled: false });
      check(!(await of(mochi.id, scoped.id)).on, 'the server\'s own switch turns it off for every mochi');

      await refused(env.call('mcp.agent.list', { agentId: 'missing-mochi' }), RpcErrorCode.InvalidParams, 'agentId');
      await refused(env.call('mcp.agent.toggle', { id: global.id, agentId: 'missing-mochi', enabled: true }), RpcErrorCode.InvalidParams, 'agentId');
      await refused(env.call('mcp.agent.toggle', { id: 'missing-server', agentId: mochi.id, enabled: true }), RpcErrorCode.InvalidParams, 'id');
      await refused(env.call('mcp.agent.toggle', { id: global.id, agentId: mochi.id, enabled: 'no' as unknown as boolean }), RpcErrorCode.InvalidParams, 'enabled');

      const { threadId } = await env.call('agents.open', { agentId: mochi.id });
      const agent = await env.peer({ agentThreadId: threadId });
      try {
        await refused(agent.call('mcp.agent.list', { agentId: mochi.id }), RpcErrorCode.Refused);
        await refused(agent.call('mcp.agent.toggle', { id: scoped.id, agentId: mochi.id, enabled: true }), RpcErrorCode.Refused);
      } finally { agent.disconnect(); }
    } finally {
      for (const id of [global.id, scoped.id]) await env.call('mcp.remove', { id }).catch(() => undefined);
      for (const agent of [mochi, other]) {
        const latest = (await env.call('agents.snapshot', {})).profiles.find(entry => entry.id === agent.id);
        if (latest) await env.call('agents.profile.save', { id: latest.id, expectedRevision: latest.revision, value: { ...latest, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
  'mcp.oauth.* reports and cancels sign-ins, refuses servers that do not sign in, and refuses agent peers': async (env: ContractEnv) => {
    const http = { transport: 'http' as const, enabled: true, scope: 'global' as const, projectIds: [] };
    const plain = await env.call('mcp.save', { ...http, name: 'Contract plain', url: 'https://plain.example.test/mcp' });
    const signed = await env.call('mcp.save', { ...http, name: 'Contract sign-in', url: 'https://signin.example.test/mcp', oauth: {} });
    try {
      check(JSON.stringify(signed.oauth) === '{}', 'mcp.save keeps the sign-in setting');
      const status = await env.call('mcp.oauth.status', { id: signed.id });
      check(status.id === signed.id && status.state === 'disconnected' && status.url === undefined, 'a server never signed in is disconnected');
      await refused(env.call('mcp.oauth.start', { id: plain.id }), RpcErrorCode.InvalidParams, 'id');
      await refused(env.call('mcp.oauth.start', { id: 'missing-server' }), RpcErrorCode.InvalidParams, 'id');
      await refused(env.call('mcp.oauth.complete', { id: signed.id, callback: 'http://127.0.0.1:1/callback?code=c&state=s' }), RpcErrorCode.InvalidParams, 'id');
      check((await env.call('mcp.oauth.disconnect', { id: signed.id })).state === 'disconnected', 'signing out a server never signed in leaves it disconnected');
      await refused(env.call('mcp.save', { ...http, name: 'Both', url: 'https://both.example.test/mcp', oauth: {}, secretHeaders: { Authorization: 'Bearer contract-token' } }), RpcErrorCode.InvalidParams, 'secretHeaders');
      await refused(env.call('mcp.save', { name: 'Stdio sign-in', transport: 'stdio', command: 'contract-mcp', args: [], enabled: true, scope: 'global', projectIds: [], oauth: {} }), RpcErrorCode.InvalidParams, 'oauth');
      const edited = await env.call('mcp.save', { id: signed.id, name: signed.name, transport: 'http', url: signed.url, scope: 'global', projectIds: [] });
      check(edited.oauth === undefined, 'an edit without oauth turns the sign-in off');

      const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
      const project = await env.call('projects.add', { path: await env.newFolder(), name: 'MCP sign-in contract' });
      const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Sign-in peer' });
      const agent = await env.peer({ agentThreadId: thread.id });
      try {
        await refused(agent.call('mcp.oauth.status', { id: signed.id }), RpcErrorCode.Refused);
        await refused(agent.call('mcp.oauth.start', { id: signed.id }), RpcErrorCode.Refused);
        await refused(agent.call('mcp.oauth.complete', { id: signed.id, callback: 'http://127.0.0.1:1/callback' }), RpcErrorCode.Refused);
        await refused(agent.call('mcp.oauth.disconnect', { id: signed.id }), RpcErrorCode.Refused);
      } finally { agent.disconnect(); }
    } finally {
      for (const id of [plain.id, signed.id]) await env.call('mcp.remove', { id }).catch(() => undefined);
    }
  },
};
