import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { PROTOCOL_VERSION } from '@boite/contracts';
import { WsClient, type SocketLike } from './client';

/** A core that greets whoever asks, until its road is cut. */
class Core implements SocketLike {
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: SocketLike['onclose'] = null;
  onerror: (() => void) | null = null;
  isCut = false;
  hellos = 0;
  constructor() { setTimeout(() => this.onopen?.(), 0); }
  send(data: string): void {
    const { id, method } = JSON.parse(data) as { id: number; method: string };
    if (method !== 'hello' || this.isCut) return;
    this.hellos += 1;
    const core = { version: '2.0.0', protocolVersion: PROTOCOL_VERSION, features: { chunkedAnswers: true } };
    setTimeout(() => this.onmessage?.({ data: JSON.stringify({ id, result: { core, principal: 'session' } }) }), 0);
  }
  tell(method: string): void { this.onmessage?.({ data: JSON.stringify({ method, params: {} }) }); }
  close(): void {}
}

let cores: Core[] = [], client: WsClient;
beforeEach(async () => {
  vi.useFakeTimers({ now: 0 });
  cores = [];
  client = new WsClient({ url: 'https://core.test', token: 'secret', socketFactory: () => { const core = new Core(); cores.push(core); return core; } });
  void client.connect();
  await vi.advanceTimersByTimeAsync(10);
});
afterEach(() => { client.close(); vi.useRealTimers(); });

test('an answer cut in the middle has another socket five seconds later, and none while its words come', async () => {
  for (let word = 0; word < 40; word += 1) {
    cores[0]!.tell('message.delta');
    await vi.advanceTimersByTimeAsync(200);
  }
  expect([cores.length, cores[0]!.hellos]).toEqual([1, 1]);
  cores[0]!.isCut = true;
  await vi.advanceTimersByTimeAsync(4_000);
  expect(cores).toHaveLength(1);
  await vi.advanceTimersByTimeAsync(1_000);
  expect(cores).toHaveLength(2);
});

test('an answer that thinks is asked about once, one that ended never', async () => {
  cores[0]!.tell('message.delta');
  await vi.advanceTimersByTimeAsync(11_000);
  expect(cores[0]!.hellos).toBe(2);
  cores[0]!.tell('message.delta');
  cores[0]!.tell('turn.finished');
  await vi.advanceTimersByTimeAsync(11_000);
  expect([cores.length, cores[0]!.hellos]).toEqual([1, 2]);
});
