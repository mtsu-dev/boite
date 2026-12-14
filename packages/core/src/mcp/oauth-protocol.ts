/*
 * The requests of an MCP server's OAuth sign-in, as the 2026-07-28
 * authorization spec asks of a client: the server's protected resource
 * metadata (RFC 9728), its authorization server's metadata (RFC 8414) with an
 * exact issuer check, PKCE with S256, the resource indicator (RFC 8707), the
 * `iss` response parameter (RFC 9207), client registration (RFC 7591), and the
 * token, refresh and revocation requests. No state here: `oauth.ts` keeps it.
 * Loaded on the first sign-in or renewal, never at core startup.
 */
import { createHash, randomBytes } from 'node:crypto';
import { mcpHttpAllowsSecretHeaders } from '@boite/contracts';

const TIMEOUT_MS = 15_000;
const REVOKE_TIMEOUT_MS = 5_000;
/** Metadata, registrations and token answers are small; a server that sends more is not one. */
const BODY_MAX = 256 * 1024;
const TOKEN_MAX = 16 * 1024;
/** The version the discovery request names; the server answers it 401 before reading it. */
const PROBE_PROTOCOL = '2025-11-25';

export type AuthMethod = 'none' | 'client_secret_basic' | 'client_secret_post';
export type ClientSource = 'preset' | 'user' | 'cimd' | 'dcr';

/** A client of one authorization server. */
export interface OAuthClient {
  clientId: string;
  clientSecret?: string;
  authMethod: AuthMethod;
  source: ClientSource;
  /** The redirect address a registration named. */
  redirectUri?: string;
}

export interface OAuthTokens { accessToken: string; refreshToken?: string; expiresAt?: number; scope?: string }

export interface AuthServer {
  issuer: string;
  authorizationEndpoint: string;
  tokenEndpoint: string;
  registrationEndpoint?: string;
  revocationEndpoint?: string;
  authMethods?: string[];
  scopes?: string[];
  /** Client ID metadata documents: an HTTPS URL serves as the client ID. */
  cimd: boolean;
  /** The server always sends `iss` back with the code. */
  issParameter: boolean;
}

export interface Discovery {
  /** What the tokens are for, the `resource` of every authorization and token request. */
  resource: string;
  authServer: AuthServer;
  /** The scope the server asked for, else the ones it lists. */
  scope?: string;
}

/** A sign-in failure whose message names no secret and quotes no server text but an error code. */
export class OAuthError extends Error {
  constructor(message: string, readonly code?: string) { super(message); }
}

export interface Challenge { resourceMetadata?: string; scope?: string; error?: string }

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** An error code as an OAuth server sends it, or nothing: never free text from the server. */
function codeOf(value: unknown): string | undefined {
  return typeof value === 'string' && /^[\w.-]{1,64}$/.test(value) ? value : undefined;
}

/** The parameters of the `Bearer` challenge of a `WWW-Authenticate` header. */
export function bearerChallenge(header: string | null): Challenge | null {
  if (header === null) return null;
  const scheme = /(?:^|,)\s*Bearer(?=\s|,|$)/i.exec(header);
  if (scheme === null) return null;
  const params: Record<string, string> = {};
  const pattern = /\s*,?\s*([A-Za-z0-9_.-]+)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s,"]+))/y;
  pattern.lastIndex = scheme.index + scheme[0].length;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(header)) !== null) {
    params[match[1]!.toLowerCase()] ??= match[2] !== undefined ? match[2].replace(/\\(.)/g, '$1') : match[3]!;
  }
  return {
    ...(params.resource_metadata ? { resourceMetadata: params.resource_metadata } : {}),
    ...(params.scope ? { scope: params.scope } : {}),
    ...(params.error ? { error: params.error } : {}),
  };
}

/** Every endpoint of a sign-in is HTTPS; loopback HTTP is for local servers and tests. */
export function secureUrl(value: unknown, what: string): URL {
  let url: URL | null = null;
  try { url = typeof value === 'string' ? new URL(value) : null; } catch { url = null; }
  if (url === null || url.hash || url.username || url.password || !mcpHttpAllowsSecretHeaders(url.href)) {
    throw new OAuthError(`The ${what} must be an HTTPS address`);
  }
  return url;
}

function deadline(signal: AbortSignal, ms = TIMEOUT_MS): AbortSignal {
  return AbortSignal.any([signal, AbortSignal.timeout(ms)]);
}

