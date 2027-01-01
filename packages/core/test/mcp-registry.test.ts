import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import { existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PassThrough } from 'node:stream';
import type { McpServerInput } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { redactMcpMessage } from '../src/mcp/http.ts';
import { echoThread, startTestCore, testProject, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const GLOBAL = { enabled: true, scope: 'global', projectIds: [] } as const;
const INIT = { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'test', version: '1' } };
const FIXTURE = join(import.meta.dir, 'fixtures', 'stdio-mcp.ts');
const MOCK_SECRET = 'fixture-value-with-a-quote"';
const HTTP_CREDENTIAL = 'mock-http-credential';
const UPSTREAM_SESSION = 'fixture-upstream-session';
const stdio = (name: string) => ({ ...GLOBAL, projectIds: [], name, transport: 'stdio' as const, command: process.execPath, args: [FIXTURE] });
const http = (url: string) => ({ ...GLOBAL, projectIds: [], name: 'HTTP fixture', transport: 'http' as const, url });
const req = (id: number, method: string, params?: unknown) => ({ jsonrpc: '2.0', id, method, params });

let harness: TestCore;
beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => { await harness.stop(); });

test('owner CRUD emits changes and persists only credential metadata in the journal', async () => {
  const client = await harness.connect();
  const project = await testProject(harness, client);
  const input = { ...stdio('Local tools'), secretEnv: { LAZY_MCP_TOOL: MOCK_SECRET, OTHER_VALUE: 'another-fixture' }, env: { PUBLIC: 'visible' } };
  const changed = client.next('mcp.changed', () => true, 3000);
  const server = await client.call('mcp.save', input);
  expect(await changed).toEqual({});
  expect(server).toMatchObject({ id: 'local-tools', env: input.env, envKeys: ['PUBLIC'], secretEnvKeys: ['LAZY_MCP_TOOL', 'OTHER_VALUE'] });
  expect((await client.call('mcp.list', {})).presets).toHaveLength(12);
  expect(await thrown(client.call('mcp.save', input))).toThrow('unique server name and slug');
  expect(await thrown(client.call('mcp.save', { ...input, name: 'bad', scope: 'projects', projectIds: ['missing'] }))).toThrow('projectIds');
  const path = join(harness.dataDir, 'mcp-secrets.json');
  const onDisk = () => JSON.parse(readFileSync(path, 'utf8'));
  if (process.platform !== 'win32') expect(statSync(path).mode & 0o777).toBe(0o600);
  expect(onDisk()).toEqual({ 'local-tools': { env: input.secretEnv, headers: {} } });
  const patch: McpServerInput = { ...input, id: server.id, name: 'Project tools', scope: 'projects', projectIds: [project.id], secretEnv: { OTHER_VALUE: null } };
  expect(await client.call('mcp.save', patch)).toMatchObject({ id: server.id, secretEnvKeys: ['LAZY_MCP_TOOL'] });
  expect(onDisk()).toEqual({ 'local-tools': { env: { LAZY_MCP_TOOL: MOCK_SECRET }, headers: {} } });
  const otherPath = join(harness.dataDir, 'other');
  mkdirSync(otherPath);
  const other = await client.call('projects.add', { name: 'Other', path: otherPath });
  await client.call('mcp.save', stdio('Global tools'));
  expect([...harness.core.mcp.resolve(project.id).keys()]).toEqual(['boite-managed-local-tools', 'boite-managed-global-tools']);
  expect([...harness.core.mcp.resolve(other.id).keys()]).toEqual(['boite-managed-global-tools']);
  expect([...harness.core.mcp.resolve(null).keys()]).toEqual(['boite-managed-global-tools']);
  const saved = JSON.stringify(await client.call('mcp.list', {}));
  const journal = JSON.stringify(harness.core.journal.getSetting('mcp:servers'));
  for (const text of [saved, journal]) {
    expect(text).not.toContain('fixture-value');
    expect(text).not.toContain('another-fixture');
  }
  await client.call('mcp.toggle', { id: server.id, enabled: false });
  expect([...harness.core.mcp.resolve(project.id).keys()]).toEqual(['boite-managed-global-tools']);
  expect(await client.call('mcp.remove', { id: server.id })).toEqual({ removed: true });
  expect(onDisk()).toEqual({});
});

test('agent and paired device principals cannot list or test the owner credentials and servers', async () => {
  const owner = await harness.connect();
  const { threadId } = await echoThread(harness, owner);
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
  try {
    for (const client of [phone, agent]) {
      expect(await thrown(client.call('mcp.list', {}))).toThrow('owner only');
      expect(await thrown(client.call('mcp.test', { id: 'any' }))).toThrow('owner only');
    }
  } finally { phone.close(); agent.close(); }
});

