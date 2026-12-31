import { GMAIL_MCP_SCOPE, GMAIL_MCP_URL, MCP_PRESETS, McpInputError, mcpEnvKey, mcpServerReaches, mcpWithAgentChoice, normalizeMcpServer, RpcErrorCode, type McpAuthStatus, type McpConnector, type McpServer, type McpTool } from '@boite/contracts';
import { RpcFailure } from '../client';
import { policyRefusal } from './policy';
import type { FakeContext, FakeMethods } from './context';
import { sendsKeys } from './secrets';

/**
 * The Gmail connector as the core's Mail triggers use it (agents/mail/mailboxes.ts):
 * installed off for conversations, its own Google client kept, and a sign-in
 * this client completes by itself. No account is reached.
 */
export interface FakeGmailConnector {
  servers(): McpServer[];
  install(): McpServer;
  connected(id: string): boolean;
  hasClient(id: string): boolean;
  keepClient(id: string): void;
  readonly redirectUri: string;
  /** Opens the sign-in page; complete signs the connector in. */
  start(id: string): string;
  complete(id: string): void;
}

const REDIRECT_URI = 'http://127.0.0.1:53682/callback';

export function mcpMethods(ctx: FakeContext): Pick<FakeMethods, `mcp.${string}` & keyof FakeMethods> {
  let servers: McpServer[] = [];
  /** What the last successful test listed, as the core keeps it until the server's settings change. */
  const tested = new Map<string, McpTool[]>();
  /** Each OAuth server's sign-in: its status, and the state a pending one waits for. */
  const signIns = new Map<string, { status: McpAuthStatus; state?: string; previous?: McpAuthStatus }>();
  /** Gmail connectors that hold the owner's own Google client: Google registers none. */
  const clients = new Set<string>();
  const isGmail = (server: McpServer | undefined) => server !== undefined && server.transport === 'http' && server.url === GMAIL_MCP_URL && server.oauth !== undefined;
  const updated = (next: McpServer[]): void => {
    servers = next;
    ctx.emit('mcp.changed', {});
  };
  /** A stdio server whose command the demo machine lacks: a `no-such-*` program, or an address that is no program at all. */
  const lacks = (server: McpServer) => server.transport === 'stdio' && /^(?:no-such-|[a-z][a-z0-9+.-]*:\/\/)/i.test(server.command ?? '');
  const invalid = (field: string, expected: string) => new RpcFailure({
    code: RpcErrorCode.InvalidParams, message: `${field} must be ${expected}`, data: { field, expected },
  });
  function get(id: unknown): McpServer {
    const server = servers.find(item => item.id === id);
    if (!server) throw invalid('id', 'an installed MCP server id');
    return server;
  }
  function signsIn(id: unknown): McpServer {
    const server = get(id);
    if (server.transport !== 'http' || server.oauth === undefined) throw invalid('id', 'an installed HTTP server with oauth');
    return server;
  }
  const pageFor = (server: McpServer, state: string) => `https://auth.example.test/authorize?response_type=code&client_id=boite&state=${state}&redirect_uri=${encodeURIComponent(REDIRECT_URI)}${isGmail(server) ? `&scope=${encodeURIComponent(GMAIL_MCP_SCOPE)}` : ''}`;
  ctx.mcpGmail = {
    servers: () => structuredClone(servers.filter(isGmail)),
    install: () => {
      if (ctx.policy.values.mcp === false) throw policyRefusal(ctx, 'mcp');
      const taken = new Set(servers.map(server => server.name.toLowerCase()));
      let name = 'Gmail';
      for (let n = 2; taken.has(name.toLowerCase()); n++) name = `Gmail ${n}`;
      const server = normalizeMcpServer({ name, transport: 'http', url: GMAIL_MCP_URL, enabled: false, scope: 'global', projectIds: [], oauth: { scope: GMAIL_MCP_SCOPE } }, servers, () => false, key => mcpEnvKey(key, ctx.core.os));
      updated([...servers, server]);
      return structuredClone(server);
    },
    connected: id => signIns.get(id)?.status.state === 'connected',
    hasClient: id => clients.has(id),
    keepClient: id => {
      if (clients.has(id)) return;
      clients.add(id);
      ctx.emit('mcp.changed', {});
    },
    redirectUri: REDIRECT_URI,
    start: id => {
      const server = get(id);
      const state = crypto.randomUUID();
      const url = pageFor(server, state);
      signIns.set(id, { state, status: { id, state: 'pending', url, redirectUri: REDIRECT_URI } });
      ctx.emit('mcp.changed', {});
      return url;
    },
    complete: id => {
      signIns.set(id, { status: { id, state: 'connected', expiresAt: Date.now() + 3_600_000 } });
      ctx.emit('mcp.changed', {});
    },
  };
  const profiles = () => new Set(ctx.agents.snapshot().profiles.map(profile => profile.id));
  function agent(id: unknown): string {
    if (typeof id !== 'string' || !profiles().has(id)) throw invalid('agentId', 'the id of a mochi on this machine');
    return id;
  }
  function connector(server: McpServer, agentId: string): McpConnector {
    const tools = tested.get(server.id)?.map(({ name, readOnly }) => ({ name, readOnly: readOnly === true })) ?? null;
    return structuredClone({ server, on: ctx.policy.values.mcp !== false && mcpServerReaches(server, null, agentId), tools });
  }
  // As the core's `McpRegistry.linkedTo` and `gatherChoices`: a merged mochi keeps every connector linked to one of the mochis it was made of, and no other.
  const linkedTo = (agentIds: readonly string[]) => servers.filter(server => agentIds.some(agentId => mcpServerReaches({ ...server, enabled: true }, null, agentId)));
  ctx.mcpMerge = {
    linked: agentIds => linkedTo(agentIds).map(server => server.name),
    gather: (agentId, from) => {
      const linked = new Set(linkedTo(from).map(server => server.id));
      const next = servers.map(server => mcpWithAgentChoice(server, agentId, linked.has(server.id), other => other === agentId || profiles().has(other)));
      if (JSON.stringify(next) !== JSON.stringify(servers)) updated(next);
    },
  };
  return {
    // As the core: the stdio servers whose command this machine lacks, on or off.
    'mcp.list': async () => structuredClone({ servers, presets: MCP_PRESETS, encrypted: ctx.link === 'encrypted', missing: servers.filter(lacks).map(server => server.id) }),
    'mcp.save': async input => {
      const sendsSecret = (map: Record<string, string | null> | undefined) => Object.values(map ?? {}).some(value => value !== null && value !== undefined);
      if (!sendsKeys(ctx) && (sendsSecret(input?.secretEnv) || sendsSecret(input?.secretHeaders))) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'mcp.save: credentials do not travel in plain outside a private network', data: { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' } });
      }
      let server: McpServer;
      try {
        server = normalizeMcpServer(input, servers,
          id => ctx.projects.some(project => project.id === id && !project.archived && project.kind !== 'drafts'),
          key => mcpEnvKey(key, ctx.core.os));
      }
      catch (error) {
        if (!(error instanceof McpInputError)) throw error;
        throw invalid(error.field, error.expected);
      }
      // As the core: a new stdio server whose command this machine lacks is saved switched off.
      if (input.id === undefined && server.enabled && lacks(server)) server = { ...server, enabled: false };
      tested.delete(server.id);
      // Tokens are for one URL: another one, or no sign-in, forgets them.
      const before = servers.find(old => old.id === server.id);
      if (before?.oauth !== undefined && (server.oauth === undefined || server.url !== before.url)) {
        signIns.delete(server.id);
        clients.delete(server.id);
      }
      updated(input.id === undefined ? [...servers, server] : servers.map(old => old.id === server.id ? server : old));
      return structuredClone(server);
    },
    'mcp.toggle': async input => {
      if (typeof input?.enabled !== 'boolean') throw invalid('enabled', 'a boolean');
      const current = get(input?.id);
      if (current.enabled === input.enabled) return structuredClone(current);
      const server = { ...current, enabled: input.enabled };
      updated(servers.map(old => old.id === server.id ? server : old));
      return structuredClone(server);
    },
    'mcp.remove': async input => {
      const server = get(input?.id);
      tested.delete(server.id);
      signIns.delete(server.id);
      clients.delete(server.id);
      updated(servers.filter(old => old.id !== server.id));
      return { removed: true as const };
    },
    'mcp.test': async input => {
      if (ctx.policy.values.mcp === false) throw policyRefusal(ctx, 'mcp');
      const server = get(input?.id);
      const tools = server.id === 'filesystem'
        ? [{ name: 'list_directory', description: 'List the files and folders at a path.', readOnly: true }, { name: 'read_text_file', description: 'Read the contents of a text file.', readOnly: true }, { name: 'write_file', description: 'Create or overwrite a file.', readOnly: false }]
        : [{ name: 'example_tool', description: 'A sample tool from this server.', readOnly: false }];
      if (JSON.stringify(tested.get(server.id)) !== JSON.stringify(tools)) {
        tested.set(server.id, tools);
        ctx.emit('mcp.changed', {});
      }
      return { ok: true, latencyMs: 24, serverName: server.name, tools };
    },
    'mcp.agent.list': async input => {
      const agentId = agent(input?.agentId);
      return { connectors: servers.map(server => connector(server, agentId)) };
    },
    'mcp.agent.toggle': async input => {
      if (typeof input?.enabled !== 'boolean') throw invalid('enabled', 'a boolean');
      const current = get(input?.id);
      const agentId = agent(input?.agentId);
      const server = mcpWithAgentChoice(current, agentId, input.enabled, other => profiles().has(other));
      if (JSON.stringify(server) !== JSON.stringify(current)) updated(servers.map(old => old.id === server.id ? server : old));
      return connector(server, agentId);
    },
    'mcp.oauth.status': async input => {
      const server = get(input?.id);
      return structuredClone(signIns.get(server.id)?.status ?? { id: server.id, state: 'disconnected' });
    },
    /** No authorization server here: the page is a placeholder, and a pasted loopback address with its state completes the sign-in. */
    'mcp.oauth.start': async input => {
      if (ctx.policy.values.mcp === false) throw policyRefusal(ctx, 'mcp');
      const server = signsIn(input?.id);
      if (!sendsKeys(ctx) && typeof input?.client?.secret === 'string' && input.client.secret) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'mcp.oauth.start: a client secret does not travel in plain outside a private network', data: { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' } });
      }
      // Google registers no client: the Gmail connector signs in with the owner's own, its secret included; the form stays until one is taken.
      if (isGmail(server) && input?.client !== undefined && !input.client.secret) {
        throw new RpcFailure({ code: RpcErrorCode.Unavailable, message: `Could not start the sign-in to ${server.name}: The authorization server needs a client secret`, data: { id: server.id } });
      }
      if (isGmail(server) && input?.client !== undefined) clients.add(server.id);
      if (isGmail(server) && !clients.has(server.id)) {
        signIns.set(server.id, { status: { id: server.id, state: 'disconnected', needsClient: true, needsSecret: true, redirectUri: REDIRECT_URI } });
        ctx.emit('mcp.changed', {});
        return structuredClone(signIns.get(server.id)!.status);
      }
      const state = crypto.randomUUID();
      const redirectUri = REDIRECT_URI;
      const url = pageFor(server, state);
      const before = signIns.get(server.id);
      const previous = before?.state === undefined ? before?.status : before.previous;
      signIns.set(server.id, { state, status: { id: server.id, state: 'pending', url, redirectUri }, ...(previous?.state === 'connected' ? { previous } : {}) });
      ctx.emit('mcp.changed', {});
      return structuredClone(signIns.get(server.id)!.status);
    },
    'mcp.oauth.complete': async input => {
      if (ctx.policy.values.mcp === false) throw policyRefusal(ctx, 'mcp');
      const server = signsIn(input?.id);
      const pending = signIns.get(server.id);
      if (pending?.state === undefined) throw invalid('id', 'a server whose sign-in is in progress');
      let url: URL | null = null;
      try { url = new URL(String(input?.callback).trim()); } catch { url = null; }
      if (url === null || url.protocol !== 'http:' || !['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) || url.pathname !== '/callback' || url.searchParams.get('state') !== pending.state) {
        throw invalid('callback', `${pending.status.redirectUri}?… with this sign-in's state`);
      }
      signIns.set(server.id, { status: { id: server.id, state: 'connected', expiresAt: Date.now() + 3_600_000 } });
      ctx.emit('mcp.changed', {});
      return structuredClone(signIns.get(server.id)!.status);
    },
    /** A sign-in in progress is cancelled and an earlier connection kept; otherwise the server is signed out. */
    'mcp.oauth.disconnect': async input => {
      const server = get(input?.id);
      const current = signIns.get(server.id);
      if (current?.state !== undefined && current.previous) signIns.set(server.id, { status: current.previous });
      else signIns.delete(server.id);
      if (current) ctx.emit('mcp.changed', {});
      return structuredClone(signIns.get(server.id)?.status ?? { id: server.id, state: 'disconnected' });
    },
  };
}