async function boundedText(response: Response): Promise<string> {
  if (response.body === null) return '';
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let text = '';
  let bytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) return text + decoder.decode();
      bytes += value.byteLength;
      if (bytes > BODY_MAX) throw new OAuthError('The authorization server sent an oversized answer');
      text += decoder.decode(value, { stream: true });
    }
  } finally { await reader.cancel().catch(() => undefined); }
}

async function readJson(response: Response): Promise<Record<string, unknown> | null> {
  try {
    const value: unknown = JSON.parse(await boundedText(response));
    return isRecord(value) ? value : null;
  } catch (error) {
    if (error instanceof OAuthError) throw error;
    return null;
  }
}

/** A metadata document, or null when the address has none. */
async function metadata(url: URL, signal: AbortSignal): Promise<Record<string, unknown> | null> {
  let response: Response;
  try {
    response = await fetch(url, { headers: { accept: 'application/json', 'mcp-protocol-version': PROBE_PROTOCOL }, signal: deadline(signal) });
  } catch (error) {
    signal.throwIfAborted();
    throw new OAuthError(`Could not reach ${url.host}`, error instanceof Error ? error.name : undefined);
  }
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    return null;
  }
  return readJson(response);
}

function strings(value: unknown): string[] | undefined {
  return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : undefined;
}

/** `/.well-known/<suffix>` with the URL's path after it, else at the root. */
function wellKnown(url: URL, suffix: string): URL[] {
  const path = url.pathname.replace(/\/+$/, '');
  const root = new URL(`/.well-known/${suffix}`, url.origin);
  return path ? [new URL(`/.well-known/${suffix}${path}`, url.origin), root] : [root];
}

/** The resource's URL without a trailing slash at the root, as RFC 8707 prefers it. */
export function canonicalResource(url: URL): string {
  const copy = new URL(url.href);
  copy.hash = '';
  return copy.pathname === '/' && !copy.search ? copy.origin : copy.href;
}

/**
 * The server's challenge: an MCP request without a token, which a server that
 * signs in answers 401. A server that answers anything else still gets its
 * well-known documents read.
 */
async function challengeOf(target: URL, signal: AbortSignal): Promise<Challenge | null> {
  let response: Response;
  try {
    response = await fetch(target, {
      method: 'POST',
      redirect: 'error',
      signal: deadline(signal),
      headers: {
        accept: 'application/json, text/event-stream',
        'content-type': 'application/json',
        'mcp-protocol-version': PROBE_PROTOCOL,
        'mcp-method': 'initialize',
      },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: PROBE_PROTOCOL, capabilities: {}, clientInfo: { name: 'Boite', version: '1' } } }),
    });
  } catch (error) {
    signal.throwIfAborted();
    throw new OAuthError(`Could not reach the MCP server at ${target.host}`, error instanceof Error ? error.name : undefined);
  }
  await response.body?.cancel().catch(() => undefined);
  // A server that opened a session for a client without a token gets it closed.
  const session = response.headers.get('mcp-session-id');
  if (session !== null) {
    void fetch(target, { method: 'DELETE', redirect: 'error', headers: { 'mcp-session-id': session }, signal: AbortSignal.timeout(1000) })
      .then(answer => answer.body?.cancel()).catch(() => undefined);
  }
  return response.status === 401 ? bearerChallenge(response.headers.get('www-authenticate')) : null;
}

interface ResourceMetadata { resource: string; authorizationServers: string[]; scopes?: string[] }

/** The protected resource metadata the challenge names, else the one at the well-known addresses. */
async function resourceMetadata(target: URL, announced: string | undefined, signal: AbortSignal): Promise<ResourceMetadata | null> {
  const candidates = [...(announced !== undefined ? [secureUrl(announced, 'resource metadata address')] : []), ...wellKnown(target, 'oauth-protected-resource')];
  for (const url of candidates) {
    const document = await metadata(url, signal);
    if (document === null) continue;
    const resource = secureUrl(document.resource, 'protected resource');
    // The document describes this server: same origin, and the server's path under the resource's.
    const base = resource.pathname.replace(/\/+$/, '');
    if (resource.origin !== target.origin || !(target.pathname === base || target.pathname.startsWith(`${base}/`) || base === '')) {
      throw new OAuthError(`The server's metadata describe ${resource.href}, not ${target.href}`);
    }
    const servers = strings(document.authorization_servers) ?? [];
    if (servers.length === 0) throw new OAuthError('The server\'s metadata name no authorization server');
    for (const server of servers) secureUrl(server, 'authorization server');
    return { resource: document.resource as string, authorizationServers: servers, ...(strings(document.scopes_supported)?.length ? { scopes: strings(document.scopes_supported)! } : {}) };
  }
  return null;
}

