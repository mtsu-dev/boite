import { afterEach, beforeEach, expect, setSystemTime, test } from 'bun:test';
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { RpcErrorCode, type McpAuthStatus } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { mcpFetch, McpSignInNeeded } from '../src/mcp/http.ts';
import { McpOAuth } from '../src/mcp/oauth.ts';
import { startOAuthFixture, type OAuthFixture, type OAuthFixtureOptions } from './fixtures/oauth-mcp.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { rejection } from './settle.ts';

type Client = Awaited<ReturnType<TestCore['connect']>>;
const signsIn = (url: string, extra: Record<string, unknown> = {}) => ({ name: 'Notes', transport: 'http' as const, url, enabled: true, scope: 'global' as const, projectIds: [], oauth: {}, ...extra });
const req = (id: number, method: string, params?: unknown) => ({ jsonrpc: '2.0', id, method, params });

let harness: TestCore;
const fixtures: OAuthFixture[] = [];
const realTimers = McpOAuth.timers;
const realFetch = globalThis.fetch;
beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => {
  await harness.stop();
  for (const fixture of fixtures.splice(0)) await fixture.stop();
  McpOAuth.timers = realTimers;
  globalThis.fetch = realFetch;
  setSystemTime();
});

const MINUTE = 60_000;

/**
 * A simulated clock for background renewals: Date.now() stands still until
 * `advance` moves it and runs the renewal timers that came due. `delays`: how
 * far away each armed renewal is.
 */
function renewalClock() {
  const timers = new Map<number, { at: number; run: () => void }>();
  let now = Date.now();
  let ids = 0;
  setSystemTime(new Date(now));
  McpOAuth.timers = {
    set: (run, ms) => { timers.set(++ids, { at: now + ms, run }); return ids; },
    clear: handle => { timers.delete(handle as number); },
  };
  return {
    delays: () => [...timers.values()].map(timer => timer.at - now),
    advance(ms: number): void {
      now += ms;
      setSystemTime(new Date(now));
      for (const [id, timer] of [...timers].filter(([, timer]) => timer.at <= now)) {
        timers.delete(id);
        timer.run();
      }
    },
  };
}

/** Holds the answer to the next refresh_token request until `release`. */
function holdRefresh(upstream: OAuthFixture) {
  const entered = Promise.withResolvers<void>();
  const released = Promise.withResolvers<void>();
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const response = await realFetch(input, init);
    if (String(input) === `${upstream.issuer}/token` && String(init?.body).includes('grant_type=refresh_token')) {
      globalThis.fetch = realFetch;
      entered.resolve();
      await released.promise;
    }
    return response;
  }) as typeof fetch;
  return { entered: entered.promise, release: () => released.resolve() };
}

/** The next `mcp.changed` event. */
function changed(): Promise<void> {
  return new Promise(resolve => {
    const off = harness.core.bus.onAny(name => { if (name === 'mcp.changed') { off(); resolve(); } });
  });
}

function fixture(options?: OAuthFixtureOptions): OAuthFixture {
  const started = startOAuthFixture(options);
  fixtures.push(started);
  return started;
}

/** The owner's sign-in, the browser played by the test: the page comes back to the core's loopback address. */
async function signIn(client: Client, id: string, server: OAuthFixture): Promise<McpAuthStatus> {
  const pending = await client.call('mcp.oauth.start', { id });
  expect(pending.state).toBe('pending');
  const page = await fetch(await server.authorize(pending.url!));
  expect(page.status).toBe(200);
  expect(await page.text()).toContain('Boite is connected');
  return client.call('mcp.oauth.status', { id });
}

/** What an agent's client reaches: the core's proxy for the thread's managed servers. */
function agentProxy(threadId: string, name = 'boite-managed-notes') {
  const registration = harness.core.lazyMcp.register(threadId as never, harness.dataDir, process.env, new Map(), harness.core.mcp.resolve(null));
  const entry = registration.entries[name];
  return {
    entry,
    post: (message: unknown, headers: Record<string, string> = {}) => fetch(entry!.url, {
      method: 'POST',
      headers: { authorization: registration.authorization, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...headers },
      body: JSON.stringify(message),
    }),
  };
}

/** Every file the core wrote but the sign-in file: logs, journal and its WAL, settings. */
function filesOutsideSignIns(dir: string): string[] {
  return readdirSync(dir, { recursive: true, withFileTypes: true }).flatMap(entry => {
    if (!entry.isFile() || entry.name === 'mcp-oauth.json') return [];
    const path = join(entry.parentPath, entry.name);
    return statSync(path).size > 50_000_000 ? [] : [readFileSync(path).toString('latin1')];
  });
}

