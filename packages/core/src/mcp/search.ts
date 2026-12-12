/*
 * The user's MCP tools behind two tools, for agents that send every tool
 * definition with each model request.
 *
 * Claude Code, Codex, Muse, OpenCode 2, Vibe, Grok and Antigravity keep MCP
 * tools out of their requests and find them with a search of their own. Other
 * agents do not: on 2026-12-11, OpenCode 1.19.6 given five common servers (120
 * tools) sent 39,061 more tokens in its first request than without them
 * (docs/internals/mcp.md). Such an agent gets this one server in place of the
 * user's servers. `search` finds tools by words and answers at most ten, each
 * with its argument schema; `call` runs one by its server and name.
 *
 * Both go through the same lazy route as a direct call, with the token the
 * agent itself presented: the same thread checks, cached lists, lazy starts,
 * proxies, redaction and results. A server's own requests during a call reach
 * the agent, and its answers the server.
 */
import { randomUUID } from 'node:crypto';
import { readMcpEvents, mcpEventData } from './http.ts';
import { EventStream, failure, isRecord, isRequest, json, type Id, type McpMessage } from './stream.ts';

/** At most this many tools in one search answer. */
export const SEARCH_MAX = 10;
/** The longest argument schema a search answer carries, in characters of JSON; a longer one is shortened. */
export const SCHEMA_MAX = 4_000;
/** The longest tool description a search answer carries. */
const DESCRIPTION_MAX = 1_000;
/** The longest instructions of a server a search answer carries, once per server. */
const INSTRUCTIONS_MAX = 2_000;
/** When nothing matches, the tool names the answer lists instead, in characters. */
const NAMES_MAX = 4_000;
const LATEST_PROTOCOL = '2025-11-25';

/** One registration as the search sees it: where its servers are and which ones it has now. */
export interface SearchTarget { id: string; servers(): string[] }
/** A request to one of the registration's servers: `LazyMcp.http`. */
export type InnerRoute = (request: Request, path: string) => Promise<Response>;

export interface CatalogTool { name: string; title?: string; description?: string; inputSchema?: unknown }
export interface CatalogEntry { server: string; tool: CatalogTool }

/** A session with one real server, opened by the search for the agent. */
/** A server that keeps no session (`session` null) gets no session header and no `DELETE`. */
interface Inner { session: string | null; protocol: string | null; instructions?: string }

interface Gateway {
  id: string;
  target: SearchTarget;
  authorization: string;
  clientInit: Record<string, unknown>;
  inner: Map<string, Promise<Inner>>;
  listeners: Set<EventStream>;
  calls: Set<EventStream>;
  /** What a server asked during a call, by the id the agent got: where the agent's answer goes. */
  asked: Map<Id, { server: string; id: Id }>;
  /** Calls under way, by the agent's id: what its cancel reaches. */
  running: Map<Id, { server: string; id: Id; stop(): void }>;
  /** The servers whose own instructions a search answer already carried. */
  told: Set<string>;
}

class InnerError extends Error {
  constructor(message: string, readonly status: number) { super(message); }
}

export class ToolSearch {
  readonly #route: InnerRoute;
  readonly #gateways = new Map<string, Gateway>();
  #ids = 0;

