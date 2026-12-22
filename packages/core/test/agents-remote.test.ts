import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync, readFileSync, renameSync, rmdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { AgentRemoteAccess, AgentRemoteAccessConfig } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { strangerAddress } from '../src/server.ts';
import { forwardedSender, TrustedProxies } from '../src/server/trusted-proxies.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
let owner: CoreClient;
let driver: ReturnType<typeof scripted>;
const ALLOWED = 'BOITE_REMOTE_NOTICE_ALLOWED_HOSTS';

beforeEach(async () => {
  delete process.env[ALLOWED];
  h = await startTestCore();
  owner = await h.connect();
  // A prompt saying HOLD keeps its turn running until the test releases it.
  driver = scripted(ctx => ({ text: ctx.prompt.includes('HOLD') ? 'held reply' : `reply to ${ctx.prompt.length}`, hold: ctx.prompt.includes('HOLD') }));
  await owner.call('settings.set', { remoteAccess: true });
});
afterEach(async () => {
  delete process.env[ALLOWED];
  driver.release();
  driver.restore();
  await h.stop();
});

function config(agentId: string, over: Partial<AgentRemoteAccessConfig> = {}): AgentRemoteAccessConfig {
  return { agentId, name: 'Hosted bot', enabled: true, notifyUrl: null, onReply: true, ...over };
}

async function setup(over: Partial<AgentRemoteAccessConfig> = {}) {
  const mochi = await makeAgent(h, owner);
  const saved = await owner.call('agents.remote.save', { value: config(mochi.agent.id, over) });
  return { ...mochi, access: saved.access, token: saved.token! };
}

const endpoint = (access: AgentRemoteAccess) => new URL(access.endpointPath, h.url.replace(/^ws/, 'http'));
let rpcId = 0;
async function mcp(access: AgentRemoteAccess, token: string | null, method: string, params: Record<string, unknown> = {}) {
  const headers: Record<string, string> = { 'content-type': 'application/json' };
  if (token !== null) headers.authorization = `Bearer ${token}`;
  return fetch(endpoint(access), { method: 'POST', headers, body: JSON.stringify({ jsonrpc: '2.0', id: ++rpcId, method, params }) });
}
async function tool(access: AgentRemoteAccess, token: string, name: string, args: Record<string, unknown> = {}) {
  const response = await mcp(access, token, 'tools/call', { name, arguments: args });
  expect(response.status).toBe(200);
  const body = await response.json() as { result: { isError?: boolean; structuredContent?: Record<string, unknown>; content: { text: string }[] } };
  return body.result;
}
type Item = { cursor: string; requestId?: string; kind: string; state: string; text: string };
async function read(access: AgentRemoteAccess, token: string, args: Record<string, unknown> = {}) {
  return (await tool(access, token, 'read_mochi_replies', args)).structuredContent as { items: Item[]; more: boolean };
}

async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  return { code, out, err };
}

/** A local notice receiver; the core may reach it only once `BOITE_REMOTE_NOTICE_ALLOWED_HOSTS` names 127.0.0.1. */
function receiver() {
  const seen: { headers: Headers; body: Record<string, unknown> }[] = [];
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: async request => {
    seen.push({ headers: request.headers, body: await request.json() as Record<string, unknown> });
    return new Response(null, { status: 204 });
  } });
  return { seen, url: `http://127.0.0.1:${server.port}/notify`, stop: () => server.stop(true) };
}

