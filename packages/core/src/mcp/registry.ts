import { createHash, randomUUID } from 'node:crypto';
import { chmodSync, lstatSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { MCP_PRESETS, McpInputError, mcpEnvKey, mcpHttpOriginChanged, mcpSecretPatch, mcpServerReaches, mcpWithAgentChoice, normalizeMcpServer, type McpConnector, type McpServer, type McpServerInput, type ProjectId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams } from '../errors.ts';
import { currentOs } from '../paths.ts';
import type { StdioServer } from './lazy.ts';
import { McpOAuth, type McpSignIn } from './oauth.ts';
import { mcpToolsOf, probeMcp } from './probe.ts';
import { stdioCommandFound } from './stdio.ts';

/**
 * `oauth`: the server signs in, and the proxy asks it for the token of each
 * request. `readOnly`: its scope is frozen (oauth.ts), and a refused call
 * answers this text as the tool's error.
 */
export interface HttpServer { url: string; headers: Record<string, string>; hasSecretHeaders: boolean; oauth?: McpSignIn; readOnly?: string }
export type ManagedServer = { id: string; redact: (text: string) => string } & (StdioServer | HttpServer);

type Credentials = { env: Record<string, string>; headers: Record<string, string> };
type StoredSecrets = Record<string, Credentials>;
const SERVERS_KEY = 'mcp:servers';
const PENDING_KEY = 'mcp:secrets-pending';
/** `mcp-tools:<id>`: names and read-only flags of the tools the server listed at its last successful test. */
const TOOLS_KEY = 'mcp-tools:';
const MANIFEST_KEY = 'mcp-manifest:managed:';
const emptyCredentials: Credentials = { env: {}, headers: {} };
const encoder = new TextEncoder();
const os = currentOs();
const envKey = (key: string) => mcpEnvKey(key, os);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isStringRecord(value: unknown): value is Record<string, string> {
  return isRecord(value) && Object.values(value).every(item => typeof item === 'string');
}

function isStoredSecrets(value: unknown): value is StoredSecrets {
  return isRecord(value) && Object.values(value).every(item => isRecord(item) && isStringRecord(item.env) && isStringRecord(item.headers));
}

function applyPatch(values: Record<string, string>, patch: Record<string, string | null>, normalize: (key: string) => string): Record<string, string> {
  const next = new Map(Object.entries(values));
  for (const [key, value] of Object.entries(patch)) {
    const old = [...next.keys()].find(candidate => normalize(candidate) === normalize(key));
    if (old !== undefined) next.delete(old);
    if (value !== null) next.set(key, value);
  }
  return Object.fromEntries(next);
}

export class McpRegistry {
  readonly #revisions = new Map<string, number>();
  /** Bumped by a mochi's own switch: its threads' session keys change while other threads keep theirs. */
  readonly #agentRevisions = new Map<string, number>();
  readonly #probes = new Set<AbortController>();
  #revision = 0;
  /** The OAuth sign-ins of the servers that have `oauth`. */
  readonly oauth: McpOAuth;

  constructor(readonly core: Core) {
    this.oauth = new McpOAuth(core, {
      list: () => this.#servers(),
      get: id => this.get(id),
      find: id => this.#servers().find(server => server.id === id),
      changed: (id, ended) => {
        if (ended) this.core.lazyMcp.revoke(id, false);
        this.core.bus.emit('mcp.changed', {});
      },
    });
  }

  #servers(): McpServer[] { return (this.core.journal.getSetting(SERVERS_KEY) as McpServer[] | undefined) ?? []; }

  list(): { servers: McpServer[]; presets: typeof MCP_PRESETS } { return { servers: this.#servers(), presets: MCP_PRESETS }; }

  get(id: unknown): McpServer {
    const server = this.#servers().find(item => item.id === id);
    if (!server) throw invalidParams('id must be an installed MCP server id', { field: 'id', expected: 'an installed MCP server id' });
    return server;
  }

  save(input: McpServerInput): McpServer {
    const servers = this.#servers();
    let next: McpServer;
    try {
      next = normalizeMcpServer(input, servers, id => {
        const project = this.core.journal.getProject(id);
        return !!project && !project.archived && project.kind !== 'drafts';
      }, envKey);
    } catch (error) {
      if (!(error instanceof McpInputError)) throw error;
      throw invalidParams(error.message, { field: error.field, expected: error.expected });
    }
    // A new stdio server whose command this machine cannot find is kept switched off: on, it could only fail.
    if (input.id === undefined && next.enabled && next.transport === 'stdio' && !stdioCommandFound({ command: next.command ?? '', args: next.args ?? [], env: next.env })) {
      next = { ...next, enabled: false };
    }
    const previous = this.#readSecrets();
    const stored = input.id === undefined ? emptyCredentials : this.#credentials(next.id, previous);
    const current = servers.find(server => server.id === next.id);
    const patch = mcpSecretPatch(input, envKey);
    const credentials = {
      env: applyPatch(stored.env, patch.env, envKey),
      headers: applyPatch(mcpHttpOriginChanged(current?.url, next.url) ? {} : stored.headers, patch.headers, key => key.toLowerCase()),
    };
    const updated = { ...previous };
    if (Object.keys(credentials.env).length || Object.keys(credentials.headers).length) {
      Object.defineProperty(updated, next.id, { value: credentials, enumerable: true, configurable: true });
    } else delete updated[next.id];
    this.#write(current !== undefined
      ? servers.map(server => server.id === next.id ? next : server)
      : [...servers, next], next.id, previous, updated);
    // Tokens are for one URL: another one, or no sign-in at all, revokes them.
    if (current?.oauth !== undefined && (next.oauth === undefined || next.url !== current.url)) this.oauth.forget(next.id);
    return next;
  }

  toggle(id: string, enabled: boolean): McpServer {
    if (typeof enabled !== 'boolean') throw invalidParams('enabled must be a boolean', { field: 'enabled', expected: 'a boolean' });
    const current = this.get(id);
    if (current.enabled === enabled) return current;
    const next = { ...current, enabled };
    this.#write(this.#servers().map(server => server.id === id ? next : server), id, undefined, undefined, true);
    return next;
  }

  /** Every installed server as one mochi of this machine gets it. */
  connectors(agentId: unknown): { connectors: McpConnector[] } {
    const agent = this.#agent(agentId);
    return { connectors: this.#servers().map(server => this.#connector(server, agent)) };
  }

  /** The servers one of these mochis' projectless threads gets, by its choice or the scope, whatever their own switch: the connectors linked to them. */
  linkedTo(agentIds: readonly string[]): McpServer[] {
    return this.#servers().filter(server => agentIds.some(agentId => mcpServerReaches({ ...server, enabled: true }, null, agentId)));
  }

  /**
   * A mochi made of others (`agents/merge.ts`) gets every connector linked to
   * one of them, and the others stay off: a choice of its own where the scope
   * would say otherwise. Theirs stay. Written with the write around it; its
   * clients hear of it once that commits.
   */
  gatherChoices(agentId: string, from: readonly string[]): void {
    const records = this.core.workforce.records;
    const linked = new Set(this.linkedTo(from).map(server => server.id));
    const servers = this.#servers();
    const next = servers.map(server => mcpWithAgentChoice(server, agentId, linked.has(server.id), other => other === agentId || records.find('profile', other) !== null));
    if (JSON.stringify(next) === JSON.stringify(servers)) return;
    this.core.journal.setSetting(SERVERS_KEY, next);
    this.core.bus.whenCommitted(() => this.core.bus.emit('mcp.changed', {}));
  }

  /**
   * One mochi's own switch for one server. Nothing else changes: other threads
   * keep their sessions, and the server keeps its cached lists. Turning it off
   * ends it at once in the warm sessions of the mochi's thread and subagents;
   * either way the mochi's next message starts a session with the new set.
   */
  toggleAgent(id: unknown, agentId: unknown, enabled: unknown): McpConnector {
    if (typeof enabled !== 'boolean') throw invalidParams('enabled must be a boolean', { field: 'enabled', expected: 'a boolean' });
    const current = this.get(id);
    const agent = this.#agent(agentId);
    const records = this.core.workforce.records;
    const next = mcpWithAgentChoice(current, agent, enabled, other => records.find('profile', other) !== null);
    if (JSON.stringify(next) === JSON.stringify(current)) return this.#connector(current, agent);
    this.core.journal.setSetting(SERVERS_KEY, this.#servers().map(server => server.id === current.id ? next : server));
    this.#agentRevisions.set(agent, ++this.#revision);
    if (!enabled) this.core.lazyMcp.revoke(current.id, true, threadId => this.core.workforce.resident.ownerOf(threadId) === agent);
    this.core.bus.emit('mcp.changed', {});
    return this.#connector(next, agent);
  }

  #agent(agentId: unknown): string {
    if (typeof agentId !== 'string' || this.core.workforce.records.find('profile', agentId) === null) {
      throw invalidParams('agentId must name a mochi of this machine', { field: 'agentId', expected: 'the id of a mochi on this machine' });
    }
    return agentId;
  }

  /** What its projectless thread gets: the mochi's choice, else the scope, unless the switch or the policy turns the server off. */
  #connector(server: McpServer, agentId: string): McpConnector {
    const on = this.core.policy.values.mcp !== false && mcpServerReaches(server, null, agentId);
    return { server, on, tools: this.#tools(server.id) };
  }

  /** The last test's tool list, else the one a conversation cached when it started the server; null when neither exists. */
  #tools(id: string): McpConnector['tools'] {
    const journal = this.core.journal;
    const tested = journal.getSetting(TOOLS_KEY + id);
    if (Array.isArray(tested)) {
      return tested.flatMap(item => isRecord(item) && typeof item.name === 'string' ? [{ name: item.name, readOnly: item.readOnly === true }] : []);
    }
    const manifest = journal.getSetting(MANIFEST_KEY + id);
    const lists = isRecord(manifest) && isRecord(manifest.lists) ? manifest.lists : {};
    const listed = isRecord(lists['tools/list']) ? lists['tools/list'].tools : undefined;
    return Array.isArray(listed) ? mcpToolsOf(listed).map(({ name, readOnly }) => ({ name, readOnly: readOnly === true })) : null;
  }

  remove(id: string): { removed: true } {
    const current = this.get(id);
    const hasSecrets = current.secretEnvKeys.length > 0 || current.secretHeaderKeys.length > 0;
    let previous: StoredSecrets | undefined;
    if (hasSecrets) {
      try { previous = this.#readSecrets(); }
      catch (error) {
        this.core.log('warn', `mcp: removing ${id} without updating unreadable credentials file: ${error instanceof Error ? error.message : String(error)}`, { source: 'mcp' });
      }
    }
    const updated = previous ? { ...previous } : undefined;
    if (updated) delete updated[id];
    this.#write(this.#servers().filter(server => server.id !== id), id, previous, updated);
    this.oauth.forget(id);
    return { removed: true };
  }

  close(): void {
    for (const probe of this.#probes) probe.abort();
    this.oauth.close();
  }

  revokeManaged(): void {
    const reason = this.core.policy.refusal('mcp');
    for (const probe of this.#probes) probe.abort(reason);
    this.oauth.close(false);
    for (const server of this.#servers()) {
      this.#revisions.set(server.id, ++this.#revision);
      this.core.lazyMcp.revoke(server.id, false);
    }
  }

  async test(id: unknown, caller?: AbortSignal) {
    if (this.core.policy.values.mcp === false) throw this.core.policy.refusal('mcp');
    const definition = this.get(id);
    const revision = this.#revisions.get(definition.id);
    const controller = new AbortController();
    this.#probes.add(controller);
    try {
      const result = await probeMcp(this.core, definition, controller.signal, caller);
      // A test that outlived an edit, a switch or a removal describes settings that are gone.
      if (result.ok && this.#revisions.get(definition.id) === revision && this.#servers().some(server => server.id === definition.id)) this.#noteTools(definition.id, result.tools);
      return result;
    }
    finally { this.#probes.delete(controller); }
  }

  /** Keeps what a successful test listed for the mochis' settings, and tells open clients when it changed. */
  #noteTools(id: string, tools: { name: string; readOnly?: boolean }[]): void {
    const summary = tools.map(tool => ({ name: tool.name, readOnly: tool.readOnly === true }));
    const key = TOOLS_KEY + id;
    if (JSON.stringify(this.core.journal.getSetting(key)) === JSON.stringify(summary)) return;
    this.core.journal.setSetting(key, summary);
    this.core.bus.emit('mcp.changed', {});
  }

  /** `agentId`: the mochi the thread works for (its own thread or a subagent's), whose choices come before the scope. A server that signs in comes once connected. */
  #matching(projectId: ProjectId | null, agentId: string | null): McpServer[] {
    if (this.core.policy.values.mcp === false) return [];
    return this.#servers().filter(server => mcpServerReaches(server, projectId, agentId) && (server.oauth === undefined || this.oauth.connected(server)));
  }

  revision(projectId: ProjectId | null, agentId: string | null = null): string | null {
    const servers = this.#matching(projectId, agentId);
    if (servers.length === 0) return null;
    const pairs = servers.map(server => [server.id, this.#revisions.get(server.id) ?? 0]);
    const own = agentId === null ? undefined : this.#agentRevisions.get(agentId);
    return JSON.stringify(own === undefined ? pairs : { servers: pairs, mochi: own });
  }

  resolve(projectId: ProjectId | null, agentId: string | null = null): Map<string, ManagedServer> {
    const servers = this.#matching(projectId, agentId);
    if (servers.length === 0) return new Map();
    const stored = this.#readSecrets();
    return new Map(servers.map(server => [`boite-managed-${server.id}`, this.runtime(server, stored)]));
  }

  runtime(server: McpServer, stored = this.#readSecrets()): ManagedServer {
    const saved = this.#credentials(server.id, stored);
    const secretEnv = Object.fromEntries(server.secretEnvKeys.filter(key => Object.hasOwn(saved.env, key)).map(key => [key, saved.env[key]!]));
    const secretHeaders = Object.fromEntries(server.secretHeaderKeys.filter(key => Object.hasOwn(saved.headers, key)).map(key => [key, saved.headers[key]!]));
    const parts = new Set<string>();
    const scope = `mcp:${server.id}`;
    for (const [key, value] of Object.entries(server.transport === 'http' ? secretHeaders : secretEnv)) {
      // Fetch trims header values before sending them upstream.
      const sent = server.transport === 'http' ? value.trim() : value;
      const credential = key.toLowerCase() === 'authorization' ? sent.replace(/^[A-Za-z][A-Za-z0-9+.-]*\s+/, '') : sent;
      for (const text of new Set([value, sent, credential])) {
        if (text.length < 4) continue;
        parts.add(text);
        parts.add(encodeURIComponent(text));
        parts.add(JSON.stringify(text).slice(1, -1));
        const encoded = encoder.encode(text);
        const digest = createHash('sha256').update(encoded).digest('hex');
        this.core.secrets.masks.add(scope, digest, key, encoded);
        encoded.fill(0);
      }
    }
    const needles = [...parts].sort((a, b) => b.length - a.length);
    const fromSaved = (text: string): string => {
      for (const needle of needles) text = text.replaceAll(needle, '[redacted]');
      return text;
    };
    const signsIn = server.transport === 'http' && server.oauth !== undefined;
    const redact = signsIn ? (text: string) => this.oauth.redact(server.id, fromSaved(text)) : fromSaved;
    const base = { id: server.id, redact };
    if (server.transport === 'http') {
      return {
        ...base, url: server.url!, headers: { ...server.headers, ...secretHeaders },
        hasSecretHeaders: Object.keys(secretHeaders).length > 0 || signsIn,
        ...(signsIn ? { oauth: this.oauth.signIn(server.id) } : {}),
        ...(signsIn && this.oauth.readOnlyRefusal(server) !== undefined ? { readOnly: this.oauth.readOnlyRefusal(server) } : {}),
      };
    }
    return { ...base, command: server.command!, args: server.args!, env: { ...server.env, ...secretEnv } };
  }

  #credentials(id: string, stored: StoredSecrets): Credentials {
    return Object.hasOwn(stored, id) ? stored[id]! : emptyCredentials;
  }

  /** `keepTools`: only the switch moved, so the tools a test listed still describe the server. */
  #write(servers: McpServer[], id: string, previous?: StoredSecrets, updated?: StoredSecrets, keepTools = false): void {
    const changesSecrets = updated !== undefined && JSON.stringify(previous) !== JSON.stringify(updated);
    const journal = this.core.journal;
    const pending = this.#secretPath(true);
    if (changesSecrets) {
      this.#settleSecrets();
      this.#writeSecrets(pending, updated);
    }
    try {
      journal.db.transaction(() => {
        journal.setSetting(SERVERS_KEY, servers);
        journal.deleteSetting(MANIFEST_KEY + id);
        if (!keepTools) journal.deleteSetting(TOOLS_KEY + id);
        if (changesSecrets) journal.setSetting(PENDING_KEY, true);
      })();
    } catch (error) {
      if (changesSecrets) rmSync(pending, { force: true });
      throw error;
    }
    if (changesSecrets) {
      try { this.#settleSecrets(); }
      catch { this.core.log('warn', 'The MCP credential update is committed but its file could not be finalized'); }
    }
    const kept = servers.some(server => server.id === id);
    if (changesSecrets || !kept) this.core.secrets.masks.removeScope(`mcp:${id}`);
    if (kept) this.#revisions.set(id, ++this.#revision);
    else this.#revisions.delete(id);
    this.core.lazyMcp.revoke(id);
    this.core.bus.emit('mcp.changed', {});
  }

  #secretPath(pending = false): string { return join(this.core.dataDir, pending ? 'mcp-secrets.pending.json' : 'mcp-secrets.json'); }

  /** The database marker chooses which file is current across a core crash. */
  #settleSecrets(): void {
    const journal = this.core.journal;
    if (journal.getSetting(PENDING_KEY) === true) {
      try { renameSync(this.#secretPath(true), this.#secretPath()); }
      catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error; }
      journal.deleteSetting(PENDING_KEY);
    } else rmSync(this.#secretPath(true), { force: true });
  }

  #readSecrets(): StoredSecrets {
    if (this.core.journal.getSetting(PENDING_KEY) === true) {
      try { this.#settleSecrets(); }
      catch {
        // A committed draft stays current even if the last step cannot run yet.
        const pending = this.#readSecretFile(this.#secretPath(true));
        if (pending !== undefined) return pending;
      }
    }
    return this.#readSecretFile(this.#secretPath()) ?? {};
  }

  #readSecretFile(path: string): StoredSecrets | undefined {
    try {
      const stat = lstatSync(path);
      if (!stat.isFile()) throw new Error('mcp-secrets.json must be a regular file');
      if (process.platform !== 'win32' && (stat.mode & 0o777) !== 0o600) chmodSync(path, 0o600);
      const parsed: unknown = JSON.parse(readFileSync(path, 'utf8'));
      if (!isStoredSecrets(parsed)) throw new Error('mcp-secrets.json has an invalid shape');
      return parsed;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ENOENT') return undefined;
      const reason = error instanceof SyntaxError
        ? 'invalid JSON'
        : error instanceof Error && error.message.startsWith('mcp-secrets.json ')
          ? error.message
          : typeof (error as NodeJS.ErrnoException).code === 'string'
            ? (error as NodeJS.ErrnoException).code
            : 'unreadable file';
      throw new Error(`Cannot read MCP credentials file ${path}: ${reason}. Expected a JSON object of server credentials; fix or remove the file to reset stored MCP credentials.`);
    }
  }

  #writeSecrets(path: string, secrets: StoredSecrets): void {
    const temporary = `${path}.${randomUUID()}.tmp`;
    try {
      writeFileSync(temporary, JSON.stringify(secrets), { flag: 'wx', mode: 0o600, flush: true });
      renameSync(temporary, path);
    } finally {
      rmSync(temporary, { force: true });
    }
  }
}