  constructor(route: InnerRoute) { this.#route = route; }

  /** The registration ended: so do the searches of its sessions. */
  release(targetId: string): void {
    for (const gateway of [...this.#gateways.values()]) if (gateway.target.id === targetId) this.#close(gateway);
  }

  /** A request to the search of `target`, its token already checked by the lazy route. */
  async http(request: Request, target: SearchTarget): Promise<Response> {
    if (request.method === 'POST') return this.#post(request, target);
    const gateway = this.#gateway(request, target);
    if (request.method === 'GET') {
      if (gateway === null) return new Response('unknown or ended MCP session', { status: 404 });
      const stream = new EventStream({ 'mcp-session-id': gateway.id });
      gateway.listeners.add(stream);
      stream.onClose = () => gateway.listeners.delete(stream);
      return stream.response;
    }
    if (request.method === 'DELETE') {
      if (gateway !== null) {
        this.#close(gateway);
        for (const [server, inner] of gateway.inner) {
          void inner.then(({ session }) => session === null ? null : this.#send(gateway, server, null, { session, protocol: null }, 'DELETE')).catch(() => undefined);
        }
      }
      return new Response(null, { status: 204 });
    }
    return new Response('method not allowed', { status: 405, headers: { allow: 'GET, POST, DELETE' } });
  }

  #gateway(request: Request, target: SearchTarget): Gateway | null {
    const id = request.headers.get('mcp-session-id');
    const gateway = id === null ? undefined : this.#gateways.get(id);
    return gateway !== undefined && gateway.target.id === target.id ? gateway : null;
  }

  #close(gateway: Gateway): void {
    this.#gateways.delete(gateway.id);
    for (const call of gateway.running.values()) call.stop();
    for (const stream of [...gateway.listeners, ...gateway.calls]) stream.end();
  }

  async #post(request: Request, target: SearchTarget): Promise<Response> {
    let body: unknown;
    try { body = await request.json(); } catch { return json(failure(null, -32700, 'the body is not JSON'), 400); }
    const messages = (Array.isArray(body) ? body : [body]).filter(isRecord) as McpMessage[];
    if (messages.length === 0) return json(failure(null, -32600, 'expected a JSON-RPC message'), 400);

    const init = messages.find(message => message.method === 'initialize');
    if (init !== undefined) {
      const clientInit = isRecord(init.params) ? init.params : {};
      const gateway: Gateway = {
        id: randomUUID(), target, authorization: request.headers.get('authorization') ?? '', clientInit,
        inner: new Map(), listeners: new Set(), calls: new Set(), asked: new Map(), running: new Map(), told: new Set(),
      };
      this.#gateways.set(gateway.id, gateway);
      const protocolVersion = typeof clientInit.protocolVersion === 'string' ? clientInit.protocolVersion : LATEST_PROTOCOL;
      return json({ jsonrpc: '2.0', id: init.id, result: {
        protocolVersion,
        capabilities: { tools: {} },
        serverInfo: { name: 'boite-mcp-search', version: '1.0.0' },
        instructions: `The tools of the MCP servers ${serverList(target)}. Find them by words with search, then run one with call.`,
      } }, 200, { 'mcp-session-id': gateway.id });
    }
    if (messages.length === 1 && messages[0]!.method === 'server/discover') return json(failure(messages[0]!.id, -32601, 'Method not found'));

    const gateway = this.#gateway(request, target);
    if (gateway === null) return json(failure(null, -32001, 'unknown or ended MCP session'), 404);
    for (const message of messages) if (!isRequest(message)) await this.#fromClient(gateway, message);
    const requests = messages.filter(isRequest);
    if (requests.length === 0) return new Response(null, { status: 202 });

    const headers = { 'mcp-session-id': gateway.id };
    const calls = requests.filter(message => message.method === 'tools/call');
    const answers = requests.filter(message => message.method !== 'tools/call').map(message => this.#answer(gateway, message));
    if (calls.length === 0) return json(Array.isArray(body) ? answers : answers[0], 200, headers);

    // A search can wait on a server's first start, a call on the tool: an event stream with keepalives.
    const stream = new EventStream(headers);
    gateway.calls.add(stream);
    stream.onClose = () => gateway.calls.delete(stream);
    for (const answer of answers) stream.send(answer);
    stream.owed = calls.length;
    for (const message of calls) void this.#toolCall(gateway, message, stream);
    return stream.response;
  }

  #answer(gateway: Gateway, message: McpMessage): McpMessage {
    const id = message.id!;
    if (message.method === 'ping' || message.method === 'logging/setLevel') return { jsonrpc: '2.0', id, result: {} };
    if (message.method === 'tools/list') return { jsonrpc: '2.0', id, result: { tools: searchTools(gateway.target) } };
    return failure(id, -32601, 'Method not found');
  }

  /** A notification, or the agent's answer to a server's request. */
  async #fromClient(gateway: Gateway, message: McpMessage): Promise<void> {
    const requestId = message.params?.requestId;
    if (message.method === 'notifications/cancelled' && (typeof requestId === 'string' || typeof requestId === 'number')) {
      gateway.running.get(requestId)?.stop();
      return;
    }
    if (message.method !== undefined || message.id === undefined || message.id === null) return;
    const asked = gateway.asked.get(message.id);
    if (asked === undefined) return;
    gateway.asked.delete(message.id);
    const inner = await gateway.inner.get(asked.server)?.catch(() => undefined);
    if (inner === undefined) return;
    await this.#send(gateway, asked.server, { ...message, id: asked.id }, inner).catch(() => undefined);
  }