test('the endpoint answers 404 to unknown or disabled accesses and 401 with a challenge to a wrong token', async () => {
  const { agent, access, token } = await setup();
  expect(access.endpointPath).toMatch(/^\/mcp\/mochi\/agt_remote_[0-9a-z]{20}$/);
  expect(JSON.stringify(access)).not.toContain(token);

  const unknown = { ...access, endpointPath: '/mcp/mochi/agt_remote_aaaaaaaaaaaaaaaaaaaa' };
  expect((await mcp(unknown, token, 'ping')).status).toBe(404);
  expect((await mcp({ ...access, endpointPath: '/mcp/mochi/nope' }, token, 'ping')).status).toBe(404);

  const wrong = await mcp(access, 'not-the-token', 'ping');
  expect(wrong.status).toBe(401);
  expect(wrong.headers.get('www-authenticate')).toBe('Bearer realm="boite"');
  expect((await mcp(access, null, 'ping')).status).toBe(401);
  expect(h.core.workforce.records.get('remote', access.id).lastCall).toMatchObject({ outcome: 'refused', status: 401 });

  expect((await fetch(endpoint(access), { headers: { authorization: `Bearer ${token}` } })).status).toBe(405);
  expect((await mcp(access, token, 'ping')).status).toBe(200);

  const current = h.core.workforce.records.get('remote', access.id);
  await owner.call('agents.remote.save', { id: access.id, expectedRevision: current.revision, value: config(agent.id, { enabled: false }) });
  expect((await mcp(access, token, 'ping')).status).toBe(404);
});

