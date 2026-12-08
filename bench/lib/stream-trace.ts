/**
 * Preloaded into a scratch core by `bench/server-browser.ts` (`bun --preload`):
 * notes, in the JSON lines file `BOITE_BENCH_STREAM_TRACE` names, when each
 * screencast picture reached the core, when Chromium says it drew it, and how
 * long the DevTools calls on the way of a picture or an input took. Wall-clock
 * milliseconds, as the viewer's and the page's own notes, on one machine.
 * Nothing else changes: the core runs as it ships.
 */
import { appendFileSync } from 'node:fs';
import { Cdp } from '../../packages/core/src/browser/cdp.ts';

const file = process.env.BOITE_BENCH_STREAM_TRACE;
const TIMED = new Set(['Runtime.evaluate', 'Input.dispatchMouseEvent', 'Input.dispatchKeyEvent', 'Input.insertText', 'Page.screencastFrameAck', 'Page.startScreencast', 'Page.stopScreencast', 'Page.captureScreenshot']);

if (file) {
  const lines: string[] = [];
  const flush = () => { if (lines.length > 0) appendFileSync(file, `${lines.splice(0).join('\n')}\n`); };
  setInterval(flush, 200).unref();
  process.on('exit', flush);
  const bytesOf = (base64: string) => Math.floor(base64.length * 3 / 4) - (base64.endsWith('==') ? 2 : base64.endsWith('=') ? 1 : 0);
  const send = Cdp.prototype.send;
  Cdp.prototype.send = function (this: Cdp, method: string, params: Record<string, unknown> = {}, sessionId?: string, timeoutMs?: number) {
    const at = Date.now();
    const reply = send.call(this, method, params, sessionId, timeoutMs);
    if (TIMED.has(method)) {
      const note = (ok: boolean, value?: unknown) => {
        const data = method === 'Page.captureScreenshot' && value && typeof (value as { data?: unknown }).data === 'string' ? bytesOf((value as { data: string }).data) : undefined;
        lines.push(JSON.stringify({ t: 'send', m: method, at, end: Date.now(), ok, s: sessionId,
          ...(method === 'Runtime.evaluate' ? { x: String(params.expression ?? '').slice(0, 40) } : {}),
          ...(typeof params.type === 'string' ? { type: params.type } : {}),
          ...(typeof params.maxWidth === 'number' ? { maxWidth: params.maxWidth, quality: params.quality } : {}),
          ...(data === undefined ? {} : { bytes: data }) }));
      };
      reply.then(value => note(true, value), () => note(false));
    }
    return reply;
  } as typeof send;
  const on = Cdp.prototype.on;
  Cdp.prototype.on = function (this: Cdp, method: string, listener: Parameters<typeof on>[1]) {
    if (method !== 'Page.screencastFrame') return on.call(this, method, listener);
    return on.call(this, method, (params, session) => {
      const meta = params.metadata as { timestamp?: number; deviceWidth?: number; deviceHeight?: number } | undefined;
      const data = typeof params.data === 'string' ? params.data : '';
      lines.push(JSON.stringify({ t: 'frame', at: Date.now(), cap: typeof meta?.timestamp === 'number' ? meta.timestamp * 1000 : null, bytes: bytesOf(data), s: session, dw: meta?.deviceWidth, dh: meta?.deviceHeight }));
      listener(params, session);
    });
  };
}