  async #toolCall(gateway: Gateway, message: McpMessage, stream: EventStream): Promise<void> {
    const params = message.params ?? {};
    const args = isRecord(params.arguments) ? params.arguments : {};
    try {
      if (params.name === 'search') stream.send({ jsonrpc: '2.0', id: message.id!, result: await this.#search(gateway, args) });
      else if (params.name === 'call') {
        const answer = await this.#call(gateway, message, args, stream);
        if (answer !== null) stream.send(answer);
      } else stream.send(failure(message.id, -32602, `Unknown tool: ${String(params.name)}`));
    } catch (error) {
      stream.send({ jsonrpc: '2.0', id: message.id!, result: toolError(error instanceof Error ? error.message : String(error)) });
    }
    stream.settle();
  }

  async #search(gateway: Gateway, args: Record<string, unknown>): Promise<Record<string, unknown>> {
    const query = typeof args.query === 'string' ? args.query.trim() : '';
    if (query === '') return toolError('search needs words in `query`, such as "create issue" or "navigate".');
    const limit = typeof args.limit === 'number' && args.limit >= 1 ? Math.floor(args.limit) : SEARCH_MAX;
    const catalog: CatalogEntry[] = [];
    const unavailable: Record<string, string> = {};
    const names = gateway.target.servers();
    const listed = await Promise.all(names.map(server => this.#tools(gateway, server).then(tools => ({ server, tools }), (error: unknown) => ({ server, error }))));
    for (const item of listed) {
      if ('error' in item) unavailable[item.server] = item.error instanceof Error ? item.error.message : String(item.error);
      else for (const tool of item.tools) catalog.push({ server: item.server, tool });
    }
    const found = rankTools(catalog, query, limit).map(({ server, tool }) => {
      const schema = tool.inputSchema ?? { type: 'object' };
      const compact = compactSchema(schema);
      return {
        server, tool: tool.name,
        ...(tool.title ? { title: tool.title } : {}),
        ...(tool.description ? { description: cut(tool.description, DESCRIPTION_MAX) } : {}),
        inputSchema: compact,
        ...(compact === schema ? {} : { schemaShortened: true }),
      };
    });
    const answer: Record<string, unknown> = { tools: found };
    if (found.length === 0) answer.servers = toolNames(catalog);
    // What a server tells its clients at the handshake comes with the first answer that names that server.
    const instructions: Record<string, string> = {};
    for (const server of new Set(found.map(tool => tool.server))) {
      if (gateway.told.has(server)) continue;
      // Taken before the wait, so a search running beside this one does not give them too.
      gateway.told.add(server);
      const text = (await gateway.inner.get(server)?.catch(() => undefined))?.instructions;
      if (text === undefined || text.trim() === '') {
        gateway.told.delete(server);
        continue;
      }
      instructions[server] = cut(text, INSTRUCTIONS_MAX);
    }
    if (Object.keys(instructions).length > 0) answer.instructions = instructions;
    if (Object.keys(unavailable).length > 0) answer.unavailable = unavailable;
    return { content: [{ type: 'text', text: JSON.stringify(answer) }] };
  }

  /** Every tool of one server, through its lazy session: its cached list while it does not run. */
  async #tools(gateway: Gateway, server: string): Promise<CatalogTool[]> {
    const tools: CatalogTool[] = [];
    let cursor: unknown;
    for (let page = 0; page < 100; page += 1) {
      const answer = await this.#request(gateway, server, 'tools/list', cursor === undefined ? {} : { cursor });
      if (answer.error !== undefined) throw new Error(answer.error.message);
      const result = isRecord(answer.result) ? answer.result : {};
      for (const tool of Array.isArray(result.tools) ? result.tools : []) {
        // A title or description that is not text is left out, so it cannot break the ranking of every server.
        if (isRecord(tool) && typeof tool.name === 'string') {
          tools.push({
            name: tool.name,
            ...(typeof tool.title === 'string' ? { title: tool.title } : {}),
            ...(typeof tool.description === 'string' ? { description: tool.description } : {}),
            ...('inputSchema' in tool ? { inputSchema: tool.inputSchema } : {}),
          });
        }
      }
      cursor = result.nextCursor;
      if (typeof cursor !== 'string' || cursor === '') break;
    }
    return tools;
  }

  /** The agent's call, as a `tools/call` of the named server: its answer as that server gives it, or null once cancelled. */
  async #call(gateway: Gateway, message: McpMessage, args: Record<string, unknown>, stream: EventStream): Promise<McpMessage | null> {
    const server = typeof args.server === 'string' ? args.server : '';
    const tool = typeof args.tool === 'string' ? args.tool : '';
    if (!gateway.target.servers().includes(server)) {
      return { jsonrpc: '2.0', id: message.id!, result: toolError(`No MCP server named "${server}" in this session; servers: ${serverList(gateway.target)}. Find a tool and its server with search.`) };
    }
    if (tool === '') return { jsonrpc: '2.0', id: message.id!, result: toolError('call needs the tool name in `tool`, as search gave it.') };
    const meta = isRecord(message.params?._meta) ? { _meta: message.params._meta } : {};
    const inner = ++this.#ids;
    const stopped = new AbortController();
    const running = { server, id: inner, stop: () => stopped.abort() };
    gateway.running.set(message.id!, running);
    try {
      const answer = await this.#request(gateway, server, 'tools/call', { name: tool, arguments: isRecord(args.arguments) ? args.arguments : {}, ...meta }, stream, inner, stopped.signal);
      return stopped.signal.aborted ? null : { ...answer, id: message.id! };
    } catch (error) {
      if (stopped.signal.aborted) {
        const opened = await gateway.inner.get(server)?.catch(() => undefined);
        if (opened !== undefined) await this.#send(gateway, server, { jsonrpc: '2.0', method: 'notifications/cancelled', params: { requestId: inner } }, opened).catch(() => undefined);
        return null;
      }
      throw error;
    } finally {
      gateway.running.delete(message.id!);
    }
  }