/**
 * Two names of one issuer with no path: `https://accounts.google.com/` and
 * `https://accounts.google.com` are the same URL. A path issuer matches only exactly.
 */
function sameOriginIssuer(a: string, b: string): boolean {
  let left: URL;
  let right: URL;
  try { left = new URL(a); right = new URL(b); } catch { return false; }
  return left.pathname === '/' && right.pathname === '/' && !left.search && !right.search && left.href === right.href;
}

/**
 * The authorization server's metadata, from the addresses the spec lists in
 * its order. `legacy`: the server named no authorization server, its own
 * origin serves as one, and a trailing slash on the issuer is tolerated.
 */
async function authServerMetadata(issuer: string, legacy: boolean, signal: AbortSignal): Promise<AuthServer> {
  const url = secureUrl(issuer, 'authorization server');
  const path = url.pathname.replace(/\/+$/, '');
  const candidates = path
    ? [`/.well-known/oauth-authorization-server${path}`, `/.well-known/openid-configuration${path}`, `${path}/.well-known/openid-configuration`]
    : ['/.well-known/oauth-authorization-server', '/.well-known/openid-configuration'];
  for (const candidate of candidates) {
    const document = await metadata(new URL(candidate, url.origin), signal);
    if (document === null) continue;
    const named = document.issuer;
    if (typeof named !== 'string' || !(named === issuer || sameOriginIssuer(named, issuer) || (legacy && named.replace(/\/$/, '') === issuer))) {
      throw new OAuthError(`The authorization server's metadata name another issuer than ${issuer}`);
    }
    const methods = strings(document.code_challenge_methods_supported);
    if (!methods?.includes('S256')) throw new OAuthError(`${url.host} does not offer PKCE with S256, which an MCP sign-in requires`);
    const optional = (key: string, what: string) => document[key] === undefined ? undefined : secureUrl(document[key], what).href;
    const registrationEndpoint = optional('registration_endpoint', 'registration endpoint');
    const revocationEndpoint = optional('revocation_endpoint', 'revocation endpoint');
    const authMethods = strings(document.token_endpoint_auth_methods_supported);
    const scopes = strings(document.scopes_supported);
    return {
      // The name the server gives itself, which its `iss` response parameter carries.
      issuer: named,
      authorizationEndpoint: secureUrl(document.authorization_endpoint, 'authorization endpoint').href,
      tokenEndpoint: secureUrl(document.token_endpoint, 'token endpoint').href,
      ...(registrationEndpoint ? { registrationEndpoint } : {}),
      ...(revocationEndpoint ? { revocationEndpoint } : {}),
      ...(authMethods ? { authMethods } : {}),
      ...(scopes ? { scopes } : {}),
      cimd: document.client_id_metadata_document_supported === true,
      issParameter: document.authorization_response_iss_parameter_supported === true,
    };
  }
  throw new OAuthError(`${url.host} publishes no authorization server metadata`);
}

/** The server's resource, its authorization server and the scope to ask for. */
export async function discover(mcpUrl: string, signal: AbortSignal): Promise<Discovery> {
  const target = secureUrl(mcpUrl, 'MCP server');
  const challenge = await challengeOf(target, signal);
  const described = await resourceMetadata(target, challenge?.resourceMetadata, signal);
  // A server of the 2025-03-26 spec publishes no resource metadata: its origin is its authorization server.
  const issuer = described?.authorizationServers[0] ?? target.origin;
  const authServer = await authServerMetadata(issuer, described === null, signal);
  const scope = challenge?.scope ?? described?.scopes?.join(' ');
  return { resource: described?.resource ?? canonicalResource(target), authServer, ...(scope ? { scope } : {}) };
}

export function pkce(): { verifier: string; challenge: string } {
  const verifier = randomBytes(32).toString('base64url');
  return { verifier, challenge: createHash('sha256').update(verifier).digest('base64url') };
}

export function randomState(): string { return randomBytes(24).toString('base64url'); }