test('initialize and tools/list describe the three tools, and unsupported versions or batches are refused', async () => {
  const { access, token } = await setup();
  const init = await (await mcp(access, token, 'initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'bot', version: '1' } })).json() as { result: Record<string, unknown> };
  expect(init.result).toMatchObject({ protocolVersion: '2025-06-18', capabilities: { tools: { listChanged: false } }, serverInfo: { name: 'boite' } });
  expect(String(init.result.instructions)).toContain('read_mochi_replies');
  const newest = await (await mcp(access, token, 'initialize', { protocolVersion: '1999-01-01' })).json() as { result: { protocolVersion: string } };
  expect(newest.result.protocolVersion).toBe('2025-11-25');

  const list = await (await mcp(access, token, 'tools/list')).json() as { result: { tools: { name: string; inputSchema: { type: string } }[] } };
  expect(list.result.tools.map(t => t.name)).toEqual(['mochi_status', 'send_to_mochi', 'read_mochi_replies']);
  expect(list.result.tools.every(t => t.inputSchema.type === 'object')).toBe(true);

  const notification = await fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized' }) });
  expect(notification.status).toBe(202);
  const versioned = await fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}`, 'mcp-protocol-version': '2020-01-01' }, body: '{}' });
  expect(versioned.status).toBe(400);
  const batch = await fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: '[]' });
  expect(batch.status).toBe(400);
  const parse = await fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: '{' });
  expect(((await parse.json()) as { error: { code: number } }).error.code).toBe(-32700);
  const unknownMethod = await (await mcp(access, token, 'resources/list')).json() as { error: { code: number } };
  expect(unknownMethod.error.code).toBe(-32601);
});

test('with the experiment off or the admin policy against it, the endpoint answers 404 and saving is refused', async () => {
  const { agent, access, token } = await setup();
  await owner.call('settings.set', { remoteAccess: false });
  expect((await mcp(access, token, 'ping')).status).toBe(404);
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { name: 'Other' }) }).catch((error: Error) => error.message)).toContain('remoteAccess');
  expect(h.core.workforce.remote.contextLine(agent)).toBe('');

  await owner.call('settings.set', { remoteAccess: true });
  expect((await mcp(access, token, 'ping')).status).toBe(200);
  expect(h.core.workforce.remote.contextLine(agent)).toContain('"Hosted bot"');

  writeFileSync(join(h.dataDir, 'no-policy.json'), JSON.stringify({ mochiRemoteAccess: false }));
  h.core.policy.reload();
  expect((await mcp(access, token, 'ping')).status).toBe(404);
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { name: 'Other' }) }).catch((error: Error) => error.message)).toContain('mochiRemoteAccess');
  expect(await owner.call('agents.remote.rotateToken', { accessId: access.id }).catch((error: Error) => error.message)).toContain('mochiRemoteAccess');
  // Removing stays allowed, so the owner can clean up under the policy.
  expect(await owner.call('agents.remote.remove', { accessId: access.id })).toEqual({ removed: true });
});

test('send_to_mochi wakes the mochi once per request_id, and a reused id with another message is an error', async () => {
  const { access, token, threadId } = await setup();
  const before = driver.prompts.get(threadId)?.length ?? 0;
  const first = await tool(access, token, 'send_to_mochi', { message: 'What is on today?', request_id: 'ask-1' });
  expect(first.structuredContent).toEqual({ requestId: 'ask-1', state: 'started' });
  await waitFor(() => settled(h, threadId) && (driver.prompts.get(threadId)?.length ?? 0) > before);
  const prompt = driver.prompts.get(threadId)!.at(-1)!;
  expect(prompt).toContain('Hosted bot (an outside agent connected through Remote access, not the owner)');
  expect(prompt).toContain('"What is on today?"');

  const replay = await tool(access, token, 'send_to_mochi', { message: 'What is on today?', request_id: 'ask-1' });
  expect(replay.structuredContent).toMatchObject({ requestId: 'ask-1', state: 'started' });
  const other = await tool(access, token, 'send_to_mochi', { message: 'Something else', request_id: 'ask-1' });
  expect(other.isError).toBe(true);
  expect(other.content[0]!.text).toContain('already used');
  await waitFor(() => settled(h, threadId));
  expect(driver.prompts.get(threadId)!.length).toBe(before + 1);

  const { items } = await read(access, token);
  expect(items.map(item => [item.requestId, item.kind, item.state])).toEqual([['ask-1', 'reply', 'working'], ['ask-1', 'reply', 'done']]);
  expect(items[1]!.text).toBe(`reply to ${prompt.length}`);
  const status = (await tool(access, token, 'mochi_status')).structuredContent!;
  expect(status).toMatchObject({ state: 'idle', requests: [{ requestId: 'ask-1', state: 'done' }] });
  expect((await tool(access, token, 'send_to_mochi', { message: ' ' })).isError).toBe(true);
});

test('while the mochi works, one request queues and the next is busy; the queued one starts once it is free', async () => {
  const { access, token, threadId } = await setup();
  expect((await tool(access, token, 'send_to_mochi', { message: 'HOLD this', request_id: 'a' })).structuredContent).toMatchObject({ state: 'started' });
  await waitFor(() => driver.held.length === 1);
  expect((await tool(access, token, 'mochi_status')).structuredContent).toMatchObject({ state: 'working' });
  expect((await tool(access, token, 'send_to_mochi', { message: 'second', request_id: 'b' })).structuredContent).toMatchObject({ requestId: 'b', state: 'queued' });
  expect((await tool(access, token, 'send_to_mochi', { message: 'third', request_id: 'c' })).structuredContent).toMatchObject({ requestId: 'c', state: 'busy' });
  driver.release();
  await waitFor(() => {
    const items = (h.core.journal.getSetting(`agents:remote-log:${access.id}`) as { items: Item[] } | undefined)?.items ?? [];
    return items.filter(item => item.state === 'done').length === 2;
  }, 10_000);
  await waitFor(() => settled(h, threadId));
  const { items, more } = await read(access, token, { limit: 20 });
  expect(more).toBe(false);
  expect(items.map(item => `${item.requestId}:${item.state}`)).toEqual(['a:working', 'a:done', 'b:working', 'b:done']);
  expect(items[1]!.text).toBe('held reply');
});

test('turning an access off ends its queued request instead of keeping the scheduler awake', async () => {
  const { access, token, threadId } = await setup();
  expect((await tool(access, token, 'send_to_mochi', { message: 'HOLD this', request_id: 'a' })).structuredContent).toMatchObject({ state: 'started' });
  await waitFor(() => driver.held.length === 1);
  expect((await tool(access, token, 'send_to_mochi', { message: 'second', request_id: 'b' })).structuredContent).toMatchObject({ state: 'queued' });
  const current = h.core.workforce.records.get('remote', access.id);
  await owner.call('agents.remote.save', { id: access.id, expectedRevision: current.revision, value: config(access.agentId, { enabled: false }) });
  h.core.workforce.remote.tick();
  expect(h.core.workforce.remote.nextTickAt()).toBeNull();
  const log = h.core.journal.getSetting(`agents:remote-log:${access.id}`) as { requests: { requestId: string; state: string }[] };
  expect(log.requests.find(request => request.requestId === 'b')?.state).toBe('failed');
  driver.release();
  await waitFor(() => settled(h, threadId));
});

test('read_mochi_replies reads only its own access, after a cursor, and never the rest of the conversation', async () => {
  const { agent, access, token, threadId } = await setup();
  const second = await owner.call('agents.remote.save', { value: config(agent.id, { name: 'Other bot' }) });
  await tool(access, token, 'send_to_mochi', { message: 'one', request_id: 'r1' });
  await waitFor(() => settled(h, threadId));
  await waitFor(() => (h.core.journal.getSetting(`agents:remote-log:${access.id}`) as { items: Item[] } | undefined)?.items.length === 2);

  const page = await read(access, token, { limit: 1 });
  expect(page.items.map(item => item.cursor)).toEqual(['1']);
  expect(page.more).toBe(true);
  const next = await read(access, token, { after: page.items[0]!.cursor });
  expect(next.items.map(item => item.cursor)).toEqual(['2']);
  expect(next.more).toBe(false);
  expect((await read(second.access, second.token!)).items).toEqual([]);
  expect((await tool(access, token, 'read_mochi_replies', { after: 'x' })).isError).toBe(true);
  expect((await tool(access, token, 'read_mochi_replies', { limit: 21 })).isError).toBe(true);
  // One access's token never opens another.
  expect((await mcp(second.access, token, 'ping')).status).toBe(401);
});

test('a finished reply posts a notice with the stored header to a receiver the variable allows, without the reply text', async () => {
  const notify = receiver();
  try {
    process.env[ALLOWED] = '127.0.0.1';
    const { access, token, threadId } = await setup({ notifyUrl: notify.url, notifyHeader: 'X-Bot-Key: s3cret-value' });
    expect(access.notify).toEqual({ url: notify.url, hasHeader: true, onReply: true });
    expect(JSON.stringify(access)).not.toContain('s3cret-value');
    await tool(access, token, 'send_to_mochi', { message: 'ping me back', request_id: 'n1' });
    await waitFor(() => settled(h, threadId) && notify.seen.length === 1, 10_000);
    const [seen] = notify.seen;
    expect(seen!.headers.get('x-bot-key')).toBe('s3cret-value');
    expect(seen!.headers.get('idempotency-key')).toBe(`${access.id}:2`);
    expect(seen!.body).toMatchObject({ event: 'reply', access: access.id, requestId: 'n1', cursor: '2' });
    expect(Object.keys(seen!.body).sort()).toEqual(['access', 'at', 'cursor', 'event', 'mochi', 'requestId']);
    await waitFor(() => h.core.workforce.records.get('remote', access.id).lastNotice?.outcome === 'ok');

    const tested = await owner.call('agents.remote.testNotice', { accessId: access.id });
    expect(tested.outcome).toMatchObject({ outcome: 'ok', status: 204 });
    expect(notify.seen.at(-1)!.body).toMatchObject({ event: 'test' });
  } finally { notify.stop(); }
});

test('without the variable, a plain or private notify URL is refused', async () => {
  const { agent } = await makeAgent(h, owner);
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { notifyUrl: 'http://127.0.0.1:9/notify' }) }).catch((error: Error) => error.message)).toContain('value.notifyUrl');
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { notifyUrl: 'https://user:pw@example.com/' }) }).catch((error: Error) => error.message)).toContain('value.notifyUrl');
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { notifyHeader: 'Host: example.com' }) }).catch((error: Error) => error.message)).toContain('notifyHeader');
  const saved = await owner.call('agents.remote.save', { value: config(agent.id, { notifyUrl: 'https://127.0.0.1:9/notify' }) });
  const tested = await owner.call('agents.remote.testNotice', { accessId: saved.access.id });
  expect(tested.outcome.outcome).toBe('refused');
  const tailnet = await owner.call('agents.remote.save', { value: config(agent.id, { name: 'Tailnet', notifyUrl: 'https://100.100.7.7/notify' }) });
  expect((await owner.call('agents.remote.testNotice', { accessId: tailnet.access.id })).outcome.outcome).toBe('refused');
});

test('boite mochi notice works only from the mochi\'s own conversation and lands in read_mochi_replies', async () => {
  const notify = receiver();
  try {
    process.env[ALLOWED] = '127.0.0.1';
    const { agent, access, token, threadId } = await setup({ notifyUrl: notify.url, onReply: false });
    const sent = await cli(['mochi', 'notice', 'The', 'report', 'is', 'ready', '--access', 'hosted BOT'], threadId);
    expect(sent.code).toBe(0);
    await waitFor(() => notify.seen.length === 1, 10_000);
    expect(notify.seen[0]!.body).toMatchObject({ event: 'notice', mochi: agent.name, access: access.id, cursor: '1' });
    expect(JSON.stringify(notify.seen[0]!.body)).not.toContain('report');
    expect((await read(access, token)).items).toMatchObject([{ cursor: '1', kind: 'notice', state: 'done', text: 'The report is ready' }]);

    const named = await cli(['mochi', 'notice', 'hello', '--access', 'Nobody'], threadId);
    expect(named.code).not.toBe(0);
    expect(named.err).toContain('Hosted bot');

    const { threadId: plain } = await echoThread(h, owner);
    const stranger = await cli(['mochi', 'notice', 'hello'], plain);
    expect(stranger.code).not.toBe(0);
    // An agent token reaches only its own thread.
    expect(await thrown(owner.call('agents.remote.notice', { threadId: plain, text: 'hello' }))).toThrow('only a mochi');
  } finally { notify.stop(); }
});

test('rotating the token kills the old one; the secrets file is owner-only and keeps no token of a removed access', async () => {
  const { access, token } = await setup();
  const file = join(h.dataDir, 'mochi-remote-secrets.json');
  if (process.platform !== 'win32') expect(statSync(file).mode & 0o777).toBe(0o600);
  const rotated = await owner.call('agents.remote.rotateToken', { accessId: access.id });
  expect(rotated.token).not.toBe(token);
  expect((await mcp(access, token, 'ping')).status).toBe(401);
  expect((await mcp(access, rotated.token, 'ping')).status).toBe(200);
  expect(Bun.file(file).size).toBeGreaterThan(0);
  expect(await Bun.file(file).text()).toContain(rotated.token);

  await owner.call('agents.remote.remove', { accessId: access.id });
  await waitFor(() => !readFileSync(file, 'utf8').includes(rotated.token));
  expect((await mcp(access, rotated.token, 'ping')).status).toBe(404);
  if (process.platform !== 'win32') expect(statSync(file).mode & 0o777).toBe(0o600);
});

test('a removed access whose token could not be erased loses it once the file can be written again', async () => {
  const { access, token } = await setup();
  const file = join(h.dataDir, 'mochi-remote-secrets.json');
  // A folder in the file's place refuses the rename on every system, as Windows does while a reader holds the file.
  renameSync(file, `${file}.held`);
  mkdirSync(file);
  await owner.call('agents.remote.remove', { accessId: access.id });
  expect((await mcp(access, token, 'ping')).status).toBe(404);
  rmdirSync(file);
  renameSync(`${file}.held`, file);
  expect(readFileSync(file, 'utf8')).toContain(token);
  await waitFor(() => !readFileSync(file, 'utf8').includes(token));
});

test('a mochi reads its accesses with the notify URL cut to its origin; at most four per mochi with distinct names', async () => {
  process.env[ALLOWED] = '127.0.0.1';
  const { agent } = await setup({ notifyUrl: 'http://127.0.0.1:9/secret-path?key=1' });
  expect(h.core.workforce.remote.list(null)[0]!.notify.url).toBe('http://127.0.0.1:9/secret-path?key=1');
  const own = h.core.workforce.remote.list(agent);
  expect(own[0]!.notify.url).toBe('http://127.0.0.1:9');
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { name: 'hosted BOT' }) }).catch((error: Error) => error.message)).toContain('value.name');
  for (const name of ['B', 'C', 'D']) await owner.call('agents.remote.save', { value: config(agent.id, { name }) });
  expect(await owner.call('agents.remote.save', { value: config(agent.id, { name: 'E' }) }).catch((error: Error) => error.message)).toContain('at most 4');
});

test('behind a trusted proxy, the webhook and remote routes count the right-most untrusted X-Forwarded-For entry', () => {
  const headers = (values: Record<string, string>) => new Headers(values);
  const proxies = new TrustedProxies(() => ({ setting: ['10.0.0.0/8', '127.0.0.1'], env: undefined }));
  const list = proxies.list();
  // A proxy in the list: the sender is the last hop it did not add itself.
  expect(strangerAddress('10.1.2.3', headers({ 'x-forwarded-for': '198.51.100.7, 203.0.113.9, 10.9.9.9' }), list)).toBe('203.0.113.9');
  expect(strangerAddress('127.0.0.1', headers({ 'x-forwarded-for': '[2001:db8::5]:443' }), list)).toBe('2001:db8::5');
  // A peer outside the list counts under its own address, whatever it forwards.
  expect(strangerAddress('192.0.2.4', headers({ 'x-forwarded-for': '203.0.113.9' }), list)).toBe('192.0.2.4');
  // Without the list (RPC, pairing and the other routes), forwarded headers change nothing.
  expect(strangerAddress('10.1.2.3', headers({ 'x-forwarded-for': '203.0.113.9' }))).toBe('10.1.2.3');
  expect(strangerAddress('127.0.0.1', headers({ 'x-forwarded-for': '203.0.113.9' }))).toBeNull();
  // Only trusted hops, or a forged entry, name nobody: the peer counts as before.
  expect(forwardedSender(list, '10.1.2.3', headers({ 'x-forwarded-for': '10.2.2.2' }))).toBeNull();
  expect(forwardedSender(list, '10.1.2.3', headers({ 'x-forwarded-for': '203.0.113.9, nonsense' }))).toBeNull();
  expect(strangerAddress('10.1.2.3', headers({ 'x-forwarded-for': 'nonsense' }), list)).toBe('10.1.2.3');

  // The variable replaces the setting; bad entries are named once and ignored.
  const warnings: string[] = [];
  let env: string | undefined = '192.0.2.0/24, oops';
  const fromEnv = new TrustedProxies(() => ({ setting: ['10.0.0.0/8'], env }), message => warnings.push(message));
  expect(forwardedSender(fromEnv.list(), '192.0.2.8', headers({ 'x-forwarded-for': '203.0.113.1' }))).toBe('203.0.113.1');
  expect(forwardedSender(fromEnv.list(), '10.1.2.3', headers({ 'x-forwarded-for': '203.0.113.1' }))).toBeNull();
  expect(warnings).toEqual(['BOITE_TRUSTED_PROXIES: "oops" ignored; expected IP addresses or CIDR ranges, such as 127.0.0.1 or 10.0.0.0/8']);
  env = '';
  expect(forwardedSender(fromEnv.list(), '10.1.2.3', headers({ 'x-forwarded-for': '203.0.113.1' }))).toBe('203.0.113.1');
  expect(new TrustedProxies(() => ({ setting: [], env: undefined })).list()).toBeNull();
});

test('trustedProxies is an owner setting checked with its field name', async () => {
  expect(await owner.call('settings.set', { trustedProxies: ['not an address'] }).catch((error: Error) => error.message)).toContain('trustedProxies');
  await owner.call('settings.set', { trustedProxies: ['10.0.0.0/8', '::1'] });
  expect(h.core.settings.get().trustedProxies).toEqual(['10.0.0.0/8', '::1']);
});

test('behind a trusted proxy, one sender\'s refused calls turn away that sender, not the others behind the same proxy', async () => {
  const { access, token } = await setup();
  await owner.call('settings.set', { trustedProxies: ['127.0.0.1', '::1'] });
  const call = (from: string, bearer: string) => fetch(endpoint(access), {
    method: 'POST', headers: { authorization: `Bearer ${bearer}`, 'x-forwarded-for': from }, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'ping' }),
  });
  for (let n = 0; n < 60; n++) expect((await call('203.0.113.9', 'wrong')).status).toBe(401);
  const blocked = await call('203.0.113.9', token);
  expect(blocked.status).toBe(429);
  expect(await blocked.text()).toContain('too many refused');
  expect((await call('203.0.113.10', token)).status).toBe(200);
});

test('a message whose method or id has the wrong type is an invalid request, not a notification', async () => {
  const { access, token } = await setup();
  const post = (body: Record<string, unknown>) => fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}` }, body: JSON.stringify({ jsonrpc: '2.0', ...body }) });
  for (const body of [{ id: 1, method: 42 }, { id: { a: 1 }, method: 'ping' }, { id: null, method: 'ping' }, { id: true, method: 'ping' }]) {
    const response = await post(body);
    expect(response.status).toBe(400);
    expect(((await response.json()) as { error: { code: number } }).error.code).toBe(-32600);
  }
  expect((await post({ id: 7, result: {} })).status).toBe(202);
  expect((await post({ id: 'p', method: 'ping' })).status).toBe(200);
});

