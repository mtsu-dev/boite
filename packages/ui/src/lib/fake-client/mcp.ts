import { MCP_PRESETS, McpInputError, mcpEnvKey, mcpServerReaches, mcpWithAgentChoice, normalizeMcpServer, RpcErrorCode, type McpConnector, type McpServer, type McpTool } from '@boite/contracts';
import { RpcFailure } from '../client';
import { policyRefusal } from './policy';
import type { FakeContext, FakeMethods } from './context';

export function mcpMethods(ctx: FakeContext): Pick<FakeMethods, `mcp.${string}` & keyof FakeMethods> {
  let servers: McpServer[] = [];
  /** What the last successful test listed, as the core keeps it until the server's settings change. */
  const tested = new Map<string, McpTool[]>();
  const updated = (next: McpServer[]): void => {
    servers = next;
    ctx.emit('mcp.changed', {});
  };
  const invalid = (field: string, expected: string) => new RpcFailure({
    code: RpcErrorCode.InvalidParams, message: `${field} must be ${expected}`, data: { field, expected },
  });
  function get(id: unknown): McpServer {
    const server = servers.find(item => item.id === id);
    if (!server) throw invalid('id', 'an installed MCP server id');
    return server;
  }
  const profiles = () => new Set(ctx.agents.snapshot().profiles.map(profile => profile.id));
  function agent(id: unknown): string {
    if (typeof id !== 'string' || !profiles().has(id)) throw invalid('agentId', 'the id of a mochi on this machine');
    return id;
  }
  function connector(server: McpServer, agentId: string): McpConnector {
    const tools = tested.get(server.id)?.map(({ name, readOnly }) => ({ name, readOnly: readOnly === true })) ?? null;
    return structuredClone({ server, on: ctx.policy.values.mcp !== false && mcpServerReaches(server, null, agentId), tools });
  }
  return {
    'mcp.list': async () => structuredClone({ servers, presets: MCP_PRESETS, encrypted: !ctx.plainLink }),
    'mcp.save': async input => {
      const sendsSecret = (map: Record<string, string | null> | undefined) => Object.values(map ?? {}).some(value => value !== null && value !== undefined);
      if (ctx.plainLink && (sendsSecret(input?.secretEnv) || sendsSecret(input?.secretHeaders))) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'mcp.save: credentials travel only over an encrypted link', data: { field: 'connection', expected: 'loopback, Tailscale or HTTPS' } });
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
      tested.delete(server.id);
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
  };
}
