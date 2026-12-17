import { DSH_GATEWAY_ROUTE } from '@boite/contracts';
import { PROXY_KEY_ENV, PROXY_URL_ENV } from '../../subscription-proxy/config.ts';
import { isRecord } from '../stdio.ts';

export function gateway(env: Record<string, string>): string {
  const api = env[PROXY_URL_ENV];
  if (!api) throw new Error('dsh requires an enabled Douane subscription proxy with OpenCode Go');
  return api;
}

// Go cannot replay historical image blocks. Keep all images from the current input
// (including a batch of read_image results) until the model has answered them.
export function currentImages(messages: unknown[]): void {
  let historical = false;
  for (let i = messages.length - 1; i >= 0; i--) {
    const message = messages[i];
    if (!isRecord(message)) continue;
    if (message.role === 'assistant') historical = true;
    if (!historical || !Array.isArray(message.content)) continue;
    message.content = message.content.map(block => isRecord(block) && block.type === 'image_url'
      ? { type: 'text', text: '[Earlier image omitted. Use read_image to inspect the file again.]' } : block);
  }
}

/** A per-process loopback endpoint. No user-supplied path, headers or routing fields reach Douane. */
export function relay(env: Record<string, string>, session: string, billed?: (source: string) => void) {
  const endpoint = gateway(env) + '/chat/completions';
  const token = env[PROXY_KEY_ENV];
  const path = '/' + crypto.randomUUID() + '/v1';
  let blocked = false;
  const billing = (source: unknown) => {
    if (source !== 'go') blocked = true;
    billed?.(blocked ? 'other' : 'go');
    return !blocked;
  };
  const denial = () => new Response('Douane did not confirm OpenCode Go billing', { status: 403 });
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0, idleTimeout: 0, maxRequestBodySize: 128 * 1024 * 1024,
    async fetch(request) {
      if (request.method !== 'POST' || new URL(request.url).pathname !== path + '/chat/completions') return new Response(null, { status: 404 });
      if (blocked) return denial();
      const body: unknown = await request.json().catch(() => null);
      if (!isRecord(body) || body.model !== DSH_GATEWAY_ROUTE || !Array.isArray(body.messages)) {
        return new Response('Expected the OpenCode Go DeepSeek model', { status: 400 });
      }
      currentImages(body.messages);
      try {
        const response = await fetch(endpoint, {
          method: 'POST', redirect: 'error', signal: request.signal,
          headers: { 'content-type': 'application/json', 'x-opencode-session': session,
            ...(token ? { authorization: 'Bearer ' + token } : {}) },
          body: JSON.stringify(Object.fromEntries(Object.entries(body).filter(([field]) => CHAT_FIELDS.has(field)))),
        });
        if (!response.ok || !response.body) {
          await response.body?.cancel();
          return new Response('Douane refused the OpenCode Go request (' + response.status + ')', { status: response.status });
        }
        const headers = { 'content-type': response.headers.get('content-type') ?? 'text/event-stream' };
        if (!body.stream) {
          const result = await response.json();
          return billing(billingSource(result)) ? Response.json(result) : denial();
        }
        return new Response(response.body.pipeThrough(checkBilling(billing)), { headers });
      } catch {
        return new Response('The Douane request failed', { status: 502 });
      }
    },
  });
  return { baseURL: 'http://127.0.0.1:' + server.port + path, close: () => server.stop(true) };
}

const CHAT_FIELDS = new Set(['model', 'messages', 'tools', 'tool_choice', 'tool_stream', 'parallel_tool_calls',
  'stream', 'stream_options', 'max_tokens', 'max_completion_tokens', 'temperature', 'top_p', 'stop', 'store',
  'thinking', 'reasoning_effort', 'response_format']);

function billingSource(data: unknown): unknown {
  if (!isRecord(data) || !isRecord(data.usage)) return undefined;
  return isRecord(data.usage.opencode) ? data.usage.opencode.billing_source : data.usage.billing_source;
}

// SSE usage arrives at the end. Reject an unconfirmed completion and latch
// the failure across retries, including requests from the compaction engine.
function checkBilling(check: (source: unknown) => boolean) {
  const decoder = new TextDecoder();
  let pending = '', confirmed = false;
  function line(text: string) {
    if (!text.startsWith('data:')) return;
    const value = text.slice(5).trim();
    if (value === '[DONE]') return finish();
    if (!value.includes('billing_source')) return;
    let data: unknown;
    try { data = JSON.parse(value); } catch { return; }
    const source = billingSource(data);
    if (source === undefined) return;
    if (!check(source)) throw Error('Unexpected OpenCode billing source');
    confirmed = true;
  }
  function finish() {
    if (confirmed) return;
    check(undefined);
    throw Error('Missing OpenCode Go billing source');
  }
  return new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      const lines = (pending + decoder.decode(chunk, { stream: true })).split('\n');
      pending = lines.pop()!.slice(-65536);
      for (const text of lines) line(text);
      controller.enqueue(chunk);
    },
    flush() { line(pending + decoder.decode()); finish(); },
  });
}
