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
  /**
   * The server signs in with OAuth: the owner connects it once with
   * `mcp.oauth.start`, and the core adds the token to every request it
   * forwards. HTTP only, never with a saved `Authorization` header. An edit
   * that omits it turns the sign-in off and forgets the tokens.
   */
  oauth?: McpOAuthConfig;
}

export interface McpOAuthConfig {
  /**
   * A client registered with the server's authorization server ahead of
   * time. Without one, Boite registers itself where the server allows it.
   */
  clientId?: string;
  /** The scopes to ask for, space-separated; else the ones the server names. */
  scope?: string;
}

/**
 * `disconnected`: never signed in, or signed out. `pending`: a sign-in page is
 * open. `connected`: a token is saved. `reconnect`: the server or its
 * authorization server refused the saved token for good; signing in again
 * restores it.
 */
export type McpAuthState = 'disconnected' | 'pending' | 'connected' | 'reconnect';

/** Where one OAuth server's sign-in stands. Never carries a token or a client secret. */
export interface McpAuthStatus {
  id: string;
  state: McpAuthState;
  /** While pending: the sign-in page to open. */
  url?: string;
  /** The loopback address the sign-in page comes back to; also the one to register a client for. */
  redirectUri?: string;
  /**
   * The authorization server takes no registration from Boite: the owner
   * registers a client for `redirectUri` there and gives its ID to
   * `mcp.oauth.start`.
   */
  needsClient?: boolean;
  /** With `needsClient`: the authorization server takes no client without its secret, so the secret is required too. */
  needsSecret?: boolean;
  /** The server refused a call for want of a scope; signing in again asks for it. */
  insufficientScope?: boolean;
  /** When the saved access token ends, in ms since the epoch; the core renews it before. */
  expiresAt?: number;
  /** Why the last sign-in or renewal failed. */
  error?: string;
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
  /** The preset signs in with OAuth instead of a pasted token. */
  oauth?: McpOAuthConfig;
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
  /**
   * Why a test failed, when the client can say it in its own language:
   * `commandMissing`, a stdio server whose command is not installed on this
   * machine; `timeout`, a server that did not answer before the test's
   * deadline; `exited`, a stdio server that ended before it answered, as a
   * program that is not an MCP server does; `signIn`, a server that signs in
   * and is not connected, or whose sign-in was withdrawn; `unreachable`, an
   * HTTP server whose address refused the connection or whose host name does
   * not resolve; `httpStatus`, an HTTP server that answered with an error
   * status, given in `status`. `error` keeps the detail either way.
   */
  failure?: McpProbeFailure;
  /** The HTTP status of an `httpStatus` failure. */
  status?: number;
}

export type McpProbeFailure = 'commandMissing' | 'timeout' | 'exited' | 'signIn' | 'unreachable' | 'httpStatus';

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
  /**
   * `missing` holds the ids of the stdio servers whose command this machine
   * cannot find, switched on or off: they cannot start until it is installed.
   * Absent from an older core.
   */
  'mcp.list': { params: Record<string, never>; result: { servers: McpServer[]; presets: McpPreset[]; encrypted: boolean; missing?: string[] } };
  /**
   * Add or edit a server. A new stdio server asked on whose command this
   * machine cannot find comes back with `enabled: false`: it is saved
   * switched off, as it could only fail.
   */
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
  /** Where the sign-in of a server with `oauth` stands. */
  'mcp.oauth.status': { params: { id: string }; result: McpAuthStatus };
  /**
   * Opens a sign-in: discovers the server's authorization server, registers
   * Boite there when it may, and answers `pending` with the page to open, or
   * `needsClient`. `client` is one the owner registered; its secret never
   * leaves a private network in plain. The page comes back to a loopback address of
   * the core's machine, or to `mcp.oauth.complete`.
   */
  'mcp.oauth.start': { params: { id: string; client?: { id: string; secret?: string } }; result: McpAuthStatus };
  /** The address the sign-in page ended on, pasted from another device. */
  'mcp.oauth.complete': { params: { id: string; callback: string }; result: McpAuthStatus };
  /** Cancels a sign-in in progress, keeping an earlier connection; otherwise signs out: revokes the tokens where the server allows it and forgets them. */
  'mcp.oauth.disconnect': { params: { id: string }; result: McpAuthStatus };
}

export interface McpRpcEvents {
  'mcp.changed': Record<string, never>;
}
