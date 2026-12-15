/*
 * macOS: the ChatGPT app's own `codex app-server`, spoken to over stdio as
 * JSON-RPC lines, with the signed `SkyComputerUseClient mcp` as its one MCP
 * server. The core starts an ephemeral thread and calls the broker's tools
 * with `mcpServer/tool/call`; no model turn ever runs, and any `turn/` or
 * `item/` notification ends the session as a failure. The broker's requests
 * to use an app arrive as `mcpServer/elicitation/request` and go to `approve`,
 * which is the conversation's permission card. The process is started by the
 * caller through the process registry (service.ts), in a temporary
 * CODEX_HOME holding no credentials.
 *
 * Ported from codex-computer-use-mcp (https://github.com/jellyfish-p/codex-computer-use-mcp,
 * a fork of https://github.com/tmustier/codex-computer-use-mcp), `src/direct-broker.ts`
 * (`buildDirectAppServerArgs`, `buildBrokerEnv`, `createOfficialDirectToolSession`).
 * MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
 * Boite checks the messages by hand instead of with zod, starts and stops the
 * process through its registry, and ends the broker's turn when the agent's
 * turn ends instead of only at close.
 */
import { randomUUID } from 'node:crypto';

/** The started app-server, as the session needs it. */
export interface BrokerProcess {
  write(line: string): void;
  closeInput(): void;
  stdout: ReadableStream<Uint8Array>;
  stderr: ReadableStream<Uint8Array>;
  exited: Promise<number | null>;
  /** Stops it and what it started (the registry's tree stop). */
  stop(): Promise<void>;
}

/** One request of the broker to use an app, for the permission card. */
export interface ApprovalRequest {
  message: string;
  toolTitle: string | null;
  toolParams: unknown;
}

/** true: the owner allowed it. A refusal reason: declined, unanswered or no card could be shown. */
export type Approve = (request: ApprovalRequest) => Promise<true | string>;

/** What a broker tool answered, MCP-shaped. */
export interface BrokerToolResult {
  content: Record<string, unknown>[];
  structuredContent?: unknown;
  isError: boolean;
}

/** One running broker, macOS app-server or Windows helper host. */
export interface Broker {
  call(tool: string, args: Record<string, unknown>, approve: Approve, timeoutMs: number): Promise<BrokerToolResult>;
  /** Ends the broker's turn: the cursor or overlay goes, input is the user's again. The next call starts a new one. */
  endTurn(): Promise<void>;
  /** Ends the turn when one runs, then stops every process. Safe to call twice. */
  close(): Promise<void>;
  /** Resolves with the reason once the broker can take no more calls. */
  readonly ended: Promise<string>;
}

/** How long a reply may take apart from a tool call, which has its own bound. */
const INITIALIZE_TIMEOUT_MS = 15_000;
const THREAD_TIMEOUT_MS = 30_000;
const TURN_END_TIMEOUT_MS = 3_000;
/** The longest a broker tool may run inside the app-server: a card waits up to its own bound inside it. */
export const TOOL_TIMEOUT_SEC = 900;
const STDERR_KEPT = 16_384;

/**
 * `codex app-server --stdio` with every model, network and tool feature off
 * and one MCP server, the signed client. The provider points at a closed
 * local port, so even a turn started by mistake could reach no model.
 */
export function appServerArgs(workDir: string, clientPath: string, codexPath: string): string[] {
  const mcp = `{"computer-use" = { command = ${JSON.stringify(clientPath)}, args = ["mcp"], cwd = ${JSON.stringify(workDir)}, enabled = true, startup_timeout_sec = 30, tool_timeout_sec = ${TOOL_TIMEOUT_SEC}, env = { CODEX_CLI_PATH = ${JSON.stringify(codexPath)} } }}`;
  const provider = '{ name = "Direct dispatch disabled provider", base_url = "http://127.0.0.1:9/v1", wire_api = "responses", request_max_retries = 0, stream_max_retries = 0, supports_websockets = false, requires_openai_auth = false }';
  const settings = [
    'model_provider="direct_disabled"',
    'model="direct-disabled"',
    `model_providers.direct_disabled=${provider}`,
    'features.shell_tool=false',
    'features.unified_exec=false',
    'features.multi_agent=false',
    'features.memories=false',
    'memories.use_memories=false',
    'memories.generate_memories=false',
    'features.remote_plugin=false',
    'features.plugins=false',
    'features.remote_control=false',
    'features.hooks=false',
    'analytics.enabled=false',
    'otel.exporter="none"',
    'web_search="disabled"',
    'history.persistence="none"',
    `mcp_servers=${mcp}`,
    'plugins={}',
  ];
  return [...settings.flatMap(setting => ['-c', setting]), 'app-server', '--stdio'];
}