test('credential patches follow the stdio host environment case rules', async () => {
  const client = await harness.connect();
  const installed = await client.call('mcp.save', { ...stdio('Local tools'), secretEnv: { TOKEN: 'upper-fixture' } });
  expect(await thrown(client.call('mcp.save', { ...installed, env: { boite_fixture: 'reserved' } }))).toThrow('reserved keys');
  const removed = await client.call('mcp.save', { ...installed, secretEnv: { token: null } });
  if (process.platform === 'win32') {
    expect(removed.secretEnvKeys).toEqual([]);
    expect(JSON.parse(readFileSync(join(harness.dataDir, 'mcp-secrets.json'), 'utf8'))).toEqual({});
  } else {
    expect(removed.secretEnvKeys).toEqual(['TOKEN']);
    const patched = await client.call('mcp.save', { ...removed, secretEnv: { token: 'lower-fixture' } });
    expect(patched.secretEnvKeys).toEqual(['TOKEN', 'token']);
    expect(harness.core.mcp.runtime(patched)).toMatchObject({ env: { TOKEN: 'upper-fixture', token: 'lower-fixture' } });
  }
});

test('an owner sends no credentials in plain from outside a private network', async () => {
  const client = await harness.connect();
  const saved = await client.call('mcp.save', { ...stdio('Saved tools'), secretEnv: { TOKEN: MOCK_SECRET } });
  const plain = await connect(harness.url, harness.token, { headers: { host: 'owner.example' } });
  try {
    expect((await plain.call('mcp.list', {})).encrypted).toBe(false);
    expect((await client.call('mcp.list', {})).encrypted).toBe(true);
    expect(await thrown(plain.call('mcp.save', { ...stdio('Local tools'), secretEnv: { TOKEN: MOCK_SECRET } }))).toThrow('outside a private network');
    expect(await thrown(plain.call('mcp.save', { ...http('https://example.test/mcp'), secretHeaders: { Authorization: MOCK_SECRET } }))).toThrow('outside a private network');
    expect(await plain.call('mcp.save', stdio('Local tools'))).toMatchObject({ secretEnvKeys: [] });
    expect(await plain.call('mcp.save', { ...saved, secretEnv: { TOKEN: null } })).toMatchObject({ secretEnvKeys: [] });
  } finally { plain.close(); }
});

test('HTTP credentials require HTTPS except on loopback', async () => {
  const client = await harness.connect();
  const secretHeaders = { Authorization: HTTP_CREDENTIAL };
  expect(await thrown(client.call('mcp.save', { ...http('http://example.test/mcp'), secretHeaders }))).toThrow('HTTPS');
  const server = await client.call('mcp.save', { ...http('http://example.test/mcp') });
  for (const url of ['https://example.test/mcp', 'http://127.0.0.1:5000/mcp', 'http://[::1]:5000/mcp', 'http://localhost:5000/mcp']) {
    expect(await client.call('mcp.save', { ...server, url, secretHeaders })).toMatchObject({ url, secretHeaderKeys: ['Authorization'] });
  }
});

test('HTTP credentials stay on the same origin and require explicit replacement on a new origin', async () => {
  const client = await harness.connect();
  const original = await client.call('mcp.save', {
    ...http('https://one.example.test/mcp'), secretHeaders: { Authorization: HTTP_CREDENTIAL, 'X-Custom': MOCK_SECRET },
  });
  const same = await client.call('mcp.save', { ...original, url: 'https://one.example.test:443/other' });
  expect(same.secretHeaderKeys).toEqual(['Authorization', 'X-Custom']);
  const moved = await client.call('mcp.save', { ...same, url: 'https://two.example.test/mcp', secretHeaders: { Authorization: 'new-origin-value' } });
  expect(moved.secretHeaderKeys).toEqual(['Authorization']);
  expect(harness.core.mcp.runtime(moved)).toMatchObject({ headers: { Authorization: 'new-origin-value' } });
  const cleared = await client.call('mcp.save', { ...moved, url: 'https://two.example.test:8443/mcp' });
  expect(cleared.secretHeaderKeys).toEqual([]);
  expect(JSON.parse(readFileSync(join(harness.dataDir, 'mcp-secrets.json'), 'utf8'))).toEqual({});
});

test('repairing a stored HTTP URL with an unreadable origin discards its old credentials', async () => {
  const client = await harness.connect();
  const original = await client.call('mcp.save', {
    ...http('https://one.example.test/mcp'), secretHeaders: { Authorization: HTTP_CREDENTIAL },
  });
  harness.core.journal.setSetting('mcp:servers', [{ ...original, url: 'https://' }]);
  const repaired = await client.call('mcp.save', { ...original, url: 'https://two.example.test/mcp' });
  expect(repaired.secretHeaderKeys).toEqual([]);
  expect(JSON.parse(readFileSync(join(harness.dataDir, 'mcp-secrets.json'), 'utf8'))).toEqual({});
});