  /** One request to a server of the registration, opening its session first; a session the server ended opens again once. */
  async #request(gateway: Gateway, server: string, method: string, params: Record<string, unknown>, stream: EventStream | null = null, id = ++this.#ids, signal?: AbortSignal): Promise<McpMessage> {
    for (let attempt = 0; ; attempt += 1) {
      const opening = this.#open(gateway, server);
      const inner = await opening;
      // A call cancelled while its server started never reaches it.
      signal?.throwIfAborted();
      try {
        const answer = await this.#send(gateway, server, { jsonrpc: '2.0', id, method, params }, inner, 'POST', stream, signal);
        if (answer === null) throw new Error(`the MCP server ${server} gave no answer`);
        return answer;
      } catch (error) {
        if (attempt > 0 || !(error instanceof InnerError) || error.status !== 404 || signal?.aborted) throw error;
        // Calls that met the same ended session open one new session, not one each.
        if (gateway.inner.get(server) === opening) gateway.inner.delete(server);
      }
    }
  }

  #open(gateway: Gateway, server: string): Promise<Inner> {
    let opening = gateway.inner.get(server);
    if (opening === undefined) {
      opening = (async () => {
        const id = ++this.#ids;
        const response = await this.#fetch(gateway, server, 'POST', { jsonrpc: '2.0', id, method: 'initialize', params: gateway.clientInit }, null);
        const session = response.headers.get('mcp-session-id');
        const answer = await this.#read(gateway, server, response, id, null);
        if (answer?.error !== undefined) throw new Error(answer.error.message);
        const result = isRecord(answer?.result) ? answer.result : {};
        const inner: Inner = {
          session, protocol: typeof result.protocolVersion === 'string' ? result.protocolVersion : null,
          ...(typeof result.instructions === 'string' ? { instructions: result.instructions } : {}),
        };
        await this.#send(gateway, server, { jsonrpc: '2.0', method: 'notifications/initialized' }, inner);
        return inner;
      })();
      gateway.inner.set(server, opening);
      opening.catch(() => { if (gateway.inner.get(server) === opening) gateway.inner.delete(server); });
    }
    return opening;
  }

  /** A message to an open session; for a request, its answer. */
  async #send(gateway: Gateway, server: string, message: McpMessage | null, inner: Inner, method = 'POST', stream: EventStream | null = null, signal?: AbortSignal): Promise<McpMessage | null> {
    const response = await this.#fetch(gateway, server, method, message, inner, signal);
    if (message === null || !isRequest(message)) {
      await response.body?.cancel();
      return null;
    }
    return this.#read(gateway, server, response, message.id!, stream, signal);
  }

  #fetch(gateway: Gateway, server: string, method: string, message: McpMessage | null, inner: Inner | null, signal?: AbortSignal): Promise<Response> {
    const headers = new Headers({ authorization: gateway.authorization, accept: 'application/json, text/event-stream' });
    if (message !== null) headers.set('content-type', 'application/json');
    if (inner?.session) headers.set('mcp-session-id', inner.session);
    if (inner?.protocol) headers.set('mcp-protocol-version', inner.protocol);
    const request = new Request('http://127.0.0.1/', { method, headers, ...(message === null ? {} : { body: JSON.stringify(message) }), ...(signal ? { signal } : {}) });
    return this.#route(request, `${gateway.target.id}/${encodeURIComponent(server)}`);
  }

  /** The answer to `id` in a response, relaying what the server says meanwhile to the agent. */
  async #read(gateway: Gateway, server: string, response: Response, id: Id, stream: EventStream | null, signal?: AbortSignal): Promise<McpMessage | null> {
    if (!response.ok) {
      const text = (await response.text().catch(() => '')).slice(0, 500);
      throw new InnerError(text || `the MCP server ${server} answered ${response.status}`, response.status);
    }
    if (response.status === 202 || response.body === null) return null;
    if (!(response.headers.get('content-type') ?? '').includes('text/event-stream')) {
      const body: unknown = await response.json();
      const found = (Array.isArray(body) ? body : [body]).find(item => isRecord(item) && item.id === id && item.method === undefined);
      return (found as McpMessage | undefined) ?? null;
    }
    const reader = readMcpEvents(response.body).getReader();
    const stop = () => { void reader.cancel().catch(() => undefined); };
    signal?.addEventListener('abort', stop, { once: true });
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        const data = mcpEventData(value);
        if (data === undefined || data === '') continue;
        let message: unknown;
        try { message = JSON.parse(data); } catch { continue; }
        if (!isRecord(message)) continue;
        if (message.method === undefined && message.id === id) return message as McpMessage;
        this.#relay(gateway, server, message as McpMessage, stream);
      }
    } finally {
      signal?.removeEventListener('abort', stop);
      stop();
    }
    if (signal?.aborted) throw new Error('cancelled');
    throw new Error(`the MCP server ${server} ended the call without an answer`);
  }

  /** A server's notification goes with the call; its request to the agent's stream, its answer back to the server. */
  #relay(gateway: Gateway, server: string, message: McpMessage, stream: EventStream | null): void {
    if (typeof message.method !== 'string') return;
    if (message.id === undefined || message.id === null) {
      if (stream !== null && !stream.closed) stream.send(message);
      return;
    }
    const id = `search-${++this.#ids}`;
    gateway.asked.set(id, { server, id: message.id });
    const target = [...gateway.listeners].find(open => !open.closed) ?? (stream !== null && !stream.closed ? stream : undefined);
    if (target !== undefined) { target.send({ ...message, id }); return; }
    gateway.asked.delete(id);
    void gateway.inner.get(server)?.then(inner => this.#send(gateway, server, failure(message.id, -32601, 'the client has no stream open for server requests'), inner)).catch(() => undefined);
  }
}