/** The app-server's whole environment: a private HOME and CODEX_HOME, a system PATH, and the locale. */
export function appServerEnv(codexHome: string, tempRoot: string, from: Record<string, string | undefined> = process.env): Record<string, string> {
  const env: Record<string, string> = {
    HOME: tempRoot,
    CODEX_HOME: codexHome,
    PATH: '/usr/bin:/bin:/usr/sbin:/sbin',
    TMPDIR: tempRoot,
    NO_COLOR: '1',
    CLICOLOR: '0',
  };
  for (const key of ['USER', 'LOGNAME', 'LANG', 'LC_ALL', 'LC_CTYPE', 'SHELL', 'TERM']) {
    const value = from[key];
    if (value) env[key] = value;
  }
  return env;
}

interface Waiter { resolve(value: unknown): void; reject(error: Error): void; timer: ReturnType<typeof setTimeout> }

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** What to accept a form with: the shortest approval it offers, never one that is remembered beyond the broker. */
export function acceptContent(schema: unknown): Record<string, unknown> {
  const properties = isObject(schema) && isObject(schema['properties']) ? schema['properties'] : {};
  const persist = isObject(properties['persist']) ? properties['persist']['enum'] : undefined;
  if (!Array.isArray(persist) || persist.length === 0) return {};
  return { persist: persist.includes('session') ? 'session' : persist.includes('once') ? 'once' : persist[0] };
}

export interface AppServerOptions {
  process: BrokerProcess;
  workDir: string;
  clientPath: string;
  /** CODEX_HOME for the client's `turn-ended`, where its `computer-use/` folder is. */
  componentHome: string;
  clientName: string;
  version: string;
}

/**
 * Starts the session: `initialize`, `initialized`, an ephemeral `thread/start`.
 * Rejects, with the process stopped, when any of it fails.
 */