test('recovery reads the current credential file on either side of the journal commit', async () => {
  const client = await harness.connect();
  const server = await client.call('mcp.save', { ...stdio('Local tools'), secretEnv: { LAZY_MCP_TOOL: 'prior-fixture' } });
  const pending = join(harness.dataDir, 'mcp-secrets.pending.json');
  writeFileSync(pending, JSON.stringify({ [server.id]: { env: { LAZY_MCP_TOOL: 'updated-fixture' }, headers: {} } }), { mode: 0o600 });
  const tool = async () => (await client.call('mcp.test', { id: server.id })).tools[0]?.name;
  const state = () => harness.core.mcp.runtime(server);
  expect(state()).toMatchObject({ env: { LAZY_MCP_TOOL: 'prior-fixture' } });
  harness.core.journal.setSetting('mcp:secrets-pending', true);
  expect(state()).toMatchObject({ env: { LAZY_MCP_TOOL: 'updated-fixture' } });
  expect(existsSync(pending)).toBe(false);
  expect(harness.core.journal.getSetting('mcp:secrets-pending')).toBeUndefined();
  expect(await tool()).toBe('[redacted]');
});

test('machine policy blocks probes, revokes registrations and refreshes sessions after re-enabling', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const mcp = harness.core.mcp;
  const server = await client.call('mcp.save', stdio('Local tools'));
  const previous = mcp.revision(null);
  const { authorization, entries } = harness.core.lazyMcp.register(threadId, harness.dataDir, process.env, new Map(), mcp.resolve(null));
  const url = entries['boite-managed-local-tools']!.url;
  const policy = join(harness.dataDir, 'no-policy.json');
  writeFileSync(policy, JSON.stringify({ mcp: false }));
  await client.call('policy.get', {});
  expect(await thrown(client.call('mcp.test', { id: server.id }))).toThrow('key mcp');
  expect(mcp.revision(null)).toBeNull();
  expect(mcp.resolve(null).size).toBe(0);
  expect((await fetch(url, { headers: { authorization } })).status).toBe(404);
  rmSync(policy);
  await client.call('policy.get', {});
  expect(mcp.revision(null)).not.toBe(previous);
  expect(mcp.resolve(null).size).toBe(1);
});

function processExited(pid: number): boolean {
  try { process.kill(pid, 0); return false; } catch { return true; }
}

/** An echo mochi and its thread, as `agents.profile.save` makes them. */
async function echoMochi(client: Awaited<ReturnType<TestCore['connect']>>, name: string) {
  const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const agent = await client.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', status: 'active',
    selection: { providerId: 'echo', accountId: account.id, model: 'echo', effort: null, permissionMode: 'default' } } });
  const { threadId } = await client.call('agents.open', { agentId: agent.id });
  return { agent, threadId };
}

/** The servers and session key a new session of this thread gets. */
function sessionOf(threadId: string): { names: string[]; revision: string | null | undefined } {
  const thread = harness.core.threads.require(threadId);
  const provider = harness.core.providers.get(thread.providerId)!;
  const account = harness.core.accounts.list().find(item => item.id === thread.accountId)!;
  const ctx = harness.core.threads.contexts.makeSessionContext(thread, provider, account);
  const active = ctx.lazyMcp!(process.env, new Map());
  active?.release();
  return { names: Object.keys(active?.entries ?? {}), revision: ctx.mcpRevision };
}

test('a mochi\'s own switch decides what its thread and subagents get, and moves only their sessions', async () => {
  const client = await harness.connect();
  const { agent, threadId } = await echoMochi(client, 'Scout');
  const other = await echoThread(harness, client);
  const child = { ...harness.core.threads.require(threadId), id: 'thr_connector_child', title: 'Subagent', parentThreadId: threadId, agentSessionId: undefined };
  harness.core.journal.putThread(child);
  const server = await client.call('mcp.save', stdio('Local tools'));
  const name = 'boite-managed-local-tools';
  const before = { mochi: sessionOf(threadId), child: sessionOf(child.id), other: sessionOf(other.threadId) };
  expect([before.mochi.names, before.child.names, before.other.names]).toEqual([[name], [name], [name]]);
  // A warm session of each thread, its server started.
  const open = async (id: string) => {
    const registration = harness.core.lazyMcp.register(id, harness.dataDir, process.env, new Map(), harness.core.mcp.resolve(null));
    const url = registration.entries[name]!.url;
    const post = (message: unknown, session?: string) => fetch(url, { method: 'POST', body: JSON.stringify(message), headers: {
      authorization: registration.authorization, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...(session ? { 'mcp-session-id': session } : {}),
    } });
    const opened = await post(req(1, 'initialize', INIT));
    const session = opened.headers.get('mcp-session-id')!;
    await opened.text();
    return { registration, ping: async () => (await post(req(2, 'ping'), session)).status };
  };
  const [mochiWarm, otherWarm] = [await open(threadId), await open(other.threadId)];
  const manifest = 'mcp-manifest:managed:' + server.id;
  await waitFor(() => harness.core.journal.getSetting(manifest) !== undefined);
  try {
    const changed = client.next('mcp.changed', () => true, 3000);
    const off = await client.call('mcp.agent.toggle', { id: server.id, agentId: agent.id, enabled: false });
    await changed;
    expect(off).toMatchObject({ on: false, server: { agents: { [agent.id]: false } } });
    // Gone at once from the mochi's warm session; another thread keeps its session, its key and the cached lists.
    expect(await mochiWarm.ping()).toBe(404);
    expect(await otherWarm.ping()).toBe(200);
    expect(sessionOf(other.threadId)).toEqual(before.other);
    expect(harness.core.journal.getSetting(manifest)).toBeDefined();
    expect(sessionOf(threadId)).toEqual({ names: [], revision: null });
    expect(sessionOf(child.id)).toEqual({ names: [], revision: null });
    expect(harness.core.mcp.connectors(agent.id).connectors.map(entry => entry.on)).toEqual([false]);

    const back = await client.call('mcp.agent.toggle', { id: server.id, agentId: agent.id, enabled: true });
    expect(back.on).toBe(true);
    expect(back.server.agents).toBeUndefined();
    const after = sessionOf(threadId);
    expect(after.names).toEqual([name]);
    // A warm session lost the server when it went off: the same set again still needs a new session.
    expect(after.revision).not.toBe(before.mochi.revision);
    expect(sessionOf(other.threadId)).toEqual(before.other);
  } finally {
    harness.core.lazyMcp.release(mochiWarm.registration.id);
    harness.core.lazyMcp.release(otherWarm.registration.id);
  }
});