function serverList(target: SearchTarget): string {
  return target.servers().join(', ');
}

function searchTools(target: SearchTarget): Record<string, unknown>[] {
  const servers = serverList(target);
  return [
    {
      name: 'search',
      title: 'Search MCP tools',
      description: `Find tools of the MCP servers ${servers} by words, such as "create issue" or "take screenshot". Answers at most ${SEARCH_MAX} tools, each with its server, name, description and argument schema. Run one with call.`,
      inputSchema: {
        type: 'object',
        properties: {
          query: { type: 'string', description: 'Words about what the tool does, or its name.' },
          limit: { type: 'integer', minimum: 1, maximum: SEARCH_MAX, description: `How many tools at most, ${SEARCH_MAX} by default.` },
        },
        required: ['query'],
      },
      annotations: { readOnlyHint: true, openWorldHint: false },
    },
    {
      name: 'call',
      title: 'Call an MCP tool',
      description: `Run a tool that search found, on its MCP server (${servers}), with arguments that follow its schema. Answers what the tool answers.`,
      inputSchema: {
        type: 'object',
        properties: {
          server: { type: 'string', description: 'The server search gave for the tool.' },
          tool: { type: 'string', description: 'The tool name search gave.' },
          arguments: { type: 'object', description: 'The tool arguments, following its schema.' },
        },
        required: ['server', 'tool'],
      },
    },
  ];
}

