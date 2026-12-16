/*
 * The OAuth sign-ins of the owner's MCP servers: one in progress per server,
 * the tokens it left, their renewal and their revocation. The proxy asks for
 * a token request by request (`signIn`), so an agent never sees one: what it
 * gets back is redacted, and the core's logs and transcripts mask them.
 * Owner-only, as `mcp.save` is: no agent or plugin starts a sign-in or reads
 * a token. See docs/internals/mcp.md.
 */
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { GMAIL_MCP_SCOPE, GMAIL_MCP_URL, type McpAuthStatus, type McpServer } from '@boite/contracts';
import { loopbackCallback } from '../login-callback.ts';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, unavailable } from '../errors.ts';
import type { CallbackListener, CallbackOutcome } from './oauth-callback.ts';
import type * as Protocol from './oauth-protocol.ts';
import { SignInStore, type SignInRecord } from './oauth-store.ts';

/**
 * Boite's client ID metadata document: the HTTPS address an authorization
 * server that takes CIMD fetches as Boite's client ID. Off until Boite hosts
 * one; docs/internals/mcp.md says what it holds.
 */
const CLIENT_METADATA_URL: string | null = null;
const SIGN_IN_TIMEOUT_MS = 10 * 60_000;
const TOKEN_TIMEOUT_MS = 30_000;
/** A token this close to its end is renewed before it is sent. */
const RENEW_BEFORE_MS = 60_000;
/** A connected server's token this close to its end is renewed in the background, so an idle server's refresh token does not lapse. */
const RENEW_AHEAD_MS = 5 * 60_000;
/** Background renewals of one server start at most this often: a failed one is tried again after it. */
const RENEW_RETRY_MS = 60_000;
/** setTimeout's longest delay: a renewal further away waits in steps. */
const MAX_TIMER_MS = 2 ** 31 - 1;
const MASK_SCOPE = 'mcp-oauth:';
const MASK_NAME = 'MCP sign-in';
const encoder = new TextEncoder();

/** What the proxy asks of one server's sign-in, request by request. */
export interface McpSignIn {
  /** The token to send, renewed first when it is about to end; null when there is none. */
  token(): Promise<string | null>;
  /** The server answered 401 to this token: a renewed one, or null once the sign-in is lost. */
  rejected(token: string): Promise<string | null>;
  /** A renewed token was refused too: the owner signs in again. */
  failed(): void;
  /** The server answered 403, with this challenge. */
  forbidden(challenge: string | null): void;
}

/** What the registry gives the sign-ins. */
export interface SignInHost {
  list(): McpServer[];
  get(id: unknown): McpServer;
  find(id: string): McpServer | undefined;
  /** `ended`: the server's tokens are gone, so are its warm sessions. Tells open clients either way. */
  changed(id: string, ended: boolean): void;
}

interface Pending {
  id: string;
  serverUrl: string;
  url: string;
  redirectUri: string;
  port: number;
  state: string;
  verifier: string;
  issuer: string;
  issParameter: boolean;
  resource: string;
  tokenEndpoint: string;
  revocationEndpoint?: string;
  client: Protocol.OAuthClient;
  listener: CallbackListener;
  timer?: ReturnType<typeof setTimeout>;
  settling: boolean;
}