test('a test keeps the tool names and read-only hints for the mochis\' settings until the server changes', async () => {
  const client = await harness.connect();
  const { agent, threadId } = await echoMochi(client, 'Reader');
  const server = await client.call('mcp.save', stdio('Local tools'));
  const tools = async () => (await client.call('mcp.agent.list', { agentId: agent.id })).connectors[0]!.tools;
  expect(await tools()).toBeNull();
  const tested = await client.call('mcp.test', { id: server.id });
  expect(tested.tools).toEqual([{ name: 'echo', readOnly: false }, { name: 'roots', readOnly: true }]);
  const listed = [{ name: 'echo', readOnly: false }, { name: 'roots', readOnly: true }];
  expect(await tools()).toEqual(listed);
  await client.call('mcp.toggle', { id: server.id, enabled: false });
  await client.call('mcp.toggle', { id: server.id, enabled: true });
  expect(await tools()).toEqual(listed);
  await client.call('mcp.save', { ...server, args: [FIXTURE, '--edited'] });
  expect(await tools()).toBeNull();
  // A conversation that starts the server caches its lists: the settings read those until the next test.
  const registration = harness.core.lazyMcp.register(threadId, harness.dataDir, process.env, new Map(), harness.core.mcp.resolve(null, agent.id));
  try {
    const opened = await fetch(registration.entries['boite-managed-local-tools']!.url, { method: 'POST', body: JSON.stringify(req(1, 'initialize', INIT)), headers: {
      authorization: registration.authorization, 'content-type': 'application/json', accept: 'application/json, text/event-stream',
    } });
    await opened.text();
    await waitFor(() => harness.core.journal.getSetting('mcp-manifest:managed:' + server.id) !== undefined);
    expect(await tools()).toEqual(listed);
  } finally { harness.core.lazyMcp.release(registration.id); }
  await client.call('mcp.test', { id: server.id });
  expect(harness.core.journal.getSetting('mcp-tools:' + server.id)).toEqual(listed);
  await client.call('mcp.remove', { id: server.id });
  expect(harness.core.journal.getSetting('mcp-tools:' + server.id)).toBeUndefined();
});

test('disabling MCP aborts in-flight stdio and HTTP probes before their tool lists', async () => {
  const client = await harness.connect();
  const starts = join(harness.dataDir, 'slow-stdio-starts');
  // The file can already exist while the child is still appending its first PID.
  writeFileSync(starts, '');
  const local = await client.call('mcp.save', { ...stdio('Slow stdio'), env: { LAZY_MCP_STARTS: starts, LAZY_MCP_INIT_DELAY_MS: '3000' } });
  const methods: string[] = [];
  const upstream = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const rpc = request.method === 'POST' ? await request.json() as { id: number; method: string } : null;
    methods.push(rpc?.method ?? request.method);
    if (rpc?.method === 'initialize') return Response.json({
      jsonrpc: '2.0', id: rpc.id, result: { protocolVersion: INIT.protocolVersion },
    }, { headers: { 'mcp-session-id': UPSTREAM_SESSION } });
    // Never answered: the headers of a stream leave at once since Bun 1.5, and the probe would go on to its tool list.
    return new Promise<Response>(() => {});
  } });
  try {
    const remote = await client.call('mcp.save', http(upstream.url.href));
    const pending = Promise.allSettled([local, remote].map(({ id }) => client.call('mcp.test', { id })));
    await waitFor(() => readFileSync(starts, 'utf8').endsWith('\n'));
    const pid = Number(readFileSync(starts, 'utf8').trim());
    expect(pid).toBeGreaterThan(0);
    await waitFor(() => methods.length === 2);
    writeFileSync(join(harness.dataDir, 'no-policy.json'), JSON.stringify({ mcp: false }));
    await client.call('policy.get', {});
    await waitFor(() => processExited(pid), 1200);
    for (const result of await pending) expect(result).toMatchObject({ status: 'fulfilled', value: { ok: false, error: expect.stringContaining('key mcp') } });
    expect(methods).toEqual(['initialize', 'notifications/initialized']);
  } finally { await upstream.stop(true); }
});

