import { afterEach, beforeEach, expect, onTestFinished, test, vi } from 'vitest';
import { WsClient, type SocketLike } from './client';

/** A socket on a road that carries nothing, until `opens`. */
class Knock implements SocketLike {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  said: string[] = [];
  send(data: string): void { this.said.push(data); }
  close(): void { const close = this.onclose; this.onclose = null; close?.({}); }
}

let sockets: Knock[] = [];
const asked = vi.fn<typeof fetch>();
beforeEach(() => {
  sockets = [];
  vi.useFakeTimers({ now: 0 });
  vi.stubGlobal('fetch', asked.mockReset().mockRejectedValue(new TypeError('Failed to fetch')));
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); vi.restoreAllMocks(); });

function client(url: string): WsClient {
  const made = new WsClient({ url, token: 'secret', socketFactory: () => { const socket = new Knock(); sockets.push(socket); return socket; } });
  void made.connect().catch(() => undefined);
  return made;
}

test('a socket that waits in a tunnel gives way to a new one as soon as the machine can be reached', async () => {
  const far = client('https://core.test');
  await vi.advanceTimersByTimeAsync(8_000);
  expect([sockets.length, asked.mock.calls.length, String(asked.mock.calls[0]![0])]).toEqual([1, 3, 'https://core.test/health']);
  asked.mockResolvedValue({ ok: false, type: 'opaque' } as Response);
  await vi.advanceTimersByTimeAsync(2_500);
  expect(sockets).toHaveLength(2);
  // Reached and still no socket: that is another matter, for the retries, and nothing more is asked.
  await vi.advanceTimersByTimeAsync(9_000);
  expect([sockets.length, asked.mock.calls.length]).toEqual([2, 4]);
  far.close();
});

test('a socket that opened is left alone, a page hidden or at rest asks nothing, nor does one on its own machine', async () => {
  const far = client('https://core.test'), near = client('http://127.0.0.1:7000');
  sockets[0]!.onopen?.();
  asked.mockResolvedValue({ ok: true, type: 'basic' } as Response);
  await vi.advanceTimersByTimeAsync(9_000);
  expect([sockets.length, asked.mock.calls.length]).toEqual([2, 0]);
  near.close();
  const hidden = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  const other = client('https://other.test');
  await vi.advanceTimersByTimeAsync(9_000);
  hidden.mockReturnValue('visible');
  document.documentElement.toggleAttribute('data-at-rest', true);
  onTestFinished(() => document.documentElement.removeAttribute('data-at-rest'));
  await vi.advanceTimersByTimeAsync(9_000);
  expect(asked).not.toHaveBeenCalled();
  document.documentElement.removeAttribute('data-at-rest');
  await vi.advanceTimersByTimeAsync(2_500);
  expect(asked).toHaveBeenCalled();
  far.close(); other.close();
});
