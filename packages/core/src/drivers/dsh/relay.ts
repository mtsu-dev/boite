import { DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE, dshSourceName } from '@boite/contracts';
import { boundedJson, MAX_BYTES } from '../../subscription-proxy-quotas/decode.ts';
import { PROXY_KEY_ENV, PROXY_URL_ENV } from '../../subscription-proxy/config.ts';
import { dshAutoRoutes } from '../../subscription-proxy/dsh-sources.ts';
import { isRecord } from '../stdio.ts';

export function gateway(env: Record<string, string>): string {
  const api = env[PROXY_URL_ENV];
  if (!api) throw new Error('dsh requires an enabled Douane subscription proxy with a DeepSeek model');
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

const LISTING_MS = 5 * 60_000;
/** A refused source is tried last for as long as it asks, within this: a quota can be raised or reset early. */
const MAX_REST_MS = 5 * 60_000;
const REST_MS = 60_000;

/** What Auto may use and what refused lately, per gateway: every conversation learns from the first refusal. */
const listings = new Map<string, { at: number; routes: Promise<string[]> }>();
const rests = new Map<string, number>();

function autoRoutes(api: string, headers: Record<string, string>): Promise<string[]> {
  const cached = listings.get(api);
  if (cached && Date.now() - cached.at < LISTING_MS) return cached.routes;
  const routes = (async () => {
    const response = await fetch(api + '/models', { headers, redirect: 'error', signal: AbortSignal.timeout(15_000) });
    if (!response.ok) throw Error('Douane answered ' + response.status + ' to the model list');
    const { data } = await boundedJson(response, 4 * MAX_BYTES) as { data?: unknown };
    return dshAutoRoutes((Array.isArray(data) ? data : []).filter(isRecord).filter(row => typeof row.id === 'string')
      .map(raw => ({ id: raw.id as string, name: '', raw })));
    // Go is the one source to assume when the list cannot be read; the next request reads it again.
  })().catch(() => { listings.delete(api); return [DSH_GATEWAY_ROUTE]; });
  listings.set(api, { at: Date.now(), routes });
  return routes;
}

/** Signed out, out of quota, not served to this key, or down: another source can still answer. */
const movable = (status: number) => status === 401 || status === 402 || status === 403 || status === 404 || status === 429 || status >= 500;

function restMs(response: Response): number {
  const seconds = Number(response.headers.get('retry-after') ?? NaN);
  return seconds > 0 ? Math.min(seconds * 1000, MAX_REST_MS) : REST_MS;
}

/**
 * The body a source gets. The SDK writes DeepSeek's own dialect, which Mistral
 * and Fireworks refuse (`thinking`, `store`); all of them take
 * `reasoning_effort`, with `none` for no reasoning. Mistral also refuses the
 * reasoning of earlier answers (checked on 2026-12-24).
 */
export function sourceBody(body: Record<string, unknown>, route: string): Record<string, unknown> {
  const out = Object.fromEntries(Object.entries(body).filter(([field]) => CHAT_FIELDS.has(field)));
  if (isRecord(body.thinking) && body.thinking.type === 'disabled') out.reasoning_effort = 'none';
  if (route.startsWith('mistral/') && Array.isArray(body.messages)) {
    out.messages = body.messages.map(message => {
      if (!isRecord(message)) return message;
      const { reasoning_content: _, ...rest } = message;
      return rest;
    });
  }
  return { ...out, model: route };
}

interface RelayReports {
  billed?(source: string): void;
  /** Auto answered from this route, a different one than before. */
  routed?(route: string): void;
}

/**
 * A per-process loopback endpoint. No user-supplied path, headers or routing
 * fields reach Douane: `model` is the thread's, whatever the agent names.
 */
export function relay(env: Record<string, string>, session: string, model: string, { billed, routed }: RelayReports = {}) {
  const api = gateway(env);
  const token = env[PROXY_KEY_ENV];
  const auth: Record<string, string> = token ? { authorization: 'Bearer ' + token } : {};
  // The source that answered last stays first: its prompt cache holds this conversation.
  let current: string | undefined;
  const resting = (route: string) => (rests.get(api + ' ' + route) ?? 0) > Date.now();
  async function routes(): Promise<string[]> {
    if (model !== DSH_AUTO_MODEL) return [model];
    const listed = await autoRoutes(api, auth);
    const rank = (route: string) => resting(route) ? 2 : route === current ? 0 : 1;
    return listed.toSorted((a, b) => rank(a) - rank(b));
  }
  const path = '/' + crypto.randomUUID() + '/v1';
  let blocked = false;
  const billing = (source: unknown) => {
    if (source !== 'go') {
      blocked = true;
      rests.set(api + ' ' + current, Date.now() + MAX_REST_MS);
    }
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
        return new Response('Expected the DeepSeek model of this relay', { status: 400 });
      }
      currentImages(body.messages);
      try {
        const refusals: string[] = [];
        let response: Response | undefined, route = '';
        for (route of await routes()) {
          response = await fetch(api + '/chat/completions', {
            method: 'POST', redirect: 'error', signal: request.signal,
            headers: { 'content-type': 'application/json', 'x-opencode-session': session, ...auth },
            body: JSON.stringify(sourceBody(body, route)),
          });
          if (response.ok && response.body) break;
          await response.body?.cancel();
          refusals.push(dshSourceName(route) + ' ' + response.status);
          if (!movable(response.status)) break;
          rests.set(api + ' ' + route, Date.now() + restMs(response));
        }
        if (!response) return new Response('Douane serves no DeepSeek subscription Auto can use: pick a source by name', { status: 404 });
        if (!response.ok || !response.body) {
          return new Response('Douane refused the DeepSeek request (' + refusals.join(', ') + ')', { status: response.status });
        }
        rests.delete(api + ' ' + route);
        if (route !== current) routed?.(current = route);
        const headers = { 'content-type': response.headers.get('content-type') ?? 'text/event-stream' };
        if (!route.startsWith(GO)) return new Response(response.body, { headers });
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

/** Go says at the end of each answer who paid for it: anything but the subscription stops the relay. */
const GO = 'opencode_go/';

const CHAT_FIELDS = new Set(['messages', 'tools', 'tool_choice', 'tool_stream', 'parallel_tool_calls',
  'stream', 'stream_options', 'max_tokens', 'max_completion_tokens', 'temperature', 'top_p', 'stop',
  'reasoning_effort', 'response_format']);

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
