import type { ProjectId } from './ids';

export type McpScope = 'global' | 'projects';
export type McpTransport = 'stdio' | 'http';

export interface McpServer {
  id: string;
  name: string;
  transport: McpTransport;
  enabled: boolean;
  scope: McpScope;
  projectIds: ProjectId[];
  command?: string;
  args?: string[];
  url?: string;
  env: Record<string, string>;
  headers: Record<string, string>;
  envKeys: string[];
  headerKeys: string[];
  secretEnvKeys: string[];
  secretHeaderKeys: string[];
  /**
   * The mochis given a choice of their own, by agent id: `true` gives this
   * server to that mochi and its subagents outside the scope, `false` keeps
   * it away from them. A mochi missing here follows `scope`. `enabled: false`
   * still turns the server off for everyone. Only `mcp.agent.toggle` writes it;
   * an edit keeps it.
   */
  agents?: Record<string, boolean>;
}

/** An edit that omits enabled preserves the current switch value. */
export type McpServerInput = Omit<McpServer, 'id' | 'enabled' | 'env' | 'headers' | 'envKeys' | 'headerKeys' | 'secretEnvKeys' | 'secretHeaderKeys' | 'agents'> & {
  env?: Record<string, string>;
  headers?: Record<string, string>;
  /** Missing keys keep their value, null deletes a value. */
  secretEnv?: Record<string, string | null>;
  /** Missing keys keep their value only while the URL origin stays the same. */
  secretHeaders?: Record<string, string | null>;
} & (
  | { id?: undefined; enabled: boolean }
  | { id: string; enabled?: boolean }
);

export interface McpPresetField {
  target: 'arg' | 'env' | 'header';
  key: string;
  label: string;
  required: boolean;
  /** Prefix added on save when the user pastes a bare credential without a scheme. */
  prefix?: string;
}

export interface McpPreset {
  id: string;
  name: string;
  description: string;
  docsUrl: string;
  transport: McpTransport;
  command?: string;
  args?: string[];
  url?: string;
  fields: McpPresetField[];
}

export interface McpTool {
  name: string;
  description?: string;
  /**
   * The server marked the tool `readOnlyHint: true`: it changes nothing. A
   * tool without that annotation, or from an older core, counts as one that
   * writes.
   */
  readOnly?: boolean;
}

export interface McpProbeResult {
  ok: boolean;
  latencyMs: number;
  serverName?: string;
  serverVersion?: string;
  tools: McpTool[];
  error?: string;
}

/** One installed server as a mochi's settings show it. */
export interface McpConnector {
  server: McpServer;
  /**
   * Whether the mochi's next message gets the server: its own choice
   * (`server.agents`), else the server's scope for its projectless thread.
   * False while the server's own switch or the machine policy turns it off.
   */
  on: boolean;
  /**
   * The tools the server listed the last time it answered, from Test or from a
   * conversation that started it, names only; null until it answered once
   * with its current settings.
   */
  tools: Pick<McpTool, 'name' | 'readOnly'>[] | null;
}

export interface McpRpcMethods {
  'mcp.list': { params: Record<string, never>; result: { servers: McpServer[]; presets: McpPreset[]; encrypted: boolean } };
  'mcp.save': { params: McpServerInput; result: McpServer };
  'mcp.remove': { params: { id: string }; result: { removed: true } };
  'mcp.toggle': { params: { id: string; enabled: boolean }; result: McpServer };
  'mcp.test': { params: { id: string }; result: McpProbeResult };
  /** Every installed server for one mochi of this machine, in the order of `mcp.list`. */
  'mcp.agent.list': { params: { agentId: string }; result: { connectors: McpConnector[] } };
  /**
   * Turns one server on or off for one mochi. Matching what the scope gives
   * that mochi drops its choice, so the mochi follows the scope again.
   */
  'mcp.agent.toggle': { params: { id: string; agentId: string; enabled: boolean }; result: McpConnector };
}

export interface McpRpcEvents {
  'mcp.changed': Record<string, never>;
}
