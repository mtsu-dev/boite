import { expect, test, vi } from 'vitest';
import { WsClient, type SocketLike } from '../client';
import { runCommand } from '../command-table';
import { FakeClient } from '../fake-client';
import { onLinkRecovered, onNetworkChange } from '../network-change';
import { Store } from '../store.svelte';
import { pickThreadAction } from '../thread-menu';

/** A real client whose sockets reach a fake core; the next `failing` of them close before they open. */
async function wired() {
  const backend = new FakeClient({ delayMs: 0 });
  await backend.connect();
  const sockets: SocketLike[] = [];
  const state = { failing: 1 };
  const socketFactory = (): SocketLike => {
    const socket: SocketLike = {
      onopen: null, onmessage: null, onclose: null, onerror: null,
      send(raw) {
        const frame = JSON.parse(raw) as { id: number; method: Parameters<FakeClient['call']>[0]; params: never };
        void backend.call(frame.method, frame.params).then(
          (result) => socket.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', id: frame.id, result }) }),
          () => undefined,
        );
      },
      close() { socket.onclose?.({ code: 1000 }); },
    };
    sockets.push(socket);
    const fails = state.failing-- > 0;
    queueMicrotask(() => (fails ? socket.onclose?.({ code: 1006 }) : socket.onopen?.()));
    return socket;
  };
  const client = new WsClient({ url: 'http://fixture.invalid', token: 'synthetic', backoff: () => 0, socketFactory });
  const store = new Store();
  store.attach(client);
  return { client, store, sockets, state };
}

test.each(['menu', 'keyboard'])('a queued row cannot undo a local pin before the next %s toggle', async source => {
  const { client, store, sockets, state } = await wired();
  state.failing = 0;
  try {
    await store.connect();
    await store.open('t-trace');
    const row = store.threads.find(t => t.id === 't-trace')!;
    const toggle = () => source === 'menu' ? pickThreadAction(store, row, 'pin', { rename() {} }) : runCommand(store, 'pin', false);
    const socket = sockets[0]!, send = socket.send;
    const pins: boolean[] = [];
    let first = '';
    socket.send = raw => {
      const request = JSON.parse(raw);
      if (request.method === 'threads.pin') {
        pins.push(request.params.pinned);
        if (pins.length === 1) { first = raw; return; }
      }
      send(raw);
    };
    socket.onmessage!({ data: JSON.stringify({ method: 'thread.updated', params: { ...row, title: 'Earlier update' } }) });
    toggle();
    // Another reply drains any queued changes while the pin request is still in flight.
    await client.call('threads.list', {});
    expect(row.title).toBe('Earlier update');
    toggle();
    send(first);
    await vi.waitFor(() => expect(pins).toHaveLength(2));
    expect(pins).toEqual([true, false]);
    await vi.waitFor(() => expect(store.openThread?.pinned).toBe(false));
    expect(row.pinned).toBe(false);
  } finally { store.detach(); client.close(); }
});

test('a socket back by itself, at its first hello or after it was ready, is no network change; a core saying its network changed is', async () => {
  const { client, store, sockets, state } = await wired();
  const changed = vi.fn();
  const recovered = vi.fn();
  const stopChanged = onNetworkChange(changed);
  const stopRecovered = onLinkRecovered(recovered);
  try {
    // The first hello failed and its own retry answered.
    void store.connect().catch(() => undefined);
    await vi.waitFor(() => expect(store.connection).toBe('ready'));
    expect(client.recovered).toBe(true);
    expect(changed).not.toHaveBeenCalled();
    // Its own word, so the other machines try now: no return of `returns` speaks for a first hello.
    expect(recovered).toHaveBeenCalledTimes(1);
    expect(store.returns).toBe(0);
    // Ready, its socket lost, and back by itself.
    state.failing = 0;
    sockets.at(-1)!.onclose?.({ code: 1006 });
    await vi.waitFor(() => expect(store.returns).toBe(1));
    expect(client.recovered).toBe(true);
    expect(changed).not.toHaveBeenCalled();
    // Counted as a return, which nudges the others already: no second word.
    expect(recovered).toHaveBeenCalledTimes(1);
    sockets.at(-1)!.onmessage?.({ data: JSON.stringify({ jsonrpc: '2.0', method: 'network.changed', params: { addresses: [] } }) });
    expect(changed).toHaveBeenCalledTimes(1);
  } finally {
    stopChanged();
    stopRecovered();
    store.detach();
    client.close();
  }
});