/** The timers of background renewals; a test replaces them with a simulated clock. */
export interface RenewalTimers {
  set(run: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const realTimers: RenewalTimers = {
  set: (run, ms) => setTimeout(run, ms).unref(),
  clear: handle => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

function userClient(value: unknown): { id: string; secret?: string } | undefined {
  if (value === undefined || value === null) return undefined;
  if (typeof value !== 'object' || Array.isArray(value)) throw invalidParams('client must be an object', { field: 'client', expected: 'an object with id and an optional secret' });
  const { id, secret } = value as Record<string, unknown>;
  if (typeof id !== 'string' || id.trim().length === 0 || id.length > 512 || /\p{Cc}/u.test(id)) {
    throw invalidParams('client.id must be a client ID', { field: 'client.id', expected: 'a client ID of up to 512 characters without control characters' });
  }
  if (secret !== undefined && (typeof secret !== 'string' || secret.length > 2048 || /\p{Cc}/u.test(secret))) {
    throw invalidParams('client.secret must be a client secret', { field: 'client.secret', expected: 'a client secret of up to 2048 characters without control characters' });
  }
  return { id: id.trim(), ...(typeof secret === 'string' && secret.length > 0 ? { secret } : {}) };
}

function reasonOf(error: unknown): string {
  if (error instanceof Error && (error.name === 'TimeoutError' || error.name === 'AbortError')) return 'The authorization server did not answer in time';
  return messageOf(error);
}

function union(...scopes: (string | undefined)[]): string | undefined {
  const all = new Set(scopes.flatMap(scope => scope?.split(/\s+/) ?? []).filter(Boolean));
  return all.size ? [...all].join(' ') : undefined;
}

export class McpOAuth {
  /** A test seam: every core's background renewals run on these timers. */
  static timers: RenewalTimers = realTimers;
  /** A test seam: the CIMD path stays off until this names a document. */
  clientMetadataUrl: string | null = CLIENT_METADATA_URL;
  readonly #pending = new Map<string, Pending>();
  readonly #starting = new Map<string, AbortController>();
  readonly #renewing = new Map<string, Promise<string | null>>();
  readonly #errors = new Map<string, string>();
  /** Servers whose authorization server took no registration: the redirect address to register a client for, and whether that client needs its secret. */
  readonly #needsClient = new Map<string, { redirectUri: string; needsSecret: boolean }>();
  /** Per connected server: the timer of its next background renewal, and when the last one started. */
  readonly #renewals = new Map<string, unknown>();
  readonly #renewedAt = new Map<string, number>();
  #closed = false;
  #store: SignInStore | null = null;
  #protocol: Promise<typeof Protocol> | null = null;

  constructor(readonly core: Core, readonly host: SignInHost) {}

  /** The file is read on first use, and its tokens are masked from then on. */
  #records(): SignInStore {
    if (this.#store === null) {
      this.#store = new SignInStore(join(this.core.dataDir, 'mcp-oauth.json'), message => this.core.log('warn', message, { source: 'mcp' }));
      for (const [id, record] of this.#store.all()) this.#mask(id, record);
    }
    return this.#store;
  }

  #protocolModule(): Promise<typeof Protocol> {
    return this.#protocol ??= import('./oauth-protocol.ts');
  }

  /** The sign-in of the server's current URL, if any. */
  #record(server: McpServer): SignInRecord | undefined {
    const record = this.#records().get(server.id);
    return record?.url === server.url ? record : undefined;
  }

  #oauthServer(id: unknown): McpServer {
    const server = this.host.get(id);
    if (server.transport !== 'http' || server.oauth === undefined) {
      throw invalidParams('id must name a server that signs in with OAuth', { field: 'id', expected: 'an installed HTTP server with oauth' });
    }
    return server;
  }

  /**
   * The one scope Boite ever asks this server for, whatever its settings or a
   * refusal say: the Gmail connector's stays read-only, so Google refuses its
   * tools that send, delete or label (agents/mail/, docs/internals/mcp.md).
   */
  frozenScope(server: Pick<McpServer, 'url'>): string | undefined {
    return server.url !== undefined && server.url === (this.core.mailOptions.gmailUrl ?? GMAIL_MCP_URL) ? GMAIL_MCP_SCOPE : undefined;
  }

  /**
   * What a refusal of this server's tool becomes for the caller when its scope
   * is frozen: a tool result that says why, so a model neither retries nor
   * asks for more access (http.ts).
   */
  readOnlyRefusal(server: Pick<McpServer, 'url' | 'name'>): string | undefined {
    if (this.frozenScope(server) === undefined) return undefined;
    return `${server.name} is read-only in Boite (gmail.readonly): sending, replying, forwarding, drafts, deleting, spam and labels are refused. Do not retry and do not ask for more access; tell the user what you would have done instead.`;
  }