function leaks(texts: string[], secrets: string[]): string[] {
  return secrets.filter(secret => texts.some(text => text.includes(secret)));
}

/** The RPC error a call was refused with. */
async function failure(call: Promise<unknown>): Promise<{ code?: number; message?: string; data?: { field?: string } }> {
  const { reason } = await rejection(call);
  return (reason as { rpc?: { code?: number; message?: string; data?: { field?: string } } }).rpc ?? { message: String(reason) };
}

const signInFile = () => JSON.parse(readFileSync(join(harness.dataDir, 'mcp-oauth.json'), 'utf8')) as Record<string, { tokens?: { accessToken: string; refreshToken?: string }; lost?: boolean }>;

test('a server signs in end to end: discovery, registration, PKCE, a token the proxy adds and nobody sees, renewal, invalid_grant and a revoking sign-out', async () => {
  const upstream = fixture({ expiresIn: [30, 3600] });
  const client = await harness.connect();
  const answers: unknown[] = [];
  const kept = <T>(value: T): T => { answers.push(value); return value; };
  let changes = 0;
  const stop = client.on('mcp.changed', () => { changes += 1; });

  const server = kept(await client.call('mcp.save', signsIn(upstream.mcpUrl)));
  expect(server.oauth).toEqual({});
  expect(kept(await client.call('mcp.oauth.status', { id: server.id }))).toEqual({ id: server.id, state: 'disconnected' });
  expect(harness.core.mcp.resolve(null).size).toBe(0);

  const pending = kept(await client.call('mcp.oauth.start', { id: server.id }));
  expect(pending).toMatchObject({ id: server.id, state: 'pending', redirectUri: expect.stringMatching(/^http:\/\/127\.0\.0\.1:\d+\/callback$/) });
  // Discovery: the 401 challenge, its resource metadata, the path issuer's metadata, then a registration.
  expect(upstream.requests).toEqual(['POST /mcp', 'GET /.well-known/oauth-protected-resource/mcp', 'GET /.well-known/oauth-authorization-server/as', 'POST /as/register']);
  expect(upstream.registrations[0]).toMatchObject({ client_name: 'Boite', application_type: 'native', token_endpoint_auth_method: 'none', redirect_uris: [pending.redirectUri], grant_types: ['authorization_code', 'refresh_token'] });
  const page = new URL(pending.url!);
  expect(page.origin + page.pathname).toBe(`${upstream.issuer}/authorize`);
  expect(Object.fromEntries(page.searchParams)).toMatchObject({
    response_type: 'code', client_id: 'dcr-client-1', redirect_uri: pending.redirectUri, code_challenge_method: 'S256',
    resource: upstream.mcpUrl, scope: 'notes:read offline_access', state: expect.stringMatching(/^[\w-]{32}$/), code_challenge: expect.stringMatching(/^[\w-]{43}$/),
  });

  const location = await upstream.authorize(pending.url!);
  const landed = await fetch(location);
  expect(landed.status).toBe(200);
  expect(await landed.text()).toContain('Boite is connected');
  expect(kept(await client.call('mcp.oauth.status', { id: server.id }))).toMatchObject({ state: 'connected', expiresAt: expect.any(Number) });
  expect(upstream.tokenRequests).toEqual([{ grant: 'authorization_code', client: 'dcr-client-1', basic: false, resource: upstream.mcpUrl }]);
  // The loopback address closed with the sign-in.
  expect(await fetch(location).then(() => 'open', () => 'closed')).toBe('closed');
  if (process.platform !== 'win32') expect(statSync(join(harness.dataDir, 'mcp-oauth.json')).mode & 0o777).toBe(0o600);

  // A thread gets the server once it is connected; the agent's requests carry its own token, the proxy adds the server's.
  const { threadId } = await echoThread(harness, client);
  const agent = agentProxy(threadId);
  expect(agent.entry?.headers).toEqual({ Authorization: 'Bearer ${BOITE_AGENT_TOKEN}' });
  expect((await agent.post(req(1, 'initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'agent', version: '1' } }))).status).toBe(200);
  // The first token ended within a minute: it was renewed before it was sent, and its refresh token rotated.
  expect(upstream.tokenRequests.map(entry => entry.grant)).toEqual(['authorization_code', 'refresh_token']);
  expect(upstream.mcpAuthorizations.at(-1)).toBe(`Bearer ${upstream.current()!.access}`);
  expect(signInFile()[server.id]!.tokens!.refreshToken).toBe(upstream.current()!.refresh);

  const echoed = await (await agent.post(req(2, 'tools/call', { name: 'whoami', arguments: {} }))).text();
  expect(echoed).toContain('You called with Bearer [redacted]');
  expect(leaks([echoed], upstream.issued)).toEqual([]);

  // A token the server stopped taking: one renewal, the same request again.
  upstream.expireAccess();
  const stale = upstream.current()!.access;
  const retried = await agent.post(req(3, 'tools/call', { name: 'whoami', arguments: {} }));
  expect(retried.status).toBe(200);
  await retried.text();
  expect(upstream.mcpAuthorizations.slice(-2)).toEqual([`Bearer ${stale}`, `Bearer ${upstream.current()!.access}`]);
  expect(upstream.tokenRequests.map(entry => entry.grant)).toEqual(['authorization_code', 'refresh_token', 'refresh_token']);

  // Nothing the core keeps or answers holds a token: logs mask one written on purpose.
  harness.core.log('warn', `a token in a log line: ${upstream.current()!.access}`);
  await harness.core.logs.flush();
  expect(leaks(filesOutsideSignIns(harness.dataDir), upstream.issued)).toEqual([]);
  expect(leaks([JSON.stringify(answers)], upstream.issued)).toEqual([]);

  // The grant withdrawn: invalid_grant ends the connection, and the agent gets no 401 to start a sign-in of its own.
  upstream.revokeGrants();
  const lost = await agent.post(req(4, 'tools/call', { name: 'whoami', arguments: {} }));
  expect(lost.status).toBe(503);
  expect(await lost.text()).toContain('sign in again in Boite');
  expect(kept(await client.call('mcp.oauth.status', { id: server.id }))).toEqual({ id: server.id, state: 'reconnect' });
  expect(signInFile()[server.id]).toMatchObject({ lost: true });
  expect(signInFile()[server.id]!.tokens).toBeUndefined();
  expect(harness.core.mcp.resolve(null).size).toBe(0);
  expect(changes).toBeGreaterThan(0);

  // Signing in again reuses the registration made for the same loopback address.
  expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });
  expect(upstream.registrations).toHaveLength(1);

  // Signing out revokes both tokens and forgets them.
  const last = upstream.current()!;
  expect(kept(await client.call('mcp.oauth.disconnect', { id: server.id }))).toEqual({ id: server.id, state: 'disconnected' });
  expect(upstream.revoked).toEqual(expect.arrayContaining([last.access, last.refresh]));
  expect(signInFile()[server.id]!.tokens).toBeUndefined();
  expect(harness.core.mcp.resolve(null).size).toBe(0);
  expect(leaks([JSON.stringify(answers)], upstream.issued)).toEqual([]);
  stop();
});

test('testing a server that is not signed in says it needs a sign-in, without reaching it', async () => {
  const upstream = fixture();
  const client = await harness.connect();
  const server = await client.call('mcp.save', signsIn(upstream.mcpUrl));
  const result = await client.call('mcp.test', { id: server.id });
  expect(result).toMatchObject({ ok: false, failure: 'signIn', tools: [] });
  expect(upstream.requests).toEqual([]);
});

test('the page must come back with the sign-in\'s state and issuer; a pasted address completes it from another device', async () => {
  const client = await harness.connect();
  const forged = fixture({ wrongIss: true });
  const first = await client.call('mcp.save', signsIn(forged.mcpUrl));
  const pending = await client.call('mcp.oauth.start', { id: first.id });
  const location = new URL(await forged.authorize(pending.url!));
  const other = new URL(location);
  other.searchParams.set('state', 'another-sign-in');
  expect(await failure(client.call('mcp.oauth.complete', { id: first.id, callback: other.href }))).toMatchObject({ code: RpcErrorCode.InvalidParams, data: { field: 'callback' } });
  expect(await failure(client.call('mcp.oauth.complete', { id: first.id, callback: 'https://evil.example/callback' + location.search }))).toMatchObject({ data: { field: 'callback' } });
  expect((await client.call('mcp.oauth.status', { id: first.id })).state).toBe('pending');
  const refused = await client.call('mcp.oauth.complete', { id: first.id, callback: location.href });
  expect(refused).toEqual({ id: first.id, state: 'disconnected', error: 'The sign-in page came back from another authorization server' });
  expect(forged.tokenRequests).toEqual([]);

  const upstream = fixture();
  const second = await client.call('mcp.save', signsIn(upstream.mcpUrl, { name: 'Pasted' }));
  const started = await client.call('mcp.oauth.start', { id: second.id });
  const back = await upstream.authorize(started.url!);
  expect(await client.call('mcp.oauth.complete', { id: second.id, callback: `  ${back}  ` })).toMatchObject({ id: second.id, state: 'connected' });
  expect(await failure(client.call('mcp.oauth.complete', { id: second.id, callback: back }))).toMatchObject({ data: { field: 'id' } });
});

test('a client comes from the owner, the server\'s settings or Boite\'s metadata document before any registration, and a server without one asks for it', async () => {
  const client = await harness.connect();
  const closed = fixture({ registration: false, clients: { 'owner-client': 'owner-client-secret-value' } });
  const owned = await client.call('mcp.save', signsIn(closed.mcpUrl, { name: 'Closed' }));
  const asked = await client.call('mcp.oauth.start', { id: owned.id });
  expect(asked).toEqual({ id: owned.id, state: 'disconnected', needsClient: true, redirectUri: expect.stringMatching(/^http:\/\/127\.0\.0\.1:\d+\/callback$/) });
  const plain = await connect(harness.url, harness.token, { headers: { host: 'owner.example' } });
  try {
    expect(await failure(plain.call('mcp.oauth.start', { id: owned.id, client: { id: 'owner-client', secret: 'owner-client-secret-value' } }))).toMatchObject({ code: RpcErrorCode.Refused, data: { field: 'connection' } });
  } finally { plain.close(); }
  const pending = await client.call('mcp.oauth.start', { id: owned.id, client: { id: 'owner-client', secret: 'owner-client-secret-value' } });
  expect(pending.redirectUri).toBe(asked.redirectUri);
  expect(new URL(pending.url!).searchParams.get('client_id')).toBe('owner-client');
  await fetch(await closed.authorize(pending.url!)).then(response => response.text());
  expect((await client.call('mcp.oauth.status', { id: owned.id })).state).toBe('connected');
  expect(closed.tokenRequests).toEqual([{ grant: 'authorization_code', client: 'owner-client', basic: true, resource: closed.mcpUrl }]);
  harness.core.log('warn', 'a client secret in a log line: owner-client-secret-value');
  await harness.core.logs.flush();
  expect(leaks(filesOutsideSignIns(harness.dataDir), ['owner-client-secret-value', ...closed.issued])).toEqual([]);

  const preset = fixture({ clients: { 'preset-client': '' } });
  const given = await client.call('mcp.save', signsIn(preset.mcpUrl, { name: 'Preset', oauth: { clientId: 'preset-client' } }));
  expect(await signIn(client, given.id, preset)).toMatchObject({ state: 'connected' });
  expect(preset.registrations).toEqual([]);

  const documented = fixture({ cimd: true });
  harness.core.mcp.oauth.clientMetadataUrl = 'https://boite.example/oauth/client.json';
  const cimd = await client.call('mcp.save', signsIn(documented.mcpUrl, { name: 'Documented' }));
  const viaDocument = await client.call('mcp.oauth.start', { id: cimd.id });
  expect(new URL(viaDocument.url!).searchParams.get('client_id')).toBe('https://boite.example/oauth/client.json');
  expect(documented.registrations).toEqual([]);
  await client.call('mcp.oauth.disconnect', { id: cimd.id });
  expect((await client.call('mcp.oauth.status', { id: cimd.id })).state).toBe('disconnected');
});

test('a server that takes no client without its secret says so, and a client refused for it asks again with the same redirect address', async () => {
  const client = await harness.connect();
  const closed = fixture({ registration: false, authMethods: ['client_secret_basic'], clients: { 'owner-client': 'owner-client-secret-value' } });
  const owned = await client.call('mcp.save', signsIn(closed.mcpUrl, { name: 'Closed' }));
  const asked = await client.call('mcp.oauth.start', { id: owned.id });
  expect(asked).toMatchObject({ state: 'disconnected', needsClient: true, needsSecret: true });
  expect(await failure(client.call('mcp.oauth.start', { id: owned.id, client: { id: 'owner-client' } }))).toMatchObject({ message: 'Could not start the sign-in to Closed: The authorization server needs a client secret' });
  expect(await client.call('mcp.oauth.status', { id: owned.id })).toEqual({ id: owned.id, state: 'disconnected', needsClient: true, needsSecret: true, redirectUri: asked.redirectUri });
  const pending = await client.call('mcp.oauth.start', { id: owned.id, client: { id: 'owner-client', secret: 'owner-client-secret-value' } });
  expect(pending).toMatchObject({ state: 'pending', redirectUri: asked.redirectUri });
});

test('a server that takes only the owner\'s client keeps the port of its redirect address: a busy one is said, never swapped, and a renewal needs none', async () => {
  const client = await harness.connect();
  const closed = fixture({ registration: false, clients: { 'owner-client': 'owner-client-secret-value' }, expiresIn: [30, 3600] });
  const owned = await client.call('mcp.save', signsIn(closed.mcpUrl, { name: 'Closed' }));
  const asked = await client.call('mcp.oauth.start', { id: owned.id });
  const port = Number(new URL(asked.redirectUri!).port);
  const given = { client: { id: 'owner-client', secret: 'owner-client-secret-value' } };
  const busy = `port ${port} is taken by another program, and the sign-in comes back to http://127.0.0.1:${port}/callback only, the redirect address of your own client: close that program, then sign in again`;
  const occupy = () => Bun.serve({ hostname: '127.0.0.1', port, fetch: () => new Response('another program') });
  // Another program took the port between the address the owner registered and the sign-in.
  let other = occupy();
  try {
    expect(await failure(client.call('mcp.oauth.start', { id: owned.id, ...given }))).toMatchObject({ message: `Could not start the sign-in to Closed: ${busy}` });
    expect(await client.call('mcp.oauth.status', { id: owned.id })).toMatchObject({ state: 'disconnected', error: busy });
  } finally { await other.stop(true); }
  const pending = await client.call('mcp.oauth.start', { id: owned.id, ...given });
  expect(pending.redirectUri).toBe(asked.redirectUri);
  await fetch(await closed.authorize(pending.url!)).then(response => response.text());
  expect((await client.call('mcp.oauth.status', { id: owned.id })).state).toBe('connected');

  // The first token ends within a minute: it renews at the token endpoint while the port is taken.
  other = occupy();
  try {
    const { threadId } = await echoThread(harness, client);
    const agent = agentProxy(threadId, 'boite-managed-closed');
    const answered = await agent.post(req(1, 'initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'agent', version: '1' } }));
    expect(answered.status).toBe(200);
    await answered.text();
    expect(closed.tokenRequests.map(entry => entry.grant)).toEqual(['authorization_code', 'refresh_token']);
    // Signing in again, with the client the server kept, waits for the same port too.
    await client.call('mcp.oauth.disconnect', { id: owned.id });
    expect(await failure(client.call('mcp.oauth.start', { id: owned.id }))).toMatchObject({ message: `Could not start the sign-in to Closed: ${busy}` });
  } finally { await other.stop(true); }
  expect((await client.call('mcp.oauth.start', { id: owned.id })).redirectUri).toBe(asked.redirectUri);
});

test('only the owner signs in, the machine policy stops it, a refused scope is asked for again, and removing or moving a server revokes its tokens', async () => {
  const upstream = fixture();
  const owner = await harness.connect();
  const server = await owner.call('mcp.save', signsIn(upstream.mcpUrl));
  expect(await failure(owner.call('mcp.save', { ...signsIn(upstream.mcpUrl, { name: 'Both' }), secretHeaders: { Authorization: 'Bearer pasted-token' } }))).toMatchObject({ data: { field: 'secretHeaders' } });
  expect(await failure(owner.call('mcp.save', { name: 'Local', transport: 'stdio', command: 'node', args: [], enabled: true, scope: 'global', projectIds: [], oauth: {} }))).toMatchObject({ data: { field: 'oauth' } });
  expect(await failure(owner.call('mcp.save', signsIn('http://example.test/mcp', { name: 'Plain' })))).toMatchObject({ data: { field: 'url' } });
  expect(await failure(owner.call('mcp.oauth.start', { id: 'missing' }))).toMatchObject({ data: { field: 'id' } });

  const { threadId } = await echoThread(harness, owner);
  const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
  try {
    for (const call of [
      agent.call('mcp.oauth.status', { id: server.id }),
      agent.call('mcp.oauth.start', { id: server.id }),
      agent.call('mcp.oauth.complete', { id: server.id, callback: 'http://127.0.0.1:1/callback' }),
      agent.call('mcp.oauth.disconnect', { id: server.id }),
    ]) expect(await failure(call)).toMatchObject({ code: RpcErrorCode.Refused });
  } finally { agent.close(); }
  expect(upstream.requests).toEqual([]);

  expect(await signIn(owner, server.id, upstream)).toMatchObject({ state: 'connected' });
  const proxy = agentProxy(threadId);
  const write = await proxy.post(req(1, 'tools/call', { name: 'write_note', arguments: {} }));
  expect(write.status).toBe(403);
  await write.text();
  await waitFor(() => signInFile()[server.id]?.tokens !== undefined && (signInFile()[server.id] as { insufficientScope?: boolean }).insufficientScope === true);
  expect(await owner.call('mcp.oauth.status', { id: server.id })).toMatchObject({ state: 'connected', insufficientScope: true });
  // Cancelling the new sign-in keeps the connection it would have replaced.
  expect((await owner.call('mcp.oauth.start', { id: server.id })).state).toBe('pending');
  expect(await owner.call('mcp.oauth.disconnect', { id: server.id })).toMatchObject({ state: 'connected', insufficientScope: true });
  expect(upstream.revoked).toEqual([]);
  const again = await owner.call('mcp.oauth.start', { id: server.id });
  expect(new URL(again.url!).searchParams.get('scope')).toBe('notes:read notes:write offline_access');
  await fetch(await upstream.authorize(again.url!)).then(response => response.text());
  expect(await owner.call('mcp.oauth.status', { id: server.id })).toEqual({ id: server.id, state: 'connected', expiresAt: expect.any(Number) });
  const written = await agentProxy(threadId).post(req(2, 'tools/call', { name: 'write_note', arguments: {} }));
  expect(await written.text()).toContain('written');

  // A new URL is another resource: the old tokens are revoked.
  const moved = upstream.current()!;
  const elsewhere = fixture();
  await owner.call('mcp.save', { ...signsIn(elsewhere.mcpUrl), id: server.id });
  await waitFor(() => upstream.revoked.includes(moved.refresh));
  expect((await owner.call('mcp.oauth.status', { id: server.id })).state).toBe('disconnected');

  expect(await signIn(owner, server.id, elsewhere)).toMatchObject({ state: 'connected' });
  writeFileSync(join(harness.dataDir, 'no-policy.json'), JSON.stringify({ mcp: false }));
  await owner.call('policy.get', {});
  expect(await failure(owner.call('mcp.oauth.start', { id: server.id }))).toMatchObject({ code: RpcErrorCode.Refused });
  writeFileSync(join(harness.dataDir, 'no-policy.json'), JSON.stringify({}));
  await owner.call('policy.get', {});

  const removed = elsewhere.current()!;
  await owner.call('mcp.remove', { id: server.id });
  await waitFor(() => elsewhere.revoked.includes(removed.refresh));
  expect(signInFile()[server.id]).toBeUndefined();
});

test('the proxy forwards the 2026-07-28 request headers and a JSON-RPC error body a stateless server answers', async () => {
  const seen: Record<string, string | null>[] = [];
  const upstream = Bun.serve({
    hostname: '127.0.0.1', port: 0, async fetch(request) {
      if (request.method !== 'POST') return new Response(null, { status: 405 });
      const message = await request.json() as { id: number; method: string; params?: { name?: string } };
      const headers = { method: request.headers.get('mcp-method'), name: request.headers.get('mcp-name'), region: request.headers.get('mcp-param-region'), protocol: request.headers.get('mcp-protocol-version') };
      seen.push(headers);
      if (headers.method !== message.method || (message.method === 'tools/call' && headers.name !== message.params?.name)) {
        return Response.json({ jsonrpc: '2.0', id: message.id, error: { code: -32020, message: 'Mcp-Method or Mcp-Name does not match the body' } }, { status: 400 });
      }
      return Response.json({ jsonrpc: '2.0', id: message.id, result: message.method === 'tools/list' ? { tools: [] } : { content: [{ type: 'text', text: 'ok' }] } });
    },
  });
  try {
    const client = await harness.connect();
    expect(await failure(client.call('mcp.save', { name: 'Reserved', transport: 'http', url: upstream.url.href, enabled: true, scope: 'global', projectIds: [], headers: { 'Mcp-Name': 'x' } }))).toMatchObject({ data: { field: 'headers' } });
    expect(await failure(client.call('mcp.save', { name: 'Reserved', transport: 'http', url: upstream.url.href, enabled: true, scope: 'global', projectIds: [], headers: { 'Mcp-Param-Region': 'x' } }))).toMatchObject({ data: { field: 'headers' } });
    await client.call('mcp.save', { name: 'Modern', transport: 'http', url: upstream.url.href, enabled: true, scope: 'global', projectIds: [] });
    const { threadId } = await echoThread(harness, client);
    const proxy = agentProxy(threadId, 'boite-managed-modern');
    const modern = { 'mcp-protocol-version': '2026-07-28' };
    const listed = await proxy.post(req(1, 'tools/list'), { ...modern, 'mcp-method': 'tools/list' });
    expect(listed.status).toBe(200);
    expect(listed.headers.get('mcp-session-id')).toBeNull();
    await listed.text();
    const called = await proxy.post(req(2, 'tools/call', { name: 'lookup', arguments: { region: 'eu' } }), { ...modern, 'mcp-method': 'tools/call', 'mcp-name': 'lookup', 'mcp-param-region': 'eu' });
    expect(await called.json()).toMatchObject({ result: { content: [{ text: 'ok' }] } });
    expect(seen[1]).toEqual({ method: 'tools/call', name: 'lookup', region: 'eu', protocol: '2026-07-28' });
    const mismatch = await proxy.post(req(3, 'tools/call', { name: 'lookup', arguments: {} }), { ...modern, 'mcp-method': 'tools/call', 'mcp-name': 'other' });
    expect(mismatch.status).toBe(400);
    expect(await mismatch.json()).toEqual({ jsonrpc: '2.0', id: 3, error: { code: -32020, message: 'Mcp-Method or Mcp-Name does not match the body' } });
  } finally { await upstream.stop(true); }
});

test('a connected server renews in the background 5 minutes before its token ends, unused, retries at most once a minute, and stops when signed out or refused', async () => {
  const clock = renewalClock();
  const upstream = fixture({ expiresIn: [120, 3600] });
  const client = await harness.connect();
  const server = await client.call('mcp.save', signsIn(upstream.mcpUrl));
  const grants = () => upstream.tokenRequests.map(entry => entry.grant);
  expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });
  // A token that ends within 5 minutes is renewed a minute after the sign-in, not at once.
  expect(clock.delays()).toEqual([MINUTE]);
  const first = signInFile()[server.id]!.tokens!;

  clock.advance(MINUTE - 1);
  expect(grants()).toEqual(['authorization_code']);
  clock.advance(1);
  await waitFor(() => grants().length === 2 && clock.delays().length === 1);
  // Nothing reached the MCP server: the renewal ran on its own, the refresh token rotated, the next one is armed from the new token.
  expect(upstream.mcpAuthorizations).toEqual([null]);
  expect(grants()).toEqual(['authorization_code', 'refresh_token']);
  const renewed = signInFile()[server.id]!.tokens!;
  expect(renewed.refreshToken).toBe(upstream.current()!.refresh);
  expect(renewed.refreshToken).not.toBe(first.refreshToken);
  expect(clock.delays()).toEqual([55 * MINUTE]);
  expect(await client.call('mcp.oauth.status', { id: server.id })).toEqual({ id: server.id, state: 'connected', expiresAt: Date.now() + 60 * MINUTE });

  // The authorization server is down: tried again a minute later, never sooner, until it answers.
  upstream.failTokens(2);
  clock.advance(55 * MINUTE);
  await waitFor(() => grants().length === 3 && clock.delays().length === 1);
  expect(clock.delays()).toEqual([MINUTE]);
  expect(await client.call('mcp.oauth.status', { id: server.id })).toMatchObject({ state: 'connected', error: expect.stringContaining('Could not renew the sign-in') });
  clock.advance(MINUTE - 1);
  expect(grants().length).toBe(3);
  clock.advance(1);
  await waitFor(() => grants().length === 4 && clock.delays().length === 1);
  expect(clock.delays()).toEqual([MINUTE]);
  clock.advance(MINUTE);
  await waitFor(() => grants().length === 5 && clock.delays()[0] !== undefined && clock.delays()[0]! > MINUTE);
  expect(clock.delays()).toEqual([55 * MINUTE]);
  expect((await client.call('mcp.oauth.status', { id: server.id })).error).toBeUndefined();

  // Signing out stops the renewals; a new sign-in arms them again.
  await client.call('mcp.oauth.disconnect', { id: server.id });
  expect(clock.delays()).toEqual([]);
  expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });
  expect(clock.delays()).toEqual([55 * MINUTE]);

  // A refused refresh token ends the sign-in, and its renewals with it.
  upstream.revokeGrants();
  clock.advance(55 * MINUTE);
  await waitFor(() => signInFile()[server.id]!.lost === true);
  expect((await client.call('mcp.oauth.status', { id: server.id })).state).toBe('reconnect');
  expect(clock.delays()).toEqual([]);

  await harness.core.logs.flush();
  expect(leaks(filesOutsideSignIns(harness.dataDir), upstream.issued)).toEqual([]);
});