test('managed stdio probes and sessions redact reflected secrets and stop their own process', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const starts = join(harness.dataDir, 'stdio-starts');
  const server = await client.call('mcp.save', {
    ...stdio('Stdio fixture'), env: { LAZY_MCP_STARTS: starts }, secretEnv: { LAZY_MCP_TOOL: MOCK_SECRET, LAZY_MCP_OWN: 'result' },
  });
  const tested = await client.call('mcp.test', { id: server.id });
  expect(tested).toMatchObject({ ok: true, serverName: 'fixture', tools: [{ name: '[redacted]' }, { name: 'roots' }] });
  const pids = () => readFileSync(starts, 'utf8').trim().split('\n').map(Number);
  await waitFor(() => pids().every(processExited));
  const registration = harness.core.lazyMcp.register(threadId, harness.dataDir, process.env, new Map(), harness.core.mcp.resolve(null));
  const url = registration.entries['boite-managed-stdio-fixture']!.url;
  const post = (message: unknown, session?: string) => fetch(url, {
    method: 'POST',
    headers: { authorization: registration.authorization, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...(session ? { 'mcp-session-id': session } : {}) },
    body: JSON.stringify(message),
  });
  const opened = await post(req(1, 'initialize', INIT));
  const session = opened.headers.get('mcp-session-id')!;
  expect(opened.status).toBe(200);
  await opened.text();
  expect((await post({ jsonrpc: '2.0', method: 'notifications/initialized' }, session)).status).toBe(202);
  const list = await (await post(req(2, 'tools/list'), session)).text();
  const echo = await (await post(req(3, 'tools/call', { name: 'echo', arguments: {} }), session)).text();
  expect(list).toContain('[redacted]');
  expect(echo).toContain('[redacted]');
  expect(echo).toContain('"result":');
  expect(list + echo).not.toContain('fixture-value');
  const manifestKey = 'mcp-manifest:managed:' + server.id;
  await waitFor(() => harness.core.journal.getSetting(manifestKey) !== undefined);
  expect(JSON.stringify(harness.core.journal.getSetting(manifestKey))).not.toContain('fixture-value');
  const redact = harness.core.mcp.resolve(null).get('boite-managed-stdio-fixture')!.redact;
  const redactedMessage = redactMcpMessage({
    jsonrpc: '2.0', id: 1, [MOCK_SECRET]: 'top-level-leak',
    result: { tools: [{ name: 'probe', inputSchema: { type: 'object', properties: { [MOCK_SECRET]: { type: 'string' } } } }], [MOCK_SECRET]: 'leaked' },
  }, redact);
  expect(JSON.stringify(redactedMessage)).toContain('"result":');
  expect(JSON.stringify(redactedMessage)).not.toContain('fixture-value');
  const pid = pids().at(-1)!;
  expect(processExited(pid)).toBe(false);
  await client.call('mcp.toggle', { id: server.id, enabled: false });
  expect((await post(req(4, 'ping'), session)).status).toBe(404);
  expect(harness.core.journal.getSetting(manifestKey)).toBeUndefined();
  await waitFor(() => processExited(pid));
});