export function authorizationUrl(server: AuthServer, request: { clientId: string; redirectUri: string; challenge: string; state: string; resource: string; scope?: string }): string {
  const url = new URL(server.authorizationEndpoint);
  url.searchParams.set('response_type', 'code');
  url.searchParams.set('client_id', request.clientId);
  url.searchParams.set('redirect_uri', request.redirectUri);
  url.searchParams.set('code_challenge', request.challenge);
  url.searchParams.set('code_challenge_method', 'S256');
  url.searchParams.set('state', request.state);
  if (request.scope) url.searchParams.set('scope', request.scope);
  url.searchParams.set('resource', request.resource);
  // Google gives a refresh token only for offline access, asked of each consent: its access tokens last an hour.
  if (server.issuer === GOOGLE_ISSUER) {
    url.searchParams.set('access_type', 'offline');
    url.searchParams.set('prompt', 'consent');
  }
  return url.href;
}

/** Google's authorization server, which grants a refresh token only to an offline request. */
export const GOOGLE_ISSUER = 'https://accounts.google.com';

/** The method a registration asks for: none when the server takes it, as a public client should. */
export function preferredAuthMethod(server: AuthServer, hasSecret: boolean): AuthMethod | null {
  const supported = server.authMethods;
  // RFC 8414: a server that lists none takes client_secret_basic.
  if (!hasSecret) return supported === undefined || supported.includes('none') ? 'none' : null;
  if (supported === undefined || supported.includes('client_secret_basic')) return 'client_secret_basic';
  return supported.includes('client_secret_post') ? 'client_secret_post' : null;
}

/** Dynamic client registration (RFC 7591) for one loopback redirect address. */
export async function register(server: AuthServer, redirectUri: string, signal: AbortSignal): Promise<OAuthClient> {
  if (server.registrationEndpoint === undefined) throw new OAuthError('The authorization server takes no registration');
  const method = preferredAuthMethod(server, false) ?? preferredAuthMethod(server, true);
  if (method === null) throw new OAuthError('The authorization server offers no client authentication Boite supports');
  let response: Response;
  try {
    response = await fetch(server.registrationEndpoint, {
      method: 'POST',
      redirect: 'error',
      signal: deadline(signal),
      headers: { 'content-type': 'application/json', accept: 'application/json' },
      body: JSON.stringify({
        client_name: 'Boite',
        redirect_uris: [redirectUri],
        grant_types: ['authorization_code', 'refresh_token'],
        response_types: ['code'],
        token_endpoint_auth_method: method,
        application_type: 'native',
      }),
    });
  } catch (error) {
    signal.throwIfAborted();
    throw new OAuthError('Could not reach the registration endpoint', error instanceof Error ? error.name : undefined);
  }
  const document = await readJson(response);
  if (!response.ok || document === null) {
    const code = codeOf(document?.error);
    throw new OAuthError(`The authorization server refused Boite's registration${code ? ` (${code})` : ` (HTTP ${response.status})`}`, code);
  }
  const clientId = document.client_id;
  if (typeof clientId !== 'string' || clientId.length === 0 || clientId.length > 2048) throw new OAuthError('The registration returned no client ID');
  const secret = typeof document.client_secret === 'string' && document.client_secret.length > 0 && document.client_secret.length <= 2048 ? document.client_secret : undefined;
  const answered = document.token_endpoint_auth_method;
  const authMethod: AuthMethod = answered === 'none' || answered === 'client_secret_basic' || answered === 'client_secret_post' ? answered : method;
  if (authMethod !== 'none' && secret === undefined) throw new OAuthError('The registration returned no client secret for a confidential client');
  return { clientId, ...(secret !== undefined ? { clientSecret: secret } : {}), authMethod, source: 'dcr', redirectUri };
}

function authenticate(client: OAuthClient, body: URLSearchParams, headers: Headers): void {
  if (client.authMethod === 'client_secret_basic' && client.clientSecret !== undefined) {
    const user = encodeURIComponent(client.clientId);
    const password = encodeURIComponent(client.clientSecret);
    headers.set('authorization', `Basic ${Buffer.from(`${user}:${password}`).toString('base64')}`);
    return;
  }
  body.set('client_id', client.clientId);
  if (client.authMethod === 'client_secret_post' && client.clientSecret !== undefined) body.set('client_secret', client.clientSecret);
}

