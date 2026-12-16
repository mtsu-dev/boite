/*
 * Windows: the child process that holds OpenAI's `@oai/sky` Computer Use
 * client for one conversation, `boite-core --codex-computer-use-host
 * <package> <helper> <codex>`. The core verified the three signed paths
 * before it started this; here the package's modules load (they are not
 * Boite's code, so they never load inside the core), its helper transport
 * starts `codex-computer-use.exe`, and calls, turn ends and approvals travel
 * as JSON lines on stdin and stdout (sky.ts is the core's end).
 *
 * The client reads its approvals and turn metadata from Codex's `node_repl`
 * host object; this process provides that object, and asks the core for each
 * approval, which shows the conversation's permission card.
 *
 * Ported from codex-computer-use-mcp (https://github.com/jellyfish-p/codex-computer-use-mcp,
 * a fork of https://github.com/tmustier/codex-computer-use-mcp), `src/windows-sky-broker.ts`
 * (`loadOfficialRuntime`, the node_repl host shim, session approvals, `endTurn`).
 * MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
 * Boite keeps approvals for the session only, never in a file.
 */
import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { SKY_CLIENT_MODULE, SKY_TRANSPORT_MODULE } from './detect.ts';

/** The meta key that tells the helper an app was approved before. */
const APPROVED_APP_META_KEY = 'x-oai-cua-approved-app';
/** Match the core's CALL_TIMEOUT_MS so a request can span the whole approval wait. */
const HELPER_TIMEOUT_MS = 10 * 60_000;
const CLOSE_TIMEOUT_MS = 5_000;
/** Messages that mean the helper itself is gone, not that it refused the call. */
const TRANSPORT_FAILURE = /helper exited|helper .*timed out|client is closed|native pipe|transport/i;

/** What the core sends. */
export type HostRequest =
  | { type: 'call'; id: number; tool: string; arguments: Record<string, unknown> }
  | { type: 'end_turn'; id: number }
  | { type: 'approval'; id: string; allow: boolean };

/** What the host sends. */
export type HostMessage =
  | { type: 'ready' }
  | { type: 'done'; id: number; ok: true; value: unknown }
  | { type: 'done'; id: number; ok: false; error: string; fatal: boolean }
  | { type: 'approval'; id: string; message: string; toolTitle: string | null; toolParams: unknown };

interface SkyTransport {
  request(method: string, params: Record<string, unknown>, options?: { codexTurnMetadata?: Record<string, unknown> }): Promise<unknown>;
}
interface SkyClient { close(): Promise<void>; [method: string]: unknown }
type TransportClass = new (options: { helperCommand: string; helperArgs: string[]; helperEnv?: Record<string, string>; timeoutMs?: number }) => SkyTransport;
type ClientClass = new (options: { transport: SkyTransport }) => SkyClient;