function toolError(text: string): Record<string, unknown> {
  return { content: [{ type: 'text', text }], isError: true };
}

function cut(text: string, max: number): string {
  return text.length <= max ? text : `${text.slice(0, max - 3)}...`;
}

/** Each server's tool names, for an agent whose words found nothing, within NAMES_MAX characters. */
function toolNames(catalog: CatalogEntry[]): Record<string, string[]> {
  const names: Record<string, string[]> = {};
  let size = 0;
  for (const { server, tool } of catalog) {
    size += tool.name.length + 3;
    if (size > NAMES_MAX) break;
    (names[server] ??= []).push(tool.name);
  }
  return names;
}

/** Lowercase words, camelCase and snake_case split, a plural `s` dropped. */
function words(text: string): string[] {
  return text
    .replace(/([\p{Ll}\p{N}])(\p{Lu})/gu, '$1 $2')
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(word => word !== '')
    .map(word => (word.length > 3 && word.endsWith('s') && !word.endsWith('ss') ? word.slice(0, -1) : word));
}

/**
 * The tools that best match the query's words, best first, at most `limit`
 * and SEARCH_MAX. A word in the tool's name counts most, then in its server
 * or title, then in its description; a word that starts a longer one counts
 * half; a word many tools share counts less.
 */
export function rankTools<T extends CatalogEntry>(catalog: T[], query: string, limit: number): T[] {
  const asked = [...new Set(words(query))];
  if (asked.length === 0) return [];
  const fields = catalog.map(({ server, tool }) => [
    { weight: 3, words: new Set(words(tool.name)) },
    { weight: 2, words: new Set(words(server)) },
    { weight: 2, words: new Set(words(tool.title ?? '')) },
    { weight: 1, words: new Set(words(tool.description ?? '')) },
  ]);
  const match = (word: string, set: Set<string>): number => {
    if (set.has(word)) return 1;
    if (word.length < 3) return 0;
    for (const other of set) if (other.startsWith(word)) return 0.5;
    return 0;
  };
  const best = asked.map(word => fields.map(tool => Math.max(...tool.map(field => field.weight * match(word, field.words)))));
  const scored = catalog.map((entry, at) => {
    let score = 0;
    let matched = 0;
    asked.forEach((_, w) => {
      const value = best[w]![at]!;
      if (value === 0) return;
      const shared = best[w]!.filter(other => other > 0).length;
      score += value * Math.log(1 + catalog.length / shared);
      matched += 1;
    });
    return { entry, at, score: score * (0.5 + 0.5 * matched / asked.length) };
  });
  return scored
    .filter(item => item.score > 0)
    .sort((a, b) => b.score - a.score || a.at - b.at)
    .slice(0, Math.max(1, Math.min(limit, SEARCH_MAX)))
    .map(item => item.entry);
}

