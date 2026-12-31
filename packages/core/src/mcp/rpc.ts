import type { Core } from '../core.ts';
import { refused } from '../errors.ts';
import { stdioCommandFound } from './stdio.ts';

export function registerMcpMethods(core: Core): void {
  // Owner only: a definition can run a command and can send credentials on the core's machine.
  core.router.register('mcp.list', (_input, { connection }) => {
    const list = core.mcp.list();
    // A stdio server this machine cannot start says so on its row, whether it was saved off for it or switched on since.
    const missing = list.servers.filter(server => server.transport === 'stdio' && !stdioCommandFound({ command: server.command ?? '', args: server.args ?? [], env: server.env })).map(server => server.id);
    return { ...list, encrypted: connection.encrypted === true, missing };
  });
  core.router.register('mcp.save', (input, { connection }) => {
    const sendsSecret = (map: unknown) => typeof map === 'object' && map !== null && Object.values(map).some(value => value !== null && value !== undefined);
    if (connection.carries !== true && (sendsSecret(input?.secretEnv) || sendsSecret(input?.secretHeaders))) {
      throw refused('mcp.save: credentials do not travel in plain outside a private network', { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' });
    }
    return core.mcp.save(input);
  });
  core.router.register('mcp.toggle', input => core.mcp.toggle(input?.id, input?.enabled));
  core.router.register('mcp.remove', input => core.mcp.remove(input?.id));
  core.router.register('mcp.test', (input, { signal }) => core.mcp.test(input?.id, signal));
  // Owner only too: a mochi given a server runs its tools with the saved credentials, so no agent turns one on for itself.
  core.router.register('mcp.agent.list', input => core.mcp.connectors(input?.agentId));
  core.router.register('mcp.agent.toggle', input => core.mcp.toggleAgent(input?.id, input?.agentId, input?.enabled));
  // Owner only: a sign-in gives this machine a token to the owner's account at that service. No agent or
  // plugin starts one, completes one or learns a token; the answers carry states and the sign-in page, never a token.
  core.router.register('mcp.oauth.status', input => core.mcp.oauth.status(input?.id));
  core.router.register('mcp.oauth.start', (input, { connection }) => {
    const secret = (input?.client as { secret?: unknown } | undefined)?.secret;
    if (connection.carries !== true && typeof secret === 'string' && secret.length > 0) {
      throw refused('mcp.oauth.start: a client secret does not travel in plain outside a private network', { field: 'connection', expected: 'loopback, a private network, Tailscale or HTTPS' });
    }
    return core.mcp.oauth.start(input?.id, input?.client);
  });
  core.router.register('mcp.oauth.complete', input => core.mcp.oauth.complete(input?.id, input?.callback));
  core.router.register('mcp.oauth.disconnect', input => core.mcp.oauth.disconnect(input?.id));
}