test('sending again a request its turned-off access ended answers refused, never started', async () => {
  const { access, token, threadId } = await setup();
  expect((await tool(access, token, 'send_to_mochi', { message: 'HOLD this', request_id: 'a' })).structuredContent).toMatchObject({ state: 'started' });
  await waitFor(() => driver.held.length === 1);
  expect((await tool(access, token, 'send_to_mochi', { message: 'second', request_id: 'b' })).structuredContent).toMatchObject({ state: 'queued' });
  const off = h.core.workforce.records.get('remote', access.id);
  await owner.call('agents.remote.save', { id: access.id, expectedRevision: off.revision, value: config(access.agentId, { enabled: false }) });
  h.core.workforce.remote.tick();
  const on = h.core.workforce.records.get('remote', access.id);
  await owner.call('agents.remote.save', { id: access.id, expectedRevision: on.revision, value: config(access.agentId) });
  expect((await tool(access, token, 'send_to_mochi', { message: 'second', request_id: 'b' })).structuredContent).toMatchObject({ requestId: 'b', state: 'refused' });
  expect((await tool(access, token, 'send_to_mochi', { message: 'HOLD this', request_id: 'a' })).structuredContent).toMatchObject({ requestId: 'a', state: 'started' });
  driver.release();
  await waitFor(() => settled(h, threadId));
});

test('a call whose body comes slowly never stamps over a refusal made meanwhile', async () => {
  const { access, token } = await setup();
  let finish!: () => void;
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new TextEncoder().encode('{"jsonrpc":"2.0","id":1,'));
      finish = () => { controller.enqueue(new TextEncoder().encode('"method":"ping"}')); controller.close(); };
    },
  });
  const slow = fetch(endpoint(access), { method: 'POST', headers: { authorization: `Bearer ${token}` }, body, duplex: 'half' } as RequestInit);
  await Bun.sleep(50);
  expect((await fetch(endpoint(access), { method: 'POST', headers: { authorization: 'Bearer wrong' }, body: '{}' })).status).toBe(401);
  finish();
  expect((await slow).status).toBe(200);
  expect(h.core.workforce.records.get('remote', access.id).lastCall?.outcome).toBe('refused');
});