test('a late renewal never undoes a newer sign-in, a refused request that joins a failing renewal is not sent the same token, and a policy pause keeps the retry pace', async () => {
  const clock = renewalClock();
  const upstream = fixture({ expiresIn: [3600] });
  const client = await harness.connect();
  const server = await client.call('mcp.save', signsIn(upstream.mcpUrl));
  expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });

  // The refused renewal answers after the user signed in again, from a server that hands the same refresh token back: the new sign-in stays.
  const reused = signInFile()[server.id]!.tokens!.refreshToken;
  upstream.revokeGrants();
  let held = holdRefresh(upstream);
  clock.advance(55 * MINUTE);
  await held.entered;
  globalThis.fetch = (async (input: string | URL | Request, init?: RequestInit) => {
    const response = await realFetch(input, init);
    if (!String(init?.body).includes('grant_type=authorization_code')) return response;
    return Response.json({ ...await response.json() as object, refresh_token: reused });
  }) as typeof fetch;
  expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });
  globalThis.fetch = realFetch;
  expect(signInFile()[server.id]!.tokens!.refreshToken).toBe(reused);
  let done = changed();
  held.release();
  await done;
  expect(signInFile()[server.id]!.lost).toBeUndefined();
  expect(await client.call('mcp.oauth.status', { id: server.id })).toMatchObject({ state: 'connected' });
  expect(clock.delays()).toEqual([55 * MINUTE]);

  // A request refused while the background renewal fails gets no token, and the sign-in survives.
  upstream.expireAccess();
  upstream.failTokens(1);
  held = holdRefresh(upstream);
  clock.advance(55 * MINUTE);
  await held.entered;
  const proxied = [...harness.core.mcp.resolve(null).values()][0]! as Parameters<typeof mcpFetch>[0];
  const rejected = proxied.oauth!.rejected;
  proxied.oauth = { ...proxied.oauth!, rejected: token => { const next = rejected(token); held.release(); return next; } };
  done = changed();
  const sent = upstream.mcpAuthorizations.length;
  const body = JSON.stringify(req(1, 'tools/list'));
  expect((await rejection(mcpFetch(proxied, 'POST', new Headers(), AbortSignal.timeout(5_000), body))).reason).toBeInstanceOf(McpSignInNeeded);
  await done;
  expect(upstream.mcpAuthorizations.length - sent).toBe(1);
  expect(signInFile()[server.id]!.lost).toBeUndefined();
  expect((await client.call('mcp.oauth.status', { id: server.id })).state).toBe('connected');
  expect(clock.delays()).toEqual([MINUTE]);

  // Turning MCP off then on again keeps the minute between two tries.
  writeFileSync(join(harness.dataDir, 'no-policy.json'), JSON.stringify({ mcp: false }));
  await client.call('policy.get', {});
  expect(clock.delays()).toEqual([]);
  clock.advance(1_000);
  writeFileSync(join(harness.dataDir, 'no-policy.json'), JSON.stringify({}));
  await client.call('policy.get', {});
  expect(clock.delays()).toEqual([MINUTE - 1_000]);
});