export async function startAppServer(options: AppServerOptions): Promise<Broker> {
  const { process: proc } = options;
  let nextId = 1;
  let stderr = '';
  let threadId = '';
  let turnId = randomUUID();
  let turnUsed = false;
  let ending: string | null = null;
  let endTurnRunning: Promise<void> | null = null;
  let endFailure: string | null = null;
  let approve: Approve | null = null;
  let approvalRefusal: string | null = null;
  let callRunning = false;
  const pending = new Map<string, Waiter>();
  let markEnded!: (reason: string) => void;
  const ended = new Promise<string>(resolve => { markEnded = resolve; });

  const fail = (reason: string): void => {
    if (ending !== null) return;
    ending = reason;
    for (const waiter of pending.values()) { clearTimeout(waiter.timer); waiter.reject(new Error(reason)); }
    pending.clear();
    markEnded(reason);
    void proc.stop().catch(() => {});
  };
  const send = (message: unknown): void => {
    try { proc.write(`${JSON.stringify(message)}\n`); } catch (error) { fail(`the app-server's input closed: ${error instanceof Error ? error.message : String(error)}`); }
  };
  /** `fatal`: a late answer could still act on the screen, so a timeout ends the session. */
  const request = (method: string, params: unknown, timeoutMs: number, fatal = false): Promise<unknown> => {
    if (ending !== null) return Promise.reject(new Error(ending));
    const id = String(nextId++);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(id);
        const reason = `the app-server did not answer ${method} within ${Math.round(timeoutMs / 1000)} s`;
        reject(new Error(reason));
        if (fatal) fail(reason);
      }, timeoutMs);
      pending.set(id, { resolve, reject, timer });
      send({ method, id, params });
    });
  };

  const onElicitation = async (id: unknown, params: Record<string, unknown>): Promise<void> => {
    const meta = isObject(params['_meta']) ? params['_meta'] : {};
    let answer: unknown = { action: 'decline' };
    if (approve) {
      const decision = await approve({
        message: typeof params['message'] === 'string' && params['message'] ? params['message'] : 'Allow Codex Computer Use to use this app?',
        toolTitle: typeof meta['tool_title'] === 'string' ? meta['tool_title'] : null,
        toolParams: meta['tool_params'] ?? null,
      }).catch((error: unknown) => error instanceof Error ? error.message : String(error));
      if (decision === true) answer = { action: 'accept', content: acceptContent(params['requestedSchema']) };
      else approvalRefusal ??= decision;
    } else {
      approvalRefusal ??= 'the broker asked to use an app outside a command';
    }
    if (ending === null) send({ id, result: answer });
  };

  const onLine = (line: string): void => {
    if (line.trim() === '') return;
    let message: unknown;
    try { message = JSON.parse(line); } catch { fail('the app-server wrote a line that is not JSON'); return; }
    if (!isObject(message)) { fail('the app-server wrote a message that is not an object'); return; }
    const method = typeof message['method'] === 'string' ? message['method'] : null;
    if (method !== null && (method.startsWith('turn/') || method.startsWith('item/'))) {
      fail(`the app-server started model-turn activity (${method}), which Boite never asks for`);
      return;
    }
    const id = message['id'];
    const hasId = typeof id === 'string' || typeof id === 'number';
    if (hasId && method === null && ('result' in message || 'error' in message)) {
      const waiter = pending.get(String(id));
      if (!waiter) return;
      pending.delete(String(id));
      clearTimeout(waiter.timer);
      const error = message['error'];
      if (error !== undefined && error !== null) waiter.reject(new Error(`the app-server refused: ${isObject(error) && typeof error['message'] === 'string' ? error['message'] : 'unknown error'}`));
      else waiter.resolve(message['result'] ?? null);
      return;
    }
    if (hasId && method !== null) {
      if (method !== 'mcpServer/elicitation/request') {
        send({ id, error: { code: -32601, message: 'Unsupported server request' } });
        return;
      }
      void onElicitation(id, isObject(message['params']) ? message['params'] : {});
    }
    // Other notifications (startup, MCP status) carry nothing the session needs.
  };

  void (async () => {
    const decoder = new TextDecoder();
    let buffer = '';
    try {
      for await (const chunk of proc.stdout) {
        buffer += decoder.decode(chunk, { stream: true });
        for (let end = buffer.indexOf('\n'); end !== -1; end = buffer.indexOf('\n')) {
          onLine(buffer.slice(0, end));
          buffer = buffer.slice(end + 1);
        }
      }
    } catch { /* closed */ }
  })();
  void (async () => {
    const decoder = new TextDecoder();
    try {
      for await (const chunk of proc.stderr) if (stderr.length < STDERR_KEPT) stderr += decoder.decode(chunk, { stream: true }).slice(0, STDERR_KEPT - stderr.length);
    } catch { /* closed */ }
  })();
  void proc.exited.then(code => fail(`the app-server exited (code ${code ?? 'none'})${/authentication|bearer|token/i.test(stderr) ? ': it reported an authentication failure' : ''}`));

  const endTurn = (): Promise<void> => {
    if (!turnUsed || ending !== null) return endTurnRunning ?? Promise.resolve();
    turnUsed = false;
    // The client's own zero-turn command takes the cursor away: Codex runs it, with the sender identity the client trusts.
    endTurnRunning = request('command/exec', {
      command: [options.clientPath, 'turn-ended', JSON.stringify({ type: 'agent-turn-complete', 'thread-id': threadId, 'turn-id': turnId })],
      cwd: options.workDir,
      env: { CODEX_HOME: options.componentHome },
      sandboxPolicy: { type: 'dangerFullAccess' },
      timeoutMs: TURN_END_TIMEOUT_MS - 1_000,
    }, TURN_END_TIMEOUT_MS).then(result => {
      if (!isObject(result) || result['exitCode'] !== 0) throw new Error('turn-ended did not exit successfully');
      turnId = randomUUID();
      endFailure = null;
    }).catch((error: Error) => {
      endFailure = `command/exec failed to end the previous turn: ${error.message}`;
    }).finally(() => { endTurnRunning = null; });
    return endTurnRunning;
  };

  try {
    await request('initialize', {
      clientInfo: { name: options.clientName, title: 'Boite', version: options.version },
      capabilities: { mcpServerOpenaiFormElicitation: false },
    }, INITIALIZE_TIMEOUT_MS);
    send({ method: 'initialized' });
    const started = await request('thread/start', {
      cwd: options.workDir, approvalPolicy: 'never', sandbox: 'danger-full-access', ephemeral: true, serviceName: options.clientName,
    }, THREAD_TIMEOUT_MS);
    const thread = isObject(started) && isObject(started['thread']) ? started['thread'] : null;
    if (!thread || typeof thread['id'] !== 'string') throw new Error('the app-server started no thread');
    threadId = thread['id'];
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    fail(reason);
    await proc.stop().catch(() => {});
    throw new Error(`the Codex Computer Use broker did not start: ${reason}`);
  }

  return {
    ended,
    async call(tool, args, approveCall, timeoutMs) {
      if (ending !== null) throw new Error(ending);
      if (callRunning) throw new Error('another Codex Computer Use command of this conversation is still running');
      callRunning = true;
      try {
        if (endTurnRunning) await endTurnRunning;
        // Retry the same turn once before letting a new command act on the screen.
        if (endFailure !== null) {
          turnUsed = true;
          await endTurn();
          if (endFailure !== null) {
            fail(endFailure);
            throw new Error(endFailure);
          }
        }
        approve = approveCall;
        approvalRefusal = null;
        turnUsed = true;
        const raw = await request('mcpServer/tool/call', {
          threadId, server: 'computer-use', tool, arguments: args,
          _meta: { 'x-codex-turn-metadata': { thread_id: threadId, session_id: threadId, turn_id: turnId } },
        }, timeoutMs, true);
        if (approvalRefusal !== null) throw new Error(approvalRefusal);
        if (!isObject(raw) || !Array.isArray(raw['content']) || !raw['content'].every(isObject)) throw new Error('the broker answered without content');
        return {
          content: raw['content'] as Record<string, unknown>[],
          ...(raw['structuredContent'] === undefined ? {} : { structuredContent: raw['structuredContent'] }),
          isError: raw['isError'] === true,
        };
      } finally {
        approve = null;
        callRunning = false;
      }
    },
    endTurn,
    async close() {
      if (ending === null) await endTurn();
      fail('the broker was stopped');
      await proc.stop().catch(() => {});
    },
  };
}