/**
 * A schema within SCHEMA_MAX characters of JSON: unchanged when it fits;
 * else its descriptions shortened, then the nested ones dropped, then each
 * top-level argument cut to its type and a short description, then to its
 * type, then the arguments that fit, the required ones first.
 */
export function compactSchema(schema: unknown): unknown {
  const fits = (value: unknown) => JSON.stringify(value).length <= SCHEMA_MAX;
  if (fits(schema) || !isRecord(schema)) return schema;
  const steps: ((value: Record<string, unknown>) => Record<string, unknown>)[] = [
    value => mapDescriptions(value, 0, (text, depth) => cut(text, depth <= 1 ? 300 : 120)),
    value => mapDescriptions(value, 0, (text, depth) => (depth <= 1 ? cut(text, 200) : undefined)),
    value => topLevel(value, property => ({ ...typeOf(property), ...(typeof property.description === 'string' ? { description: cut(property.description, 100) } : {}) })),
    value => topLevel(value, property => typeOf(property)),
  ];
  for (const step of steps) {
    const smaller = step(schema);
    if (fits(smaller)) return smaller;
  }
  const all = isRecord(schema.properties) ? schema.properties : {};
  const required = Array.isArray(schema.required) ? schema.required.filter((name): name is string => typeof name === 'string') : undefined;
  const properties: Record<string, unknown> = {};
  const kept: string[] = [];
  const shell = { type: 'object', properties, ...(required ? { required: kept } : {}) };
  for (const name of new Set([...(required ?? []), ...Object.keys(all)])) {
    const isRequired = required?.includes(name) === true;
    if (isRequired) kept.push(name);
    if (name in all) properties[name] = isRecord(all[name]) ? typeOf(all[name]) : {};
    if (!fits(shell)) {
      delete properties[name];
      if (isRequired) kept.pop();
      break;
    }
  }
  return shell;
}

/** Every `description` of a schema through `change`, by its depth in arguments; undefined drops it. */
function mapDescriptions(value: unknown, depth: number, change: (text: string, depth: number) => string | undefined): any {
  if (Array.isArray(value)) return value.map(item => mapDescriptions(item, depth, change));
  if (!isRecord(value)) return value;
  const out: Record<string, unknown> = {};
  for (const [key, item] of Object.entries(value)) {
    if (key === 'description' && typeof item === 'string') {
      const changed = change(item, depth);
      if (changed !== undefined) out[key] = changed;
    } else if (key === 'properties' && isRecord(item)) {
      out[key] = Object.fromEntries(Object.entries(item).map(([name, property]) => [name, mapDescriptions(property, depth + 1, change)]));
    } else if (key === 'examples') continue;
    else out[key] = mapDescriptions(item, depth + 1, change);
  }
  return out;
}

function topLevel(schema: Record<string, unknown>, each: (property: Record<string, unknown>) => Record<string, unknown>): Record<string, unknown> {
  const properties = isRecord(schema.properties) ? schema.properties : {};
  return {
    type: schema.type ?? 'object',
    properties: Object.fromEntries(Object.entries(properties).map(([name, property]) => [name, isRecord(property) ? each(property) : {}])),
    ...(Array.isArray(schema.required) ? { required: schema.required } : {}),
  };
}

function typeOf(property: Record<string, unknown>): Record<string, unknown> {
  return {
    ...(property.type !== undefined ? { type: property.type } : {}),
    ...(Array.isArray(property.enum) && JSON.stringify(property.enum).length <= 200 ? { enum: property.enum } : {}),
  };
}