test('a restarted core arms the renewal of a server signed in before; a renewal without refresh_token keeps the old one, without expires_in keeps no end and arms nothing', async () => {
  await harness.stop();
  const dir = mkdtempSync(join(tmpdir(), 'boite-oauth-renewal-'));
  try {
    harness = await startTestCore({ dataDir: dir });
    const clock = renewalClock();
    const upstream = fixture({ expiresIn: [3600], refreshOmits: ['refresh_token', 'expires_in'] });
    const client = await harness.connect();
    const server = await client.call('mcp.save', signsIn(upstream.mcpUrl));
    expect(await signIn(client, server.id, upstream)).toMatchObject({ state: 'connected' });
    const signed = signInFile()[server.id]!.tokens!;
    expect(clock.delays()).toEqual([55 * MINUTE]);

    // The core stops with its timers; the next one arms the renewal from the saved sign-in.
    await harness.stop();
    expect(clock.delays()).toEqual([]);
    harness = await startTestCore({ dataDir: dir });
    expect(clock.delays()).toEqual([55 * MINUTE]);

    clock.advance(55 * MINUTE);
    await waitFor(() => signInFile()[server.id]!.tokens!.accessToken !== signed.accessToken);
    const renewed = signInFile()[server.id]!.tokens! as { accessToken: string; refreshToken?: string; expiresAt?: number };
    expect(renewed.accessToken).toBe(upstream.current()!.access);
    expect(renewed.refreshToken).toBe(signed.refreshToken);
    expect(renewed.expiresAt).toBeUndefined();
    const owner = await harness.connect();
    expect(await owner.call('mcp.oauth.status', { id: server.id })).toEqual({ id: server.id, state: 'connected' });
    expect(clock.delays()).toEqual([]);
  } finally {
    await harness.stop();
    rmSync(dir, { recursive: true, force: true });
  }
});