  /** The server's sign-in holds a client the owner gave, for its next sign-in. */
  hasOwnClient(server: McpServer): boolean {
    return Object.values(this.#record(server)?.clients ?? {}).some(client => client.source === 'user');
  }

  /**
   * Keeps a client the owner registered, for the server's next sign-in,
   * without starting one: a Mail trigger's plan hands over the one Google's
   * console made (agents/mail/mailboxes.ts). Tokens a former client of the
   * same authorization server got are revoked, as they belong to it. With
   * `unlessHeld`, a server that holds a client of the owner's by the time its
   * sign-in is known keeps it, and that error is thrown.
   */
  async keepClient(id: unknown, given: unknown, unlessHeld?: Error): Promise<McpAuthStatus> {
    if (this.core.policy.values.mcp === false) throw this.core.policy.refusal('mcp');
    const server = this.#oauthServer(id);
    const user = userClient(given);
    if (user === undefined) throw invalidParams('client must be an object', { field: 'client', expected: 'an object with id and an optional secret' });
    const protocol = await this.#protocolModule();
    let found: Protocol.Discovery;
    try { found = await protocol.discover(server.url!, AbortSignal.timeout(TOKEN_TIMEOUT_MS)); }
    catch (error) { throw unavailable(`Could not reach the sign-in of ${server.name}: ${reasonOf(error)}`, { id: server.id }); }
    const authMethod = protocol.preferredAuthMethod(found.authServer, user.secret !== undefined);
    if (authMethod === null) throw unavailable(`The sign-in of ${server.name} takes no client secret Boite can send`, { id: server.id });
    const issuer = found.authServer.issuer;
    if (unlessHeld !== undefined && this.hasOwnClient(this.#oauthServer(server.id))) throw unlessHeld;
    const before = this.#record(server);
    if (before?.tokens !== undefined && before.issuer === issuer && before.clients[issuer]?.clientId !== user.id) await this.disconnect(server.id);
    const record = this.#record(server) ?? { url: server.url!, clients: {} };
    const client: Protocol.OAuthClient = { clientId: user.id, ...(user.secret !== undefined ? { clientSecret: user.secret } : {}), authMethod, source: 'user' };
    const next: SignInRecord = { ...record, clients: { ...record.clients, [issuer]: client } };
    this.#records().set(server.id, next);
    this.#mask(server.id, next);
    this.#needsClient.delete(server.id);
    this.#errors.delete(server.id);
    this.host.changed(server.id, false);
    return this.status(server.id);
  }

  /** Whether the server has a token to send: a server that signs in reaches threads only then. */
  connected(server: McpServer): boolean {
    const record = this.#record(server);
    return record?.tokens !== undefined && record.lost !== true;
  }

  status(id: unknown): McpAuthStatus {
    const server = this.host.get(id);
    const error = this.#errors.get(server.id);
    const base = { id: server.id, ...(error !== undefined ? { error } : {}) };
    if (server.oauth === undefined) return { ...base, state: 'disconnected' };
    const pending = this.#pending.get(server.id);
    if (pending !== undefined) return { id: server.id, state: 'pending', url: pending.url, redirectUri: pending.redirectUri };
    if (this.#starting.has(server.id)) return { id: server.id, state: 'pending' };
    const record = this.#record(server);
    if (record?.tokens !== undefined && record.lost !== true) {
      return {
        ...base, state: 'connected',
        ...(record.tokens.expiresAt !== undefined ? { expiresAt: record.tokens.expiresAt } : {}),
        ...(record.insufficientScope ? { insufficientScope: true } : {}),
      };
    }
    if (record?.lost) return { ...base, state: 'reconnect' };
    const asked = this.#needsClient.get(server.id);
    return { ...base, state: 'disconnected', ...(asked !== undefined ? { needsClient: true, redirectUri: asked.redirectUri, ...(asked.needsSecret ? { needsSecret: true } : {}) } : {}) };
  }

  /**
   * Discovers the server's authorization server, picks a client (the one the
   * owner gives, the server's own, Boite's metadata document, a registration),
   * and opens the loopback address the sign-in page comes back to.
   */
  async start(id: unknown, given?: unknown): Promise<McpAuthStatus> {
    if (this.core.policy.values.mcp === false) throw this.core.policy.refusal('mcp');
    const server = this.#oauthServer(id);
    const user = userClient(given);
    this.#cancel(server.id);
    this.#errors.delete(server.id);
    // The form the owner filled comes back with the failure, so a missing secret can still be given.
    const asked = user !== undefined ? this.#needsClient.get(server.id) : undefined;
    this.#needsClient.delete(server.id);
    const controller = new AbortController();
    this.#starting.set(server.id, controller);
    let listener: CallbackListener | undefined;
    try {
      const protocol = await this.#protocolModule();
      const found = await protocol.discover(server.url!, controller.signal);
      const { authServer } = found;
      const record = this.#record(server) ?? { url: server.url!, clients: {} };
      const { listenForCallback } = await import('./oauth-callback.ts');
      controller.signal.throwIfAborted();
      // A client the owner registers names one redirect address: its port is kept, and a busy one is said, never swapped for another.
      const stored = Object.hasOwn(record.clients, authServer.issuer) ? record.clients[authServer.issuer] : undefined;
      const ownOnly = !server.oauth?.clientId && !(this.clientMetadataUrl !== null && authServer.cimd) && authServer.registrationEndpoint === undefined;
      const pinned = record.port !== undefined && (user !== undefined || stored?.source === 'user' || ownOnly);
      try { listener = listenForCallback(record.port, url => this.#callback(server.id, url), pinned); }
      catch (error) {
        if (!pinned || (error as NodeJS.ErrnoException).code !== 'EADDRINUSE') throw error;
        const busy = `port ${record.port} is taken by another program, and the sign-in comes back to http://127.0.0.1:${record.port}/callback only, the redirect address of your own client: close that program, then sign in again`;
        this.#errors.set(server.id, busy);
        throw new protocol.OAuthError(busy);
      }
      const redirectUri = listener.redirectUri;
      const client = this.#client(protocol, server, authServer, record, user, redirectUri)
        ?? (authServer.registrationEndpoint !== undefined ? await protocol.register(authServer, redirectUri, controller.signal) : null);
      controller.signal.throwIfAborted();
      const current = this.host.find(server.id);
      if (current?.oauth === undefined || current.url !== server.url) throw new protocol.OAuthError('The server changed while its sign-in started');
      if (client === null) {
        listener.close();
        listener = undefined;
        this.#records().set(server.id, { ...record, port: Number(new URL(redirectUri).port) });
        this.#needsClient.set(server.id, { redirectUri, needsSecret: protocol.preferredAuthMethod(authServer, false) === null });
        this.#starting.delete(server.id);
        return this.status(server.id);
      }
      const { verifier, challenge } = protocol.pkce();
      const state = protocol.randomState();
      const scope = this.#scope(server, found, record);
      const next: SignInRecord = { ...record, port: listener.port, clients: { ...record.clients, [authServer.issuer]: client } };
      this.#records().set(server.id, next);
      this.#mask(server.id, next);
      const pending: Pending = {
        id: server.id,
        serverUrl: server.url!,
        url: protocol.authorizationUrl(authServer, { clientId: client.clientId, redirectUri, challenge, state, resource: found.resource, ...(scope !== undefined ? { scope } : {}) }),
        redirectUri,
        port: listener.port,
        state,
        verifier,
        issuer: authServer.issuer,
        issParameter: authServer.issParameter,
        resource: found.resource,
        tokenEndpoint: authServer.tokenEndpoint,
        ...(authServer.revocationEndpoint !== undefined ? { revocationEndpoint: authServer.revocationEndpoint } : {}),
        client,
        listener,
        settling: false,
      };
      pending.timer = setTimeout(() => this.#expire(pending), SIGN_IN_TIMEOUT_MS);
      pending.timer.unref?.();
      this.#pending.set(server.id, pending);
      listener = undefined;
      return this.status(server.id);
    } catch (error) {
      listener?.close();
      if (controller.signal.aborted) return this.status(server.id);
      if (asked !== undefined) this.#needsClient.set(server.id, asked);
      throw unavailable(`Could not start the sign-in to ${server.name}: ${reasonOf(error)}`, { id: server.id });
    } finally {
      if (this.#starting.get(server.id) === controller) this.#starting.delete(server.id);
      this.host.changed(server.id, false);
    }
  }

  /** In the spec's order: a client the owner or the server gives, Boite's metadata document, then a registration of ours. */
  #client(protocol: typeof Protocol, server: McpServer, authServer: Protocol.AuthServer, record: SignInRecord, user: { id: string; secret?: string } | undefined, redirectUri: string): Protocol.OAuthClient | null {
    const stored = Object.hasOwn(record.clients, authServer.issuer) ? record.clients[authServer.issuer] : undefined;
    if (user !== undefined) {
      const authMethod = protocol.preferredAuthMethod(authServer, user.secret !== undefined);
      if (authMethod === null) throw new protocol.OAuthError(user.secret === undefined ? 'The authorization server needs a client secret' : 'The authorization server takes no client secret Boite can send');
      return { clientId: user.id, ...(user.secret !== undefined ? { clientSecret: user.secret } : {}), authMethod, source: 'user' };
    }
    const preset = server.oauth?.clientId;
    if (preset !== undefined && preset !== '') return stored?.clientId === preset ? stored : { clientId: preset, authMethod: 'none', source: 'preset' };
    if (stored?.source === 'user') return stored;
    if (this.clientMetadataUrl !== null && authServer.cimd) return { clientId: this.clientMetadataUrl, authMethod: 'none', source: 'cimd' };
    if (stored?.source === 'dcr' && stored.redirectUri === redirectUri) return stored;
    return null;
  }

  /** The server's own scopes, else the challenge's or its metadata's, plus what refusals asked for since; a frozen scope alone. */
  #scope(server: McpServer, found: Protocol.Discovery, record: SignInRecord): string | undefined {
    const frozen = this.frozenScope(server);
    if (frozen !== undefined) return frozen;
    const scope = union(server.oauth?.scope ?? found.scope, record.wantedScope);
    // offline_access asks for a refresh token where the authorization server lists it.
    if (scope !== undefined && server.oauth?.scope === undefined && found.authServer.scopes?.includes('offline_access')) return union(scope, 'offline_access');
    return scope;
  }

  async #callback(id: string, url: URL): Promise<CallbackOutcome> {
    const pending = this.#pending.get(id);
    if (pending === undefined || pending.settling || url.searchParams.get('state') !== pending.state) return 'stray';
    return await this.#finish(pending, url) ? 'connected' : 'failed';
  }

  /** The address a sign-in page ended on, pasted from a device the core's loopback address does not reach. */
  async complete(id: unknown, callback: unknown): Promise<McpAuthStatus> {
    if (this.core.policy.values.mcp === false) throw this.core.policy.refusal('mcp');
    const server = this.#oauthServer(id);
    const pending = this.#pending.get(server.id);
    if (pending === undefined) throw invalidParams('no sign-in of this server is waiting', { field: 'id', expected: 'a server whose sign-in is in progress' });
    const url = typeof callback === 'string' && callback.length <= 32_768 ? loopbackCallback(callback) : null;
    if (url === null || url.port !== String(pending.port) || url.pathname !== '/callback' || url.searchParams.get('state') !== pending.state) {
      throw invalidParams('callback must be the address this sign-in page ended on', { field: 'callback', expected: `${pending.redirectUri}?… with this sign-in's state` });
    }
    if (!pending.settling) await this.#finish(pending, url);
    return this.status(server.id);
  }

  async #finish(pending: Pending, url: URL): Promise<boolean> {
    pending.settling = true;
    clearTimeout(pending.timer);
    let tokens: Protocol.OAuthTokens | undefined;
    const protocol = await this.#protocolModule();
    try {
      const code = protocol.callbackCode(url, pending);
      tokens = await protocol.exchangeCode(pending.tokenEndpoint, pending.client, { code, redirectUri: pending.redirectUri, verifier: pending.verifier, resource: pending.resource }, AbortSignal.timeout(TOKEN_TIMEOUT_MS));
      const server = this.host.find(pending.id);
      if (this.#pending.get(pending.id) !== pending || server?.oauth === undefined || server.url !== pending.serverUrl) {
        throw new protocol.OAuthError('The sign-in was cancelled or the server changed while it completed');
      }
      const { lost: _lost, insufficientScope: _scope, wantedScope: _wanted, ...record } = this.#record(server) ?? { url: pending.serverUrl, clients: {} };
      const next: SignInRecord = {
        ...record,
        resource: pending.resource,
        issuer: pending.issuer,
        tokenEndpoint: pending.tokenEndpoint,
        ...(pending.revocationEndpoint !== undefined ? { revocationEndpoint: pending.revocationEndpoint } : {}),
        clients: { ...record.clients, [pending.issuer]: pending.client },
        tokens,
      };
      if (pending.revocationEndpoint === undefined) delete next.revocationEndpoint;
      this.#records().set(pending.id, next);
      this.#mask(pending.id, next);
      this.#errors.delete(pending.id);
      // A sign-in counts as a renewal: a token that ends within 5 minutes is renewed a minute later, not at once.
      this.#renewedAt.set(pending.id, Date.now());
      this.#schedule(pending.id);
      return true;
    } catch (error) {
      if (tokens !== undefined) void this.#revoke(pending.revocationEndpoint, pending.client, tokens);
      if (this.#pending.get(pending.id) === pending) this.#errors.set(pending.id, reasonOf(error));
      return false;
    } finally {
      pending.listener.close();
      if (this.#pending.get(pending.id) === pending) this.#pending.delete(pending.id);
      this.host.changed(pending.id, false);
    }
  }

  #expire(pending: Pending): void {
    if (this.#pending.get(pending.id) !== pending || pending.settling) return;
    this.#cancel(pending.id);
    this.#errors.set(pending.id, 'The sign-in page was not completed within 10 minutes');
    this.host.changed(pending.id, false);
  }

  #cancel(id: string): void {
    this.#starting.get(id)?.abort();
    this.#starting.delete(id);
    const pending = this.#pending.get(id);
    if (pending === undefined) return;
    this.#pending.delete(id);
    clearTimeout(pending.timer);
    pending.listener.close();
  }

  /**
   * Cancels a sign-in in progress, which leaves an earlier connection as it
   * was; otherwise signs out: the tokens are revoked where the server allows
   * it, and forgotten.
   */
  async disconnect(id: unknown): Promise<McpAuthStatus> {
    const server = this.host.get(id);
    const cancelling = this.#pending.has(server.id) || this.#starting.has(server.id);
    this.#cancel(server.id);
    this.#errors.delete(server.id);
    this.#needsClient.delete(server.id);
    if (cancelling) {
      this.host.changed(server.id, false);
      return this.status(server.id);
    }
    const record = this.#records().get(server.id);
    if (record !== undefined && (record.tokens !== undefined || record.lost || record.insufficientScope)) {
      // The clients stay: signing in again needs no new registration.
      const { tokens, lost: _lost, insufficientScope: _scope, wantedScope: _wanted, ...rest } = record;
      this.#records().set(server.id, rest);
      this.#unschedule(server.id);
      if (tokens !== undefined && record.issuer !== undefined) await this.#revoke(record.revocationEndpoint, record.clients[record.issuer], tokens);
    }
    this.host.changed(server.id, true);
    return this.status(server.id);
  }

  /** The server is gone, signs in no more, or moved: its tokens are revoked and everything of its sign-in forgotten. */
  forget(id: string): void {
    this.#cancel(id);
    this.#unschedule(id);
    this.#errors.delete(id);
    this.#needsClient.delete(id);
    const record = this.#records().get(id);
    if (record === undefined) return;
    this.#records().set(id, undefined);
    if (record.tokens !== undefined && record.issuer !== undefined) void this.#revoke(record.revocationEndpoint, record.clients[record.issuer], record.tokens);
  }

  /** Revocation goes out unless the machine policy closed MCP connections. */
  async #revoke(endpoint: string | undefined, client: Protocol.OAuthClient | undefined, tokens: Protocol.OAuthTokens): Promise<void> {
    if (endpoint === undefined || client === undefined || this.core.policy.values.mcp === false) return;
    const protocol = await this.#protocolModule();
    await Promise.all([
      tokens.refreshToken !== undefined ? protocol.revoke(endpoint, client, tokens.refreshToken, 'refresh_token') : undefined,
      protocol.revoke(endpoint, client, tokens.accessToken, 'access_token'),
    ]);
  }

  /** What the proxy of one server asks for. */
  signIn(id: string): McpSignIn {
    return {
      token: () => this.#token(id),
      rejected: token => this.#rejected(id, token),
      failed: () => this.#lose(id),
      forbidden: challenge => { void this.#forbidden(id, challenge); },
    };
  }

  #live(id: string): Protocol.OAuthTokens | undefined {
    const record = this.#records().get(id);
    return record?.lost ? undefined : record?.tokens;
  }

  async #token(id: string): Promise<string | null> {
    const tokens = this.#live(id);
    if (tokens === undefined) return null;
    if (tokens.expiresAt === undefined || tokens.expiresAt - Date.now() > RENEW_BEFORE_MS) return tokens.accessToken;
    return this.#renew(id, tokens.accessToken, false);
  }

  async #rejected(id: string, token: string): Promise<string | null> {
    const tokens = this.#live(id);
    if (tokens === undefined) return null;
    if (tokens.accessToken !== token) return tokens.accessToken;
    // A background renewal it joined may fail for a while and keep the token that was just refused.
    const next = await this.#renew(id, token, true);
    return next === token ? null : next;
  }

  /** One renewal per server at a time: the requests that need it wait for the same one. */
  #renew(id: string, stale: string, rejected: boolean): Promise<string | null> {
    const running = this.#renewing.get(id);
    if (running !== undefined) return running;
    const renewal = this.#refresh(id, stale, rejected).finally(() => this.#renewing.delete(id));
    this.#renewing.set(id, renewal);
    return renewal;
  }

  async #refresh(id: string, stale: string, rejected: boolean): Promise<string | null> {
    const record = this.#records().get(id);
    const tokens = record?.lost ? undefined : record?.tokens;
    if (record === undefined || tokens === undefined) return null;
    if (tokens.accessToken !== stale) return tokens.accessToken;
    const unusable = rejected || (tokens.expiresAt !== undefined && tokens.expiresAt <= Date.now());
    const client = record.issuer !== undefined && Object.hasOwn(record.clients, record.issuer) ? record.clients[record.issuer] : undefined;
    if (tokens.refreshToken === undefined || client === undefined || record.tokenEndpoint === undefined || record.resource === undefined) {
      if (unusable) this.#lose(id);
      return unusable ? null : stale;
    }
    if (this.core.policy.values.mcp === false) return null;
    const protocol = await this.#protocolModule();
    try {
      const next = await protocol.refresh(record.tokenEndpoint, client, tokens.refreshToken, record.resource, AbortSignal.timeout(TOKEN_TIMEOUT_MS));
      const latest = this.#records().get(id);
      // Signed out or in again meanwhile: this renewal belongs to tokens that are gone.
      if (!McpOAuth.#current(latest, tokens)) {
        void this.#revoke(record.revocationEndpoint, client, next);
        return this.#live(id)?.accessToken ?? null;
      }
      // Rotation: the new refresh token replaces the old; a server that sends none keeps the old one valid.
      const saved: Protocol.OAuthTokens = { ...next, ...(next.refreshToken === undefined ? { refreshToken: tokens.refreshToken } : {}) };
      const updated = { ...latest, tokens: saved };
      this.#records().set(id, updated);
      this.#mask(id, updated);
      this.#errors.delete(id);
      this.#schedule(id);
      return saved.accessToken;
    } catch (error) {
      // Signed out or in again meanwhile: the refusal or the failure was about tokens that are gone.
      const latest = this.#records().get(id);
      if (!McpOAuth.#current(latest, tokens)) return this.#live(id)?.accessToken ?? null;
      if (error instanceof protocol.OAuthError && ['invalid_grant', 'invalid_client', 'unauthorized_client'].includes(error.code ?? '')) {
        this.#lose(id);
        return null;
      }
      this.#errors.set(id, `Could not renew the sign-in: ${reasonOf(error)}`);
      return unusable ? null : stale;
    }
  }

  /** Still the sign-in a renewal started from: a new sign-in brings a new access token even when the server reuses its refresh token. */
  static #current(latest: SignInRecord | undefined, tokens: Protocol.OAuthTokens): latest is SignInRecord {
    return latest?.lost !== true && latest?.tokens?.accessToken === tokens.accessToken && latest.tokens.refreshToken === tokens.refreshToken;
  }

