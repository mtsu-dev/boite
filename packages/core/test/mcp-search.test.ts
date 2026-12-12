import { afterEach, beforeEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, realpathSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { LAZY_MCP_ROUTE, type StdioServer } from '../src/mcp/lazy.ts';
import { compactSchema, rankTools, SCHEMA_MAX, SEARCH_MAX } from '../src/mcp/search.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore;
beforeEach(async () => { harness = await startTestCore(); });
afterEach(async () => { await harness.stop(); });

const FIXTURE = resolve(import.meta.dir, 'fixtures', 'stdio-mcp.ts');
const INIT = { protocolVersion: '2025-11-25', capabilities: { roots: { listChanged: true } }, clientInfo: { name: 'test', version: '1' } };

interface Answer { status: number; session: string | null; messages: Record<string, any>[] }

async function post(url: string, token: string, body: unknown, session: string | null = null): Promise<Answer> {
  const response = await fetch(url, {
    method: 'POST',
    headers: { authorization: `Bearer ${token}`, 'content-type': 'application/json', accept: 'application/json, text/event-stream', ...(session ? { 'mcp-session-id': session } : {}) },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  const type = response.headers.get('content-type') ?? '';
  const messages = type.includes('text/event-stream')
    ? text.split('\n').filter(line => line.startsWith('data: ')).map(line => JSON.parse(line.slice(6)))
    : type.includes('application/json') ? [JSON.parse(text)].flat() : [];
  return { status: response.status, session: response.headers.get('mcp-session-id'), messages };
}

function listen(url: string, token: string, session: string): { messages: Record<string, any>[]; close(): void } {
  const controller = new AbortController();
  const messages: Record<string, any>[] = [];
  void fetch(url, { headers: { authorization: `Bearer ${token}`, accept: 'text/event-stream', 'mcp-session-id': session }, signal: controller.signal }).then(async (response) => {
    const reader = response.body!.getReader();
    const decoder = new TextDecoder();
    let buffered = '';
    for (;;) {
      const { value, done } = await reader.read();
      if (done) return;
      buffered += decoder.decode(value, { stream: true });
      let end: number;
      while ((end = buffered.indexOf('\n\n')) >= 0) {
        const event = buffered.slice(0, end);
        buffered = buffered.slice(end + 2);
        for (const line of event.split('\n')) if (line.startsWith('data: ')) messages.push(JSON.parse(line.slice(6)));
      }
    }
  }).catch(() => undefined);
  return { messages, close: () => controller.abort() };
}

const textOf = (answer: Answer): string => answer.messages.at(-1)!.result.content[0].text;

test('an agent without its own tool search gets two tools that find and call the tools of every server', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const token = harness.core.agents.tokenFor(threadId as never);
  const cwd = join(harness.dataDir, 'work');
  mkdirSync(cwd, { recursive: true });
  const servers = new Map<string, StdioServer>([
    ['fixture', { command: process.execPath, args: [FIXTURE], env: { LAZY_MCP_OWN: 'own' } }],
    ['notes', { command: process.execPath, args: [FIXTURE], env: { LAZY_MCP_TOOL: 'write_note' } }],
  ]);
  const lazy = harness.core.lazyMcp;

  const registration = lazy.register(threadId as never, cwd, { ...process.env }, servers, new Map(), true);
  // One entry in place of the two servers.
  expect(registration.entries).toEqual({ mcp: { type: 'http', url: `${harness.core.baseUrl()}${LAZY_MCP_ROUTE}${registration.id}`, headers: { Authorization: 'Bearer ${BOITE_AGENT_TOKEN}' } } });
  const url = registration.entries.mcp!.url;

  const opened = await post(url, token, { jsonrpc: '2.0', id: 0, method: 'initialize', params: INIT });
  expect(opened.status).toBe(200);
  expect(opened.messages[0]!.result.capabilities.tools).toBeDefined();
  expect(opened.messages[0]!.result.instructions).toContain('fixture, notes');
  const session = opened.session!;
  expect(session).toBeTruthy();
  expect((await post(url, token, { jsonrpc: '2.0', method: 'notifications/initialized' }, session)).status).toBe(202);

  const listed = await post(url, token, { jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} }, session);
  const tools = listed.messages[0]!.result.tools as { name: string; inputSchema: unknown; annotations?: Record<string, unknown> }[];
  expect(tools.map(tool => tool.name)).toEqual(['search', 'call']);
  expect(tools[0]!.annotations?.readOnlyHint).toBe(true);
  expect(JSON.stringify(tools)).toContain('fixture, notes');

  // Words find the tool, with its server and its schema.
  const found = JSON.parse(textOf(await post(url, token, { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'search', arguments: { query: 'write a note' } } }, session)));
  expect(found.tools[0]).toEqual({ server: 'notes', tool: 'write_note', inputSchema: { type: 'object' } });
  // A server's own instructions come once, with the first answer that names it.
  expect(found.instructions).toEqual({ notes: 'Fixture instructions.' });
  const echo = JSON.parse(textOf(await post(url, token, { jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'search', arguments: { query: 'echo' } } }, session)));
  expect(echo.tools.map((tool: { server: string; tool: string }) => `${tool.server}/${tool.tool}`)).toEqual(['fixture/echo']);
  expect(echo.instructions).toEqual({ fixture: 'Fixture instructions.' });
  const again = JSON.parse(textOf(await post(url, token, { jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'search', arguments: { query: 'note' } } }, session)));
  expect(again.instructions).toBeUndefined();

  // A call reaches the real server, started for this thread, and answers as a direct call does.
  const called = await post(url, token, { jsonrpc: '2.0', id: 4, method: 'tools/call', params: { name: 'call', arguments: { server: 'fixture', tool: 'echo', arguments: { said: 'hi' } } } }, session);
  expect(called.messages.at(-1)!.id).toBe(4);
  expect(JSON.parse(textOf(called))).toEqual({ arguments: { said: 'hi' }, cwd: realpathSync(cwd), thread: threadId, own: 'own' });
  expect(lazy.running()).toBeGreaterThan(0);

  // A server's own request during a call reaches the agent, and its answer the server.
  const stream = listen(url, token, session);
  const asking = post(url, token, { jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'call', arguments: { server: 'fixture', tool: 'roots' } } }, session);
  await waitFor(() => stream.messages.some(message => message.method === 'roots/list'), 5000);
  const ask = stream.messages.find(message => message.method === 'roots/list')!;
  expect((await post(url, token, { jsonrpc: '2.0', id: ask.id, result: { roots: [{ uri: 'file:///work' }] } }, session)).status).toBe(202);
  expect(JSON.parse(textOf(await asking))).toEqual({ roots: [{ uri: 'file:///work' }] });
  // A call the agent cancels ends with no answer, and the server stays usable.
  const cancelled = post(url, token, { jsonrpc: '2.0', id: 9, method: 'tools/call', params: { name: 'call', arguments: { server: 'fixture', tool: 'roots' } } }, session);
  await waitFor(() => stream.messages.filter(message => message.method === 'roots/list').length === 2, 5000);
  expect((await post(url, token, { jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId: 9 } }, session)).status).toBe(202);
  expect((await cancelled).messages.filter(message => message.id === 9)).toEqual([]);
  const after = await post(url, token, { jsonrpc: '2.0', id: 10, method: 'tools/call', params: { name: 'call', arguments: { server: 'fixture', tool: 'echo', arguments: { said: 'again' } } } }, session);
  expect(JSON.parse(textOf(after)).arguments).toEqual({ said: 'again' });
  stream.close();

  // A server the session does not have is an error the agent reads.
  const unknown = await post(url, token, { jsonrpc: '2.0', id: 6, method: 'tools/call', params: { name: 'call', arguments: { server: 'other', tool: 'echo', arguments: {} } } }, session);
  expect(unknown.messages[0]!.result.isError).toBe(true);
  expect(textOf(unknown)).toContain('fixture, notes');

  // Only this thread's token opens the search, and it ends with its session.
  const other = await echoThread(harness, client);
  expect((await post(url, harness.core.agents.tokenFor(other.threadId as never), { jsonrpc: '2.0', id: 7, method: 'tools/list', params: {} }, session)).status).toBe(404);
  lazy.release(registration.id);
  expect((await post(url, token, { jsonrpc: '2.0', id: 8, method: 'tools/list', params: {} }, session)).status).toBe(404);
  await waitFor(() => lazy.running() === 0, 10000);
}, 30000);

