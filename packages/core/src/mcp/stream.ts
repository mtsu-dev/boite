/*
 * The pieces of a Streamable HTTP MCP server the core serves: JSON-RPC
 * messages, the event stream a response becomes, and JSON answers. Shared by
 * the lazy servers (`lazy.ts`) and the tool search (`search.ts`).
 */

export type Id = string | number;
export interface McpMessage {
  jsonrpc?: string;
  id?: Id | null;
  method?: string;
  params?: Record<string, unknown>;
  result?: unknown;
  error?: { code: number; message: string; data?: unknown };
}

/** An SSE comment this often keeps a long call's response under the server's 60 s idle timeout. */
const KEEPALIVE_MS = 15_000;

const encoder = new TextEncoder();

/** One `text/event-stream` response: messages, keepalive comments, an end. */
export class EventStream {
  readonly response: Response;
  /** Requests this stream still owes an answer to. */
  owed = 0;
  closed = false;
  onClose: (() => void) | null = null;
  #controller: ReadableStreamDefaultController<Uint8Array> | null = null;
  #keepalive: ReturnType<typeof setInterval>;

  constructor(headers: Record<string, string>) {
    const body = new ReadableStream<Uint8Array>({
      start: (controller) => { this.#controller = controller; },
      cancel: () => this.end(),
    });
    this.#keepalive = setInterval(() => this.#write(': keepalive\n\n'), KEEPALIVE_MS);
    this.response = new Response(body, { headers: { 'content-type': 'text/event-stream', 'cache-control': 'no-cache', ...headers } });
  }

  send(message: McpMessage): void { this.#write(`event: message\ndata: ${JSON.stringify(message)}\n\n`); }

  /** One owed answer went out; the stream of a POST ends with its last. */
  settle(): void {
    this.owed -= 1;
    if (this.owed <= 0) this.end();
  }

  end(): void {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.#keepalive);
    try { this.#controller?.close(); } catch { /* the client left first */ }
    this.onClose?.();
  }

  #write(text: string): void {
    if (this.closed) return;
    try { this.#controller?.enqueue(encoder.encode(text)); } catch { this.end(); }
  }
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function json(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json', ...headers } });
}

export function failure(id: Id | null | undefined, code: number, message: string): McpMessage {
  return { jsonrpc: '2.0', id: id ?? null, error: { code, message } };
}

export function isRequest(message: McpMessage): boolean { return typeof message.method === 'string' && message.id !== undefined && message.id !== null; }
export function isNotification(message: McpMessage): boolean { return typeof message.method === 'string' && (message.id === undefined || message.id === null); }