interface NodeReplHost {
  config: Record<string, never>;
  requestMeta: Record<string, unknown>;
  createElicitation(request: unknown): Promise<{ action: 'accept' | 'decline' | 'cancel'; content?: Record<string, unknown> }>;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** The app a call aims at: its window's app, or `launch_app`'s. */
function callTarget(args: Record<string, unknown>): string | undefined {
  const window = args['window'];
  if (isObject(window) && typeof window['app'] === 'string' && window['app']) return window['app'];
  return typeof args['app'] === 'string' && args['app'] ? args['app'] : undefined;
}

/** Plain JSON: drops undefined members and anything a pipe cannot carry. */
function json(value: unknown): unknown {
  return value === undefined ? null : JSON.parse(JSON.stringify(value)) as unknown;
}

/** The modules' classes, checked to be constructors. */
async function loadClasses(packagePath: string): Promise<{ Transport: TransportClass; Client: ClientClass }> {
  const url = (relative: string) => pathToFileURL(join(packagePath, ...relative.split('/'))).href;
  const transport = await import(url(SKY_TRANSPORT_MODULE)) as Record<string, unknown>;
  const client = await import(url(SKY_CLIENT_MODULE)) as Record<string, unknown>;
  if (typeof transport['WindowsHelperTransport'] !== 'function' || typeof client['WindowsComputerUseClient'] !== 'function') {
    throw new Error('the @oai/sky package does not export the Windows Computer Use client');
  }
  return { Transport: transport['WindowsHelperTransport'] as TransportClass, Client: client['WindowsComputerUseClient'] as ClientClass };
}

/** `boite-core --codex-computer-use-host <package> <helper> <codex>`: serves the core until stdin closes. */
export async function runCodexComputerUseHost([packagePath = '', helperPath = '', codexPath = '']: string[]): Promise<void> {
  const write = (message: HostMessage) => { process.stdout.write(`${JSON.stringify(message)}\n`); };
  const sessionId = randomUUID();
  let turn: Record<string, unknown> = { session_id: sessionId, turn_id: randomUUID() };
  let turnUsed = false;
  /** Call targets and the helper's own app ids, mapped to the app id the helper approved, for this session only. */
  const approved = new Map<string, string>();
  const approvals = new Map<string, (allow: boolean) => void>();
  let currentTarget: string | undefined;

  const host: NodeReplHost = {
    config: {},
    requestMeta: turn,
    createElicitation(request) {
      const params = isObject(request) ? request : {};
      const meta = isObject(params['meta']) ? params['meta'] : {};
      const id = randomUUID();
      const persist = Array.isArray(meta['persist']) ? meta['persist'].filter((value): value is string => typeof value === 'string') : [];
      const toolParams = meta['tool_params'];
      return new Promise((resolve) => {
        approvals.set(id, (allow) => {
          approvals.delete(id);
          if (!allow) { resolve({ action: 'decline' }); return; }
          const app = isObject(toolParams) && typeof toolParams['app'] === 'string' && toolParams['app'] ? toolParams['app'] : undefined;
          if (app !== undefined) for (const key of currentTarget === undefined ? [app] : [currentTarget, app]) approved.set(key, app);
          // The shortest approval the helper offers: never one it would remember after the session.
          const choice = persist.includes('session') ? 'session' : persist.includes('once') ? 'once' : persist[0];
          resolve({ action: 'accept', ...(choice === undefined ? {} : { content: { persist: choice } }) });
        });
        write({
          type: 'approval', id,
          message: typeof params['message'] === 'string' && params['message'] ? params['message'] : 'Allow Codex Computer Use to use this app?',
          toolTitle: typeof meta['tool_title'] === 'string' ? meta['tool_title'] : null,
          toolParams: json(toolParams),
        });
      });
    },
  };
  const slot = globalThis as { nodeRepl?: NodeReplHost };
  if (slot.nodeRepl !== undefined) throw new Error('another node_repl host is loaded in this process');
  slot.nodeRepl = host;

  let client: SkyClient;
  let transport: SkyTransport;
  try {
    const { Transport, Client } = await loadClasses(packagePath);
    // Owning the transport is what allows end_turn; --parent-pid makes the helper exit with this process.
    transport = new Transport({ helperCommand: helperPath, helperArgs: ['--parent-pid', String(process.pid)], helperEnv: { CODEX_CLI_PATH: codexPath }, timeoutMs: HELPER_TIMEOUT_MS });
    client = new Client({ transport });
  } catch (error) {
    process.stderr.write(`boite-core codex computer use: ${error instanceof Error ? error.message : String(error)}\n`);
    process.exitCode = 1;
    return;
  }

  let queue = Promise.resolve();
  const serve = async (request: HostRequest): Promise<void> => {
    if (request.type === 'end_turn') {
      if (turnUsed) {
        turnUsed = false;
        const ended = turn;
        turn = { session_id: sessionId, turn_id: randomUUID() };
        await transport.request('end_turn', {}, { codexTurnMetadata: ended }).catch(() => {});
      }
      write({ type: 'done', id: request.id, ok: true, value: null });
      return;
    }
    if (request.type !== 'call') return;
    const method = client[request.tool];
    if (typeof method !== 'function') {
      write({ type: 'done', id: request.id, ok: false, error: `the @oai/sky client has no ${request.tool}`, fatal: false });
      return;
    }
    turnUsed = true;
    currentTarget = callTarget(request.arguments);
    const known = currentTarget === undefined ? undefined : approved.get(currentTarget);
    host.requestMeta = known === undefined ? turn : { ...turn, [APPROVED_APP_META_KEY]: known };
    try {
      const value = await (method as (input: unknown) => Promise<unknown>).call(client, request.arguments);
      write({ type: 'done', id: request.id, ok: true, value: json(value) });
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      write({ type: 'done', id: request.id, ok: false, error: message, fatal: TRANSPORT_FAILURE.test(message) });
    } finally {
      currentTarget = undefined;
    }
  };

  write({ type: 'ready' });
  const decoder = new TextDecoder();
  let buffer = '';
  for await (const chunk of process.stdin as AsyncIterable<Uint8Array>) {
    buffer += decoder.decode(chunk, { stream: true });
    for (let end = buffer.indexOf('\n'); end !== -1; end = buffer.indexOf('\n')) {
      const line = buffer.slice(0, end).trim();
      buffer = buffer.slice(end + 1);
      if (!line) continue;
      let request: HostRequest;
      try { request = JSON.parse(line) as HostRequest; } catch { continue; }
      // Approvals answer while a call waits; the rest run one at a time.
      if (request.type === 'approval') { approvals.get(request.id)?.(request.allow === true); continue; }
      queue = queue.then(() => serve(request));
    }
  }
  // The core closed the pipe: no approval comes any more, the turn ends and the helper stops.
  for (const answer of [...approvals.values()]) answer(false);
  await queue.catch(() => {});
  if (turnUsed) await Promise.race([transport.request('end_turn', {}, { codexTurnMetadata: turn }).catch(() => {}), Bun.sleep(CLOSE_TIMEOUT_MS)]);
  await Promise.race([client.close().catch(() => {}), Bun.sleep(CLOSE_TIMEOUT_MS)]);
  process.exit(0);
}