  /** The saved tokens were refused for good: they are dropped, and the server waits for a new sign-in. */
  #lose(id: string): void {
    const record = this.#records().get(id);
    if (record === undefined || record.lost) return;
    const { tokens: _tokens, ...rest } = record;
    this.#records().set(id, { ...rest, lost: true });
    this.#unschedule(id);
    this.host.changed(id, true);
  }

  async #forbidden(id: string, header: string | null): Promise<void> {
    const challenge = (await this.#protocolModule()).bearerChallenge(header);
    if (challenge?.error !== 'insufficient_scope') return;
    // A frozen scope asks for nothing more: the refusal stands, and the next sign-in asks for the same.
    const server = this.host.find(id);
    if (server !== undefined && this.frozenScope(server) !== undefined) return;
    const record = this.#records().get(id);
    if (record?.tokens === undefined || record.lost) return;
    const wanted = union(record.wantedScope, challenge.scope);
    if (record.insufficientScope && record.wantedScope === wanted) return;
    this.#records().set(id, { ...record, insufficientScope: true, ...(wanted !== undefined ? { wantedScope: wanted } : {}) });
    this.host.changed(id, false);
  }

  /** The proxy's redaction of this server's tokens and client secrets, in the forms a JSON or a URL carries them. */
  redact(id: string, text: string): string {
    const record = this.#store?.get(id);
    if (record === undefined) return text;
    const values = [record.tokens?.accessToken, record.tokens?.refreshToken, ...Object.values(record.clients).map(client => client.clientSecret)];
    const needles = new Set<string>();
    for (const value of values) {
      if (value === undefined || value.length < 4) continue;
      needles.add(value);
      needles.add(encodeURIComponent(value));
      needles.add(JSON.stringify(value).slice(1, -1));
    }
    for (const needle of [...needles].sort((a, b) => b.length - a.length)) text = text.replaceAll(needle, '[redacted]');
    return text;
  }

  /** Logs and transcripts mask every token this process has seen, until it exits. */
  #mask(id: string, record: SignInRecord): void {
    const values = [record.tokens?.accessToken, record.tokens?.refreshToken, ...Object.values(record.clients).map(client => client.clientSecret)];
    for (const value of values) {
      if (value === undefined) continue;
      const bytes = encoder.encode(value);
      this.core.secrets.masks.add(MASK_SCOPE + id, createHash('sha256').update(bytes).digest('hex'), MASK_NAME, bytes);
      bytes.fill(0);
    }
  }

  /**
   * Arms the background renewal of every server signed in before: at core
   * startup, and when the machine policy opens MCP connections again. The
   * sign-in file is read only when a server signs in.
   */
  resumeRenewals(): void {
    if (!this.host.list().some(server => server.oauth !== undefined)) return;
    for (const [id] of this.#records().all()) this.#schedule(id);
  }

  /**
   * The next background renewal of a connected server, about 5 minutes before
   * its token ends and at most once a minute. None for a server whose sign-in
   * cannot be renewed: no refresh token, no known end, lost, or gone.
   */
  #schedule(id: string): void {
    this.#unschedule(id, false);
    if (this.#closed || this.core.policy.values.mcp === false) return;
    const server = this.host.find(id);
    const record = server?.oauth !== undefined ? this.#record(server) : undefined;
    const expiresAt = record !== undefined && this.#renewable(record) ? record.tokens!.expiresAt : undefined;
    if (expiresAt === undefined) return this.#unschedule(id);
    const due = Math.max(expiresAt - RENEW_AHEAD_MS, (this.#renewedAt.get(id) ?? -Infinity) + RENEW_RETRY_MS);
    const delay = Math.min(Math.max(due - Date.now(), 0), MAX_TIMER_MS);
    this.#renewals.set(id, McpOAuth.timers.set(() => void this.#renewInBackground(id), delay));
  }

  /** `forget`: the sign-in ended, so the pace of its renewals goes with it. */
  #unschedule(id: string, forget = true): void {
    const handle = this.#renewals.get(id);
    if (handle !== undefined) McpOAuth.timers.clear(handle);
    this.#renewals.delete(id);
    if (forget) this.#renewedAt.delete(id);
  }

  #renewable(record: SignInRecord): boolean {
    const tokens = record.lost ? undefined : record.tokens;
    return tokens?.refreshToken !== undefined && tokens.expiresAt !== undefined
      && record.issuer !== undefined && Object.hasOwn(record.clients, record.issuer)
      && record.tokenEndpoint !== undefined && record.resource !== undefined;
  }

  async #renewInBackground(id: string): Promise<void> {
    this.#renewals.delete(id);
    const tokens = this.#live(id);
    // A renewal further away than one timer reaches is armed again.
    if (tokens?.expiresAt === undefined || tokens.expiresAt - RENEW_AHEAD_MS > Date.now()) return this.#schedule(id);
    this.#renewedAt.set(id, Date.now());
    try { await this.#renew(id, tokens.accessToken, false); }
    catch (error) { this.#errors.set(id, `Could not renew the sign-in: ${reasonOf(error)}`); }
    // Renewed or failed, the status changed; a lost sign-in said so itself.
    if (this.#live(id) !== undefined) this.host.changed(id, false);
    this.#schedule(id);
  }

  /** `final`: the core stops, so no renewal is armed again; otherwise the machine policy closed MCP connections. */
  close(final = true): void {
    if (final) this.#closed = true;
    for (const id of [...this.#pending.keys(), ...this.#starting.keys()]) this.#cancel(id);
    // A pause of the policy keeps the pace of the retries: turning MCP back on does not renew sooner.
    for (const id of [...this.#renewals.keys()]) this.#unschedule(id, final);
  }
}
