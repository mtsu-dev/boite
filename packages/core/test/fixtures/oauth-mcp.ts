/*
 * A local OAuth authorization server and MCP server in one, for the sign-in
 * tests: protected resource metadata, authorization server metadata at a path
 * issuer, registration, an authorize endpoint that plays the consenting user,
 * PKCE-checked token, rotating refresh, revocation, and an MCP endpoint that
 * answers only its own live tokens. No real account or service is involved.
 */
import { createHash, randomBytes } from 'node:crypto';

export interface OAuthFixtureOptions {
  /** `expires_in` of the tokens in the order they are issued; the last one repeats. */
  expiresIn?: number[];
  /** What a refresh answer leaves out: without `refresh_token` the old one stays valid, without `expires_in` the end is not told. */
  refreshOmits?: ('refresh_token' | 'expires_in')[];
  registration?: boolean;
  cimd?: boolean;
  /** Whether the metadata announce `iss` in the authorization response. */
  issParameter?: boolean;
  /** The authorization response names another issuer. */
  wrongIss?: boolean;
  authMethods?: string[];
  /** Clients registered ahead of time: id to secret, empty for a public client. */
  clients?: Record<string, string>;
  /**
   * Tools of the MCP endpoint beside its own: a result to answer, a raw
   * response, or undefined to fall through. `scope`: the token's.
   */
  tools?: (name: string, args: Record<string, unknown>, scope: string) => unknown;
}

interface Grant { client: string; scope: string; access: string; refresh: string; expiresAt: number }

export interface OAuthFixture {
  origin: string;
  mcpUrl: string;
  issuer: string;
  requests: string[];
  registrations: Record<string, unknown>[];
  tokenRequests: { grant: string; client: string | null; basic: boolean; resource: string | null }[];
  authorizeRequests: URLSearchParams[];
  /** The Authorization header of every MCP request. */
  mcpAuthorizations: (string | null)[];
  revoked: string[];
  /** Every token this server issued: none may appear outside the sign-in file. */
  issued: string[];
  current(): Grant | undefined;
  /** The access tokens issued so far stop working, as an expiry the client did not see coming. */
  expireAccess(): void;
  /** Every grant is withdrawn: a refresh answers invalid_grant. */
  revokeGrants(): void;
  /** The next `count` token requests answer 503 temporarily_unavailable. */
  failTokens(count: number): void;
  /** The next read of the protected resource metadata, and only that one, waits for `release`; `held` tells whether it came. */
  holdMetadata(): { held: () => boolean; release: () => void };
  /** Plays the user who consents: the address the browser is sent back to. */
  authorize(url: string): Promise<string>;
  stop(): Promise<void>;
}

const json = (body: unknown, status = 200, headers: Record<string, string> = {}) => Response.json(body, { status, headers });