test('a call cancelled while its server starts never reaches it', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const token = harness.core.agents.tokenFor(threadId as never);
  const starts = join(harness.dataDir, 'starts.txt');
  const calls = join(harness.dataDir, 'calls.txt');
  const servers = new Map<string, StdioServer>([['slow', { command: process.execPath, args: [FIXTURE], env: { LAZY_MCP_STARTS: starts, LAZY_MCP_CALLS: calls, LAZY_MCP_INIT_DELAY_MS: '1000' } }]]);
  const registration = harness.core.lazyMcp.register(threadId as never, harness.dataDir, { ...process.env }, servers, new Map(), true);
  const url = registration.entries.mcp!.url;
  const session = (await post(url, token, { jsonrpc: '2.0', id: 0, method: 'initialize', params: INIT })).session!;
  const pending = post(url, token, { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'call', arguments: { server: 'slow', tool: 'echo', arguments: {} } } }, session);
  await waitFor(() => existsSync(starts), 5000);
  expect((await post(url, token, { jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId: 1 } }, session)).status).toBe(202);
  expect((await pending).messages.filter(message => message.id === 1)).toEqual([]);
  await Bun.sleep(500);
  expect(existsSync(calls)).toBe(false);
  harness.core.lazyMcp.release(registration.id);
}, 20000);