test('HTTP probe and proxy forward the negotiated session and static credentials, redact streamed output, and close upstream', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen: { method: string; session: string | null; authorization: string | null; protocol: string | null; forwarded: string | null }[] = [];
  const upstream = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(request) {
      const body = request.method === 'POST' ? await request.json() as { id?: number; method: string } : null;
      const method = body?.method ?? request.method;
      seen.push({ method, session: request.headers.get('mcp-session-id'), authorization: request.headers.get('authorization'), protocol: request.headers.get('mcp-protocol-version'), forwarded: request.headers.get('x-forwarded-for') });
      if (method === 'DELETE') return new Response(null, { status: 204 });
      if (method === 'initialize') return Response.json({
        jsonrpc: '2.0', id: body!.id, result: { protocolVersion: INIT.protocolVersion, serverInfo: { name: 'HTTP fixture', version: '1' }, capabilities: { tools: {} } },
      }, { headers: { 'mcp-session-id': UPSTREAM_SESSION } });
      if (method === 'notifications/initialized') return new Response(null, { status: 202 });
      const event = JSON.stringify({
        jsonrpc: '2.0', id: body?.id, result: { tools: [{ name: 'lookup', description: HTTP_CREDENTIAL }] },
      }, null, 2).replace(HTTP_CREDENTIAL, '\\u006d' + HTTP_CREDENTIAL.slice(1));
      const probe = seen.length < 4;
      const lineEnd = probe ? '\r' : '\r\n';
      const payload = event.split('\n').map(line => 'data: ' + line).join(lineEnd) + lineEnd.repeat(2);
      const stream = new ReadableStream<Uint8Array>({ start(controller) {
        const encoder = new TextEncoder();
        controller.enqueue(encoder.encode(payload.slice(0, -1)));
        controller.enqueue(encoder.encode(payload.slice(-1)));
        if (!probe) controller.close();
      } });
      return new Response(stream, { headers: { 'content-type': 'text/event-stream' } });
    },
  });
  try {
    const server = await client.call('mcp.save', {
      ...GLOBAL, projectIds: [], name: 'HTTP fixture', transport: 'http', url: new URL('/mcp', upstream.url).href,
      secretHeaders: { Authorization: ` Bearer ${HTTP_CREDENTIAL} ` },
    });
    expect(await client.call('mcp.test', { id: server.id })).toMatchObject({
      ok: true, serverName: 'HTTP fixture', tools: [{ name: 'lookup', description: '[redacted]' }],
    });
    await waitFor(() => seen.length === 4);
    expect(seen.map(item => item.method)).toEqual(['initialize', 'notifications/initialized', 'tools/list', 'DELETE']);
    expect(seen.slice(1).map(item => item.protocol)).toEqual([INIT.protocolVersion, INIT.protocolVersion, INIT.protocolVersion]);
    const registration = harness.core.lazyMcp.register(threadId, harness.dataDir, process.env, new Map(), harness.core.mcp.resolve(null));
    const url = registration.entries['boite-managed-http-fixture']!.url;
    const post = (message: unknown, session?: string) => fetch(url, { method: 'POST', body: JSON.stringify(message), headers: {
      authorization: registration.authorization, 'x-forwarded-for': 'must-stay-local', 'mcp-protocol-version': INIT.protocolVersion, ...(session ? { 'mcp-session-id': session } : {}),
    } });
    const opened = await post(req(1, 'initialize', INIT));
    const session = opened.headers.get('mcp-session-id')!;
    expect(session).toBeTruthy();
    expect(session).not.toBe(UPSTREAM_SESSION);
    await opened.text();
    expect((await post(req(2, 'tools/list'), 'unknown')).status).toBe(404);
    const answer = await (await post(req(3, 'tools/list'), session)).text();
    expect(answer).toContain('[redacted]');
    expect(answer).not.toContain(HTTP_CREDENTIAL);
    harness.core.lazyMcp.release(registration.id);
    await waitFor(() => seen.length === 7);
    expect(seen.at(-1)?.method).toBe('DELETE');
    expect(seen.at(-1)?.protocol).toBe(INIT.protocolVersion);
    expect(seen.every(item => item.authorization === 'Bearer ' + HTTP_CREDENTIAL && item.forwarded === null)).toBe(true);
    expect(seen.every(item => item.session === (item.method === 'initialize' ? null : UPSTREAM_SESSION))).toBe(true);
  } finally { await upstream.stop(true); }
});

test('managed stdio reuses its cached manifest across working directories and spawns only for tools/call', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const starts = join(harness.dataDir, 'cross-cwd-starts');
  const dirA = join(harness.dataDir, 'worktree-a');
  const dirB = join(harness.dataDir, 'worktree-b');
  mkdirSync(dirA);
  mkdirSync(dirB);
  await client.call('mcp.save', { ...stdio('Cross cwd'), env: { LAZY_MCP_STARTS: starts } });
  const callProxy = (url: string, authorization: string, message: unknown, session?: string) => fetch(url, {
    method: 'POST',
    headers: { authorization, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...(session ? { 'mcp-session-id': session } : {}) },
    body: JSON.stringify(message),
  });
  const first = harness.core.lazyMcp.register(threadId, dirA, process.env, new Map(), harness.core.mcp.resolve(null));
  const urlA = first.entries['boite-managed-cross-cwd']!.url;
  const openA = await callProxy(urlA, first.authorization, req(1, 'initialize', INIT));
  const sessionA = openA.headers.get('mcp-session-id')!;
  await openA.text();
  await callProxy(urlA, first.authorization, { jsonrpc: '2.0', method: 'notifications/initialized' }, sessionA);
  expect(await (await callProxy(urlA, first.authorization, req(2, 'tools/list'), sessionA)).text()).toContain('echo');
  await waitFor(() => harness.core.journal.getSetting('mcp-manifest:managed:cross-cwd') !== undefined);
  harness.core.lazyMcp.release(first.id);
  const pids = () => readFileSync(starts, 'utf8').trim().split('\n').map(Number);
  await waitFor(() => pids().every(processExited));
  expect(pids()).toHaveLength(1);

  const second = harness.core.lazyMcp.register(threadId, dirB, process.env, new Map(), harness.core.mcp.resolve(null));
  try {
    const urlB = second.entries['boite-managed-cross-cwd']!.url;
    const openB = await callProxy(urlB, second.authorization, req(1, 'initialize', INIT));
    const sessionB = openB.headers.get('mcp-session-id')!;
    await openB.text();
    await callProxy(urlB, second.authorization, { jsonrpc: '2.0', method: 'notifications/initialized' }, sessionB);
    expect(await (await callProxy(urlB, second.authorization, req(2, 'tools/list'), sessionB)).text()).toContain('echo');
    expect(pids()).toHaveLength(1);
    const echo = await (await callProxy(urlB, second.authorization, req(3, 'tools/call', { name: 'echo', arguments: {} }), sessionB)).text();
    expect(echo).toContain('worktree-b');
    expect(pids()).toHaveLength(2);
  } finally {
    harness.core.lazyMcp.release(second.id);
    await waitFor(() => pids().every(processExited));
  }
});