async function tokenRequest(endpoint: string, client: OAuthClient, params: Record<string, string>, signal: AbortSignal): Promise<OAuthTokens> {
  const body = new URLSearchParams(params);
  const headers = new Headers({ 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json' });
  authenticate(client, body, headers);
  let response: Response;
  try {
    response = await fetch(secureUrl(endpoint, 'token endpoint'), { method: 'POST', redirect: 'error', headers, body, signal: deadline(signal) });
  } catch (error) {
    if (error instanceof OAuthError) throw error;
    signal.throwIfAborted();
    throw new OAuthError('Could not reach the token endpoint', error instanceof Error ? error.name : undefined);
  }
  const document = await readJson(response);
  if (!response.ok || document === null) {
    const code = codeOf(document?.error);
    throw new OAuthError(`The authorization server refused the token request${code ? ` (${code})` : ` (HTTP ${response.status})`}`, code);
  }
  const access = document.access_token;
  if (typeof access !== 'string' || access.length === 0 || access.length > TOKEN_MAX || /[^\x21-\x7e]/.test(access)) throw new OAuthError('The authorization server returned no usable access token');
  if (document.token_type !== undefined && (typeof document.token_type !== 'string' || document.token_type.toLowerCase() !== 'bearer')) {
    throw new OAuthError('The authorization server returned a token type other than Bearer');
  }
  const refresh = document.refresh_token;
  const expiresIn = document.expires_in;
  return {
    accessToken: access,
    ...(typeof refresh === 'string' && refresh.length > 0 && refresh.length <= TOKEN_MAX ? { refreshToken: refresh } : {}),
    ...(typeof expiresIn === 'number' && Number.isFinite(expiresIn) && expiresIn > 0 ? { expiresAt: Date.now() + expiresIn * 1000 } : {}),
    ...(typeof document.scope === 'string' && document.scope.length <= 4096 ? { scope: document.scope } : {}),
  };
}

/** `resource` (RFC 8707) is left out for a provider that names its APIs by scope alone, as Google does (agents/mail/google.ts). */
export function exchangeCode(endpoint: string, client: OAuthClient, request: { code: string; redirectUri: string; verifier: string; resource?: string }, signal: AbortSignal): Promise<OAuthTokens> {
  return tokenRequest(endpoint, client, {
    grant_type: 'authorization_code',
    code: request.code,
    redirect_uri: request.redirectUri,
    code_verifier: request.verifier,
    ...(request.resource === undefined ? {} : { resource: request.resource }),
  }, signal);
}

export function refresh(endpoint: string, client: OAuthClient, refreshToken: string, resource: string | undefined, signal: AbortSignal): Promise<OAuthTokens> {
  return tokenRequest(endpoint, client, { grant_type: 'refresh_token', refresh_token: refreshToken, ...(resource === undefined ? {} : { resource }) }, signal);
}

/** RFC 7009, best effort: a server that refuses or does not answer leaves the token to expire. */
export async function revoke(endpoint: string, client: OAuthClient, token: string, hint: 'access_token' | 'refresh_token'): Promise<void> {
  const body = new URLSearchParams({ token, token_type_hint: hint });
  const headers = new Headers({ 'content-type': 'application/x-www-form-urlencoded' });
  authenticate(client, body, headers);
  try {
    const response = await fetch(secureUrl(endpoint, 'revocation endpoint'), { method: 'POST', redirect: 'error', headers, body, signal: AbortSignal.timeout(REVOKE_TIMEOUT_MS) });
    await response.body?.cancel().catch(() => undefined);
  } catch { /* the token still expires on its own */ }
}

/**
 * The code of the address the sign-in page came back to. `iss` (RFC 9207):
 * compared whenever present, required when the server said it sends it. A
 * mismatch quotes nothing of what came back.
 */
export function callbackCode(url: URL, expected: { state: string; issuer: string; issParameter: boolean }): string {
  if (url.searchParams.get('state') !== expected.state) throw new OAuthError('The sign-in page came back for another sign-in', 'state');
  const iss = url.searchParams.get('iss');
  if (iss !== null ? iss !== expected.issuer : expected.issParameter) throw new OAuthError('The sign-in page came back from another authorization server', 'iss');
  const error = url.searchParams.get('error');
  if (error !== null) {
    const code = codeOf(error);
    throw new OAuthError(`The sign-in did not complete${code ? ` (${code})` : ''}`, code ?? 'error');
  }
  const code = url.searchParams.get('code');
  if (code === null || code.length === 0 || code.length > TOKEN_MAX) throw new OAuthError('The sign-in page came back without a code');
  return code;
}