export function startOAuthFixture(options: OAuthFixtureOptions = {}): OAuthFixture {
  const clients = new Map<string, { secret: string; redirect?: string }>(Object.entries(options.clients ?? {}).map(([id, secret]) => [id, { secret }]));
  const codes = new Map<string, { client: string; redirect: string; challenge: string; resource: string; scope: string }>();
  const grants: Grant[] = [];
  const expiries = options.expiresIn ?? [3600];
  let issuedCount = 0;
  let failing = 0;
  let metadataHold: { held: boolean; done: Promise<void> } | null = null;
  const state = {
    requests: [] as string[],
    registrations: [] as Record<string, unknown>[],
    tokenRequests: [] as OAuthFixture['tokenRequests'],
    authorizeRequests: [] as URLSearchParams[],
    mcpAuthorizations: [] as (string | null)[],
    revoked: [] as string[],
    issued: [] as string[],
  };
  const secret = () => randomBytes(18).toString('base64url');
  const issue = (client: string, scope: string): Grant => {
    const grant = { client, scope, access: `fixture-access-${secret()}`, refresh: `fixture-refresh-${secret()}`, expiresAt: 0 };
    const expiresIn = expiries[Math.min(issuedCount++, expiries.length - 1)]!;
    grant.expiresAt = Date.now() + expiresIn * 1000;
    grants.push(grant);
    state.issued.push(grant.access, grant.refresh);
    return grant;
  };
  const tokenAnswer = (grant: Grant) => json({ access_token: grant.access, token_type: 'Bearer', expires_in: Math.round((grant.expiresAt - Date.now()) / 1000), refresh_token: grant.refresh, scope: grant.scope });

  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch: async request => {
      const url = new URL(request.url);
      const origin = url.origin;
      const issuer = `${origin}/as`;
      const mcpUrl = `${origin}/mcp`;
      const resourceMetadata = `${origin}/.well-known/oauth-protected-resource/mcp`;
      state.requests.push(`${request.method} ${url.pathname}`);
      if (url.pathname === '/.well-known/oauth-protected-resource/mcp') {
        const gate = metadataHold;
        if (gate !== null) { metadataHold = null; gate.held = true; await gate.done; }
        return json({ resource: mcpUrl, authorization_servers: [issuer], scopes_supported: ['notes:read'] });
      }
      if (url.pathname === '/.well-known/oauth-authorization-server/as') {
        return json({
          issuer,
          authorization_endpoint: `${issuer}/authorize`,
          token_endpoint: `${issuer}/token`,
          ...(options.registration === false ? {} : { registration_endpoint: `${issuer}/register` }),
          revocation_endpoint: `${issuer}/revoke`,
          response_types_supported: ['code'],
          code_challenge_methods_supported: ['S256'],
          token_endpoint_auth_methods_supported: options.authMethods ?? ['none', 'client_secret_basic'],
          scopes_supported: ['notes:read', 'notes:write', 'offline_access'],
          authorization_response_iss_parameter_supported: options.issParameter ?? true,
          client_id_metadata_document_supported: options.cimd === true,
        });
      }
      if (url.pathname === '/as/register' && request.method === 'POST') {
        const body = await request.json() as Record<string, unknown>;
        state.registrations.push(body);
        const id = `dcr-client-${state.registrations.length}`;
        const redirect = (body.redirect_uris as string[])[0]!;
        const confidential = body.token_endpoint_auth_method !== 'none';
        clients.set(id, { secret: confidential ? `fixture-client-secret-${secret()}` : '', redirect });
        if (confidential) state.issued.push(clients.get(id)!.secret);
        return json({ client_id: id, ...(confidential ? { client_secret: clients.get(id)!.secret } : {}), token_endpoint_auth_method: body.token_endpoint_auth_method, redirect_uris: body.redirect_uris }, 201);
      }
      if (url.pathname === '/as/authorize') {
        const params = url.searchParams;
        state.authorizeRequests.push(params);
        const client = params.get('client_id') ?? '';
        const known = clients.get(client);
        const redirect = params.get('redirect_uri') ?? '';
        const cimd = options.cimd === true && client.startsWith('https://');
        if ((!known && !cimd) || (known?.redirect !== undefined && known.redirect !== redirect) || !/^http:\/\/127\.0\.0\.1:\d+\/callback$/.test(redirect)) return new Response('unknown client or redirect', { status: 400 });
        if (params.get('response_type') !== 'code' || params.get('code_challenge_method') !== 'S256' || !params.get('code_challenge') || !params.get('state') || params.get('resource') !== mcpUrl) {
          return new Response('bad authorization request', { status: 400 });
        }
        const code = `fixture-code-${secret()}`;
        codes.set(code, { client, redirect, challenge: params.get('code_challenge')!, resource: params.get('resource')!, scope: params.get('scope') ?? '' });
        const back = new URL(redirect);
        back.searchParams.set('code', code);
        back.searchParams.set('state', params.get('state')!);
        back.searchParams.set('iss', options.wrongIss ? `${origin}/elsewhere` : issuer);
        return new Response(null, { status: 302, headers: { location: back.href } });
      }
      if (url.pathname === '/as/token' && request.method === 'POST') {
        const form = new URLSearchParams(await request.text());
        const basic = request.headers.get('authorization')?.match(/^Basic (.+)$/)?.[1];
        const [basicId, basicSecret] = basic ? Buffer.from(basic, 'base64').toString().split(':').map(decodeURIComponent) : [];
        const client = basicId ?? form.get('client_id');
        const given = basicSecret ?? form.get('client_secret') ?? '';
        state.tokenRequests.push({ grant: form.get('grant_type') ?? '', client, basic: basic !== undefined, resource: form.get('resource') });
        if (failing > 0) { failing -= 1; return json({ error: 'temporarily_unavailable' }, 503); }
        const known = client === null ? undefined : clients.get(client);
        const cimd = options.cimd === true && client?.startsWith('https://');
        if ((!known && !cimd) || (known && known.secret !== given)) return json({ error: 'invalid_client' }, 401);
        if (form.get('resource') !== mcpUrl) return json({ error: 'invalid_target' }, 400);
        if (form.get('grant_type') === 'authorization_code') {
          const code = codes.get(form.get('code') ?? '');
          codes.delete(form.get('code') ?? '');
          const verifier = form.get('code_verifier') ?? '';
          if (!code || code.client !== client || code.redirect !== form.get('redirect_uri') || createHash('sha256').update(verifier).digest('base64url') !== code.challenge) {
            return json({ error: 'invalid_grant' }, 400);
          }
          return tokenAnswer(issue(client!, code.scope));
        }
        if (form.get('grant_type') === 'refresh_token') {
          const old = grants.find(grant => grant.refresh === form.get('refresh_token') && grant.client === client);
          if (!old) return json({ error: 'invalid_grant' }, 400);
          // Rotation: the old pair stops working, unless the answer names no new refresh token.
          grants.splice(grants.indexOf(old), 1);
          const next = issue(client!, old.scope);
          const omits = options.refreshOmits ?? [];
          if (omits.length === 0) return tokenAnswer(next);
          if (omits.includes('refresh_token')) next.refresh = old.refresh;
          const { refresh_token, expires_in, ...body } = await tokenAnswer(next).json() as Record<string, unknown>;
          return json({ ...body, ...(omits.includes('refresh_token') ? {} : { refresh_token }), ...(omits.includes('expires_in') ? {} : { expires_in }) });
        }
        return json({ error: 'unsupported_grant_type' }, 400);
      }
      if (url.pathname === '/as/revoke' && request.method === 'POST') {
        const token = new URLSearchParams(await request.text()).get('token') ?? '';
        state.revoked.push(token);
        const index = grants.findIndex(grant => grant.access === token || grant.refresh === token);
        if (index >= 0) grants.splice(index, 1);
        return new Response(null, { status: 200 });
      }
      if (url.pathname === '/mcp') {
        const authorization = request.headers.get('authorization');
        state.mcpAuthorizations.push(authorization);
        const token = authorization?.match(/^Bearer (.+)$/)?.[1];
        const grant = grants.find(entry => entry.access === token && entry.expiresAt > Date.now());
        if (!grant) {
          await request.body?.cancel();
          return new Response('sign in', { status: 401, headers: { 'www-authenticate': `Bearer resource_metadata="${resourceMetadata}", scope="notes:read"` } });
        }
        if (request.method !== 'POST') return new Response(null, { status: 405 });
        const message = await request.json() as { id?: number; method: string; params?: { name?: string; protocolVersion?: string; arguments?: Record<string, unknown> } };
        if (message.id === undefined) return new Response(null, { status: 202 });
        const answer = (result: unknown) => json({ jsonrpc: '2.0', id: message.id, result });
        if (message.method === 'tools/call' && options.tools !== undefined) {
          const out = await options.tools(message.params?.name ?? '', message.params?.arguments ?? {}, grant.scope);
          if (out instanceof Response) return out;
          if (out !== undefined) return answer(out);
        }
        if (message.method === 'initialize') return answer({ protocolVersion: message.params?.protocolVersion ?? '2025-11-25', capabilities: { tools: {} }, serverInfo: { name: 'oauth-fixture', version: '1' } });
        if (message.method === 'tools/list') return answer({ tools: [{ name: 'whoami', inputSchema: { type: 'object' }, annotations: { readOnlyHint: true } }, { name: 'write_note', inputSchema: { type: 'object' } }] });
        if (message.method === 'tools/call' && message.params?.name === 'whoami') return answer({ content: [{ type: 'text', text: `You called with ${authorization}` }] });
        if (message.method === 'tools/call' && message.params?.name === 'write_note') {
          if (!grant.scope.split(' ').includes('notes:write')) {
            return new Response('scope', { status: 403, headers: { 'www-authenticate': `Bearer error="insufficient_scope", scope="notes:write", resource_metadata="${resourceMetadata}"` } });
          }
          return answer({ content: [{ type: 'text', text: 'written' }] });
        }
        return json({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'Method not found' } });
      }
      return new Response('not found', { status: 404 });
    },
  });
  const origin = server.url.origin;
  return {
    ...state,
    origin,
    mcpUrl: `${origin}/mcp`,
    issuer: `${origin}/as`,
    current: () => grants.at(-1),
    expireAccess: () => { for (const grant of grants) grant.expiresAt = 0; },
    revokeGrants: () => { grants.splice(0); },
    failTokens: count => { failing = count; },
    holdMetadata: () => {
      const { promise, resolve } = Promise.withResolvers<void>();
      const gate = { held: false, done: promise };
      metadataHold = gate;
      return { held: () => gate.held, release: () => { if (metadataHold === gate) metadataHold = null; resolve(); } };
    },
    authorize: async url => {
      const response = await fetch(url, { redirect: 'manual' });
      if (response.status !== 302) throw new Error(`authorize answered ${response.status}: ${await response.text()}`);
      return response.headers.get('location')!;
    },
    stop: () => server.stop(true),
  };
}