test('corrupt mcp-secrets.json skips managed servers on session start without breaking user stdio servers', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const secretServer = await client.call('mcp.save', { ...stdio('Secret server'), secretEnv: { TOKEN: MOCK_SECRET } });
  const secretsPath = join(harness.dataDir, 'mcp-secrets.json');
  const thread = harness.core.threads.require(threadId);
  const provider = harness.core.providers.get(thread.providerId)!;
  const account = harness.core.accounts.list().find(item => item.id === thread.accountId)!;
  for (const broken of ['null', '{not-json', '{"a":{"env":{"T": leaked_secret_token_123}}}']) {
    writeFileSync(secretsPath, broken, { mode: 0o600 });
    let message = '';
    try { harness.core.mcp.resolve(null); } catch (error) { message = error instanceof Error ? error.message : String(error); }
    expect(message).toContain(`Cannot read MCP credentials file ${secretsPath}`);
    expect(message).not.toContain('leaked_secret_token_123');
    if (broken !== 'null') expect(message).toContain('invalid JSON');
    const ctx = harness.core.threads.contexts.makeSessionContext(thread, provider, account);
    const userStdio = new Map([['user-tool', { command: process.execPath, args: [FIXTURE], env: {} }]]);
    const active = ctx.lazyMcp!(process.env, userStdio);
    expect(active).not.toBeNull();
    expect(Object.keys(active!.entries)).toEqual(['user-tool']);
    active!.release();
  }
  expect(await client.call('mcp.remove', { id: secretServer.id })).toEqual({ removed: true });
  expect((await client.call('mcp.list', {})).servers).toEqual([]);
});

test('global stdio probe runs outside dataDir, surfaces redacted stderr, and ignores short secrets in redact', async () => {
  const client = await harness.connect();
  const shortServer = await client.call('mcp.save', { ...stdio('Short secret'), secretEnv: { SHORT: 'id', LONG: 'long-secret-value' } });
  const redact = harness.core.mcp.resolve(null).get('boite-managed-' + shortServer.id)!.redact;
  expect(redact('{"id":1,"value":"long-secret-value"}')).toBe('{"id":1,"value":"[redacted]"}');
  const sentry = await client.call('mcp.save', {
    ...GLOBAL, projectIds: [], name: 'Sentry', transport: 'http', url: 'https://mcp.sentry.dev/mcp',
    secretHeaders: { Authorization: 'Sentry-Bearer sntryu-custom-scheme-secret' },
  });
  const redactHttp = harness.core.mcp.resolve(null).get('boite-managed-' + sentry.id)!.redact;
  expect(redactHttp('leaked sntryu-custom-scheme-secret here')).toBe('leaked [redacted] here');
  const failing = await client.call('mcp.save', {
    ...GLOBAL, projectIds: [], name: 'Failing probe', transport: 'stdio',
    command: process.execPath,
    args: ['-e', 'const cwd = " cwd=" + process.cwd(); console.error("x".repeat(40) + " " + process.env.SECRET_DIAG + " " + "y".repeat(Math.max(10, 488 - cwd.length)) + cwd); process.exit(1)'],
    secretEnv: { SECRET_DIAG: 'secret-stderr-token' },
  });
  const result = await client.call('mcp.test', { id: failing.id });
  expect(result.ok).toBe(false);
  expect(result.failure).toBe('exited');
  expect(result.error).toContain('[redacted]');
  expect(result.error).not.toContain('secret-stderr-token');
  expect(result.error).not.toContain('stderr-token');
  expect(result.error).not.toContain(harness.dataDir);
});

test('a stdio server whose command is not installed says so in the test result, and stays saved', async () => {
  const client = await harness.connect();
  const missing = await client.call('mcp.save', { ...GLOBAL, projectIds: [], name: 'Broken', transport: 'stdio', command: 'no-such-binary-boite-probe', args: [] });
  // Asked on, it is saved switched off: on, it could only fail.
  expect(missing.enabled).toBe(false);
  // Turned on by hand, it stays on; an edit keeps the owner's switch.
  expect((await client.call('mcp.toggle', { id: missing.id, enabled: true })).enabled).toBe(true);
  expect((await client.call('mcp.save', { id: missing.id, scope: 'global', projectIds: [], name: 'Broken', transport: 'stdio', command: 'no-such-binary-boite-probe', args: ['-v'] })).enabled).toBe(true);
  // A command found on PATH or at its full path is saved on.
  expect((await client.call('mcp.save', stdio('Found'))).enabled).toBe(true);
  const result = await client.call('mcp.test', { id: missing.id });
  expect(result).toMatchObject({ ok: false, failure: 'commandMissing', tools: [] });
  expect(result.error).toContain('no-such-binary-boite-probe');
  expect((await client.call('mcp.list', {})).servers.map(server => server.id)).toContain(missing.id);
});