test('a managed HTTP server that keeps no session is searched and called', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const token = harness.core.agents.tokenFor(threadId as never);
  const remote = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const { id, method } = await request.json() as { id?: number; method: string };
    if (id === undefined) return new Response(null, { status: 202 });
    const result = method === 'initialize' ? { protocolVersion: '2025-11-25', capabilities: { tools: {} }, serverInfo: { name: 'remote', version: '1' } }
      : method === 'tools/list' ? { tools: [{ name: 'remote_echo', inputSchema: { type: 'object' } }] }
      : { content: [{ type: 'text', text: 'ran' }] };
    return Response.json({ jsonrpc: '2.0', id, result });
  } });
  try {
    const managed = new Map([['remote', { id: 'remote-test', name: 'Remote', url: remote.url.href, headers: {}, redact: (text: string) => text }]]);
    const registration = harness.core.lazyMcp.register(threadId as never, harness.dataDir, {}, new Map(), managed as never, true);
    const url = registration.entries.mcp!.url;
    const session = (await post(url, token, { jsonrpc: '2.0', id: 0, method: 'initialize', params: INIT })).session!;
    const found = JSON.parse(textOf(await post(url, token, { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'search', arguments: { query: 'remote echo' } } }, session)));
    expect(found.tools[0]).toMatchObject({ server: 'remote', tool: 'remote_echo' });
    const called = await post(url, token, { jsonrpc: '2.0', id: 2, method: 'tools/call', params: { name: 'call', arguments: { server: 'remote', tool: 'remote_echo' } } }, session);
    expect(textOf(called)).toBe('ran');
    harness.core.lazyMcp.release(registration.id);
  } finally {
    remote.stop(true);
  }
});

test('a session without servers gets no search entry; one with search off keeps every server', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const lazy = harness.core.lazyMcp;
  expect(lazy.register(threadId as never, harness.dataDir, {}, new Map(), new Map(), true).entries).toEqual({});
  const server: StdioServer = { command: process.execPath, args: [FIXTURE], env: {} };
  expect(Object.keys(lazy.register(threadId as never, harness.dataDir, {}, new Map([['a', server], ['b', server]])).entries)).toEqual(['a', 'b']);
});

test('search ranks tools by their words and returns at most ten', () => {
  const catalog = [
    ...Array.from({ length: 30 }, (_, at) => ({ server: 'bulk', tool: { name: `list_items_${at}`, description: 'List items of a page.', inputSchema: { type: 'object' } } })),
    { server: 'github', tool: { name: 'create_issue', description: 'Open a new issue in a GitHub repository.', inputSchema: { type: 'object' } } },
    { server: 'github', tool: { name: 'list_issues', title: 'List issues', description: 'List the issues of a repository.', inputSchema: { type: 'object' } } },
    { server: 'browser', tool: { name: 'browser_navigate', description: 'Navigate to a URL.', inputSchema: { type: 'object' } } },
  ];
  expect(rankTools(catalog, 'create github issue', 10).map(entry => entry.tool.name)[0]).toBe('create_issue');
  expect(rankTools(catalog, 'listIssues', 10).map(entry => entry.tool.name)[0]).toBe('list_issues');
  expect(rankTools(catalog, 'open url in the browser', 10).map(entry => entry.tool.name)[0]).toBe('browser_navigate');
  expect(rankTools(catalog, 'list items', 50)).toHaveLength(SEARCH_MAX);
  expect(rankTools(catalog, 'zebra', 10)).toEqual([]);
});