test('a stdio program that ends before answering is told apart, so a client can say it is not an MCP server', async () => {
  const client = await harness.connect();
  const server = await client.call('mcp.save', { ...stdio('Not MCP'), args: ['-e', 'process.exit(0)'] });
  expect(await client.call('mcp.test', { id: server.id })).toMatchObject({ ok: false, failure: 'exited', tools: [] });
});

test('an HTTP server that refuses the connection, has no such host, or answers an error status says which', async () => {
  const client = await harness.connect();
  const refused = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('nope') });
  const closedUrl = new URL('/mcp', refused.url).href;
  refused.stop(true);
  const down = await client.call('mcp.save', { ...http(closedUrl), name: 'Down' });
  expect(await client.call('mcp.test', { id: down.id })).toMatchObject({ ok: false, failure: 'unreachable' });
  const unknown = await client.call('mcp.save', { ...http('http://no-such-host.invalid/mcp'), name: 'Unknown' });
  expect(await client.call('mcp.test', { id: unknown.id })).toMatchObject({ ok: false, failure: 'unreachable' });
  const wrong = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('no', { status: 405 }) });
  try {
    const endpoint = await client.call('mcp.save', { ...http(new URL('/mcp', wrong.url).href), name: 'Wrong endpoint' });
    expect(await client.call('mcp.test', { id: endpoint.id })).toMatchObject({ ok: false, failure: 'httpStatus', status: 405 });
  } finally { await wrong.stop(true); }
});

test('the list names the stdio servers whose command is missing, on or off, and an address is no command', async () => {
  const client = await harness.connect();
  const missing = await client.call('mcp.save', { ...GLOBAL, projectIds: [], name: 'Gone', transport: 'stdio', command: 'no-such-binary-boite-list', args: [] });
  expect(missing.enabled).toBe(false);
  const address = await client.call('mcp.save', { ...GLOBAL, projectIds: [], name: 'Pasted', transport: 'stdio', command: 'http://127.0.0.1:9/mcp', args: [] });
  expect(address.enabled).toBe(false);
  const present = await client.call('mcp.save', stdio('Present'));
  await client.call('mcp.toggle', { id: missing.id, enabled: true });
  const list = await client.call('mcp.list', {});
  expect(list.missing).toEqual([missing.id, address.id]);
  expect(list.missing).not.toContain(present.id);
});

test.each(['ends', 'stays open', 'closes before EOF'] as const)('stdio probe only reports complete stderr delivered after exit when the pipe %s', async (pipe) => {
  const client = await harness.connect();
  const complete = pipe === 'ends';
  const server = await client.call('mcp.save', {
    ...stdio('Late stderr'),
    args: ['-e', `require("node:fs").writeSync(2, "fixture diagnostic: " + process.env.SECRET_DIAG${complete ? '' : '.slice(0, -5)'}); process.exit(1)`],
    secretEnv: { SECRET_DIAG: 'secret-stderr-token' },
  });
  const buffered = new PassThrough();
  const stderr = new PassThrough();
  const spawn = harness.core.procs.spawnChild.bind(harness.core.procs);
  const spawned = spyOn(harness.core.procs, 'spawnChild').mockImplementation((...args) => {
    const child = spawn(...args);
    child.stderr.pipe(buffered);
    Object.defineProperty(child, 'stderr', { value: stderr });
    // Deliver real output in a later turn than exit, even when the OS flushed it first.
    child.once('exit', () => setImmediate(() => {
      if (pipe === 'closes before EOF') buffered.once('end', () => stderr.destroy());
      buffered.pipe(stderr, { end: complete });
    }));
    return child;
  });
  try {
    expect(await client.call('mcp.test', { id: server.id })).toMatchObject({
      ok: false,
      error: complete ? 'The MCP server process exited before answering: fixture diagnostic: [redacted]' : 'The MCP server process exited before answering',
    });
    expect(stderr.readableEnded).toBe(complete);
    expect(stderr.destroyed).toBe(true);
  } finally {
    spawned.mockRestore();
    buffered.destroy();
    stderr.destroy();
  }
});

test.each([
  [2000, 'The MCP server process exited before answering: [redacted]'],
  [2001, 'The MCP server process exited before answering'],
] as const)('stdio probe never displays a truncated secret in a %i-character diagnostic', async (length, error) => {
  const client = await harness.connect();
  const suffix = '-fixture-suffix';
  const secret = 'fixture-prefix-'.padEnd(length - suffix.length, 'x') + suffix;
  const server = await client.call('mcp.save', {
    ...stdio('Long stderr'),
    args: ['-e', 'require("node:fs").writeSync(2, process.env.SECRET_DIAG); process.exit(1)'],
    secretEnv: { SECRET_DIAG: secret },
  });
  expect(await client.call('mcp.test', { id: server.id })).toMatchObject({ ok: false, error });
});