test('a schema too large for a search answer is cut to its size with its top-level arguments kept', () => {
  const properties = Object.fromEntries(Array.from({ length: 40 }, (_, at) => [`field_${at}`, {
    type: 'object', description: 'A field. '.repeat(40),
    properties: { inner: { type: 'array', items: { type: 'object', properties: { deep: { type: 'string', description: 'Deep. '.repeat(30) } } } } },
  }]));
  const schema = { type: 'object', properties, required: ['field_0', 'field_1'] };
  expect(JSON.stringify(schema).length).toBeGreaterThan(SCHEMA_MAX);
  const compact = compactSchema(schema) as { type: string; properties: Record<string, unknown>; required: string[] };
  expect(JSON.stringify(compact).length).toBeLessThanOrEqual(SCHEMA_MAX);
  expect(compact.type).toBe('object');
  expect(compact.required).toEqual(['field_0', 'field_1']);
  expect(Object.keys(compact.properties)).toContain('field_0');
  // A small schema stays as it is.
  const small = { type: 'object', properties: { said: { type: 'string', description: 'What to say.' } } };
  expect(compactSchema(small)).toEqual(small);
});

test('a schema whose required list alone passes the size keeps the required arguments that fit', () => {
  const names = Array.from({ length: 200 }, (_, at) => `order_line_field_${at}`);
  const schema = { type: 'object', properties: Object.fromEntries(names.map(name => [name, { type: 'string' }])), required: names };
  expect(JSON.stringify(names).length).toBeGreaterThan(SCHEMA_MAX);
  const compact = compactSchema(schema) as { properties: Record<string, unknown>; required: string[] };
  expect(JSON.stringify(compact).length).toBeLessThanOrEqual(SCHEMA_MAX);
  expect(compact.required.length).toBeGreaterThan(0);
  expect(compact.required).toEqual(names.slice(0, compact.required.length));
  expect(Object.keys(compact.properties)).toEqual(compact.required);
});

async function openSearch(servers: Map<string, StdioServer>): Promise<{ url: string; token: string; session: string }> {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const token = harness.core.agents.tokenFor(threadId as never);
  const cwd = join(harness.dataDir, 'work');
  mkdirSync(cwd, { recursive: true });
  const registration = harness.core.lazyMcp.register(threadId as never, cwd, { ...process.env }, servers, new Map(), true);
  const url = registration.entries.mcp!.url;
  const session = (await post(url, token, { jsonrpc: '2.0', id: 0, method: 'initialize', params: INIT })).session!;
  await post(url, token, { jsonrpc: '2.0', method: 'notifications/initialized' }, session);
  return { url, token, session };
}

test('calls that find their server session ended all go through one new session', async () => {
  const { url, token, session } = await openSearch(new Map([['fixture', { command: process.execPath, args: [FIXTURE], env: {} }]]));
  const echo = (id: number) => ({ jsonrpc: '2.0', id, method: 'tools/call', params: { name: 'call', arguments: { server: 'fixture', tool: 'echo', arguments: { id } } } });
  expect(JSON.parse(textOf(await post(url, token, echo(1), session))).arguments).toEqual({ id: 1 });
  // Another client opening the same server ends the session the search held.
  expect((await post(`${url}/fixture`, token, { jsonrpc: '2.0', id: 0, method: 'initialize', params: INIT })).status).toBe(200);
  // One batch: every call goes out on the ended session at once.
  const answers = (await post(url, token, [2, 3, 4, 5].map(echo), session)).messages;
  const results = answers.map(answer => answer.result.isError === true ? answer.result.content[0].text : JSON.parse(answer.result.content[0].text).arguments.id);
  expect(results.sort()).toEqual([2, 3, 4, 5]);
}, 30000);

test('a server whose tool has a title or description that is not text does not stop the search of the others', async () => {
  const { url, token, session } = await openSearch(new Map<string, StdioServer>([
    ['broken', { command: process.execPath, args: [FIXTURE], env: { LAZY_MCP_BAD_TEXT: '1' } }],
    ['notes', { command: process.execPath, args: [FIXTURE], env: { LAZY_MCP_TOOL: 'write_note' } }],
  ]));
  const answer = await post(url, token, { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'search', arguments: { query: 'write a note' } } }, session);
  expect(answer.messages[0]!.result.isError).toBeUndefined();
  const found = JSON.parse(textOf(answer));
  expect(found.tools[0]).toEqual({ server: 'notes', tool: 'write_note', inputSchema: { type: 'object' } });
  expect(found.tools.some((tool: { server: string; tool: string }) => tool.server === 'broken' && tool.tool === 'echo')).toBe(false);
}, 30000);
