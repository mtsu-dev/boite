import { afterEach, expect, spyOn, test } from 'bun:test';
import { connect, waitLimit } from '../src/client.ts';
import { echoThread, openingTwice, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

// A wait a failed test leaves behind must not settle into a later test: bun
// fails whatever test runs when a stray rejection or throw lands, and that
// test's own leftover wait then fails the next one (coordination-lifecycle
// lost five tests in a row that way under a full-suite load).

const cores: TestCore[] = [];
afterEach(async () => { for (const core of cores.splice(0)) await core.stop(); });
// What gives a wait of `ms` once the machine it runs on has had its say.
const lasting = (ms: number) => ms / waitLimit(1);
const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
function settled(promise: Promise<unknown>): { value: string } {
  const state = { value: 'pending' };
  promise.then(() => { state.value = 'resolved'; }, () => { state.value = 'rejected'; });
  return state;
}

test('a wait whose core stopped stays quiet when its predicate then throws', async () => {
  const h = await startTestCore();
  const wait = settled(waitFor(() => h.core.journal.listThreads().length > 99, lasting(60)));
  await h.stop();
  // The predicate now reads a closed journal, and the timeout has passed.
  await pause(150);
  expect(wait.value).toBe('pending');
});

test('a predicate that throws on a live core rejects the wait', async () => {
  let caught: unknown = null;
  try { await waitFor(() => { throw new Error('broken predicate'); }); }
  catch (error) { caught = error; }
  expect((caught as Error).message).toBe('broken predicate');
});

test('closing a client drops its pending event waits instead of timing them out later', async () => {
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  const wait = settled(client.next('turn.finished', undefined, lasting(50)));
  client.close();
  await pause(150);
  expect(wait.value).toBe('pending');
  let caught: unknown = null;
  try { await client.next('turn.finished', undefined, 50); } catch (error) { caught = error; }
  expect((caught as Error).message).toBe('the client is closed');
});

test('a core that goes away rejects a pending event wait at once', async () => {
  const h = await startTestCore(); cores.push(h);
  // Not through h.connect: the harness closes its own clients first, as their owner.
  const client = await connect(h.url, h.token);
  const started = Date.now();
  let caught: unknown = null;
  const wait = client.next('turn.finished', undefined, 5000).catch(error => { caught = error; });
  await h.stop();
  await wait;
  expect((caught as Error).message).toStartWith('the socket closed');
  expect(Date.now() - started).toBeLessThan(4000);
});

test('a wait may take longer on an Intel Mac alone, and never much more than its limit', () => {
  expect([300, 5_000, 15_000].map(ms => waitLimit(ms, 'darwin', 'x64'))).toEqual([600, 10_000, 20_000]);
  expect([['darwin', 'arm64'], ['linux', 'x64'], ['win32', 'x64']].map(([platform, arch]) => waitLimit(5_000, platform, arch))).toEqual([5_000, 5_000, 5_000]);
});

test('a machine that stands still takes no more than a second from a wait, and a wait still ends at its limit', async () => {
  const h = await startTestCore(); cores.push(h);
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  let ready = false;
  const event = client.next('thread.updated', thread => thread.id === threadId && thread.title === 'Later', lasting(2_500));
  const condition = waitFor(() => ready, lasting(2_500));
  const renamed = client.call('threads.update', { threadId, title: 'Later' });
  setTimeout(() => setTimeout(() => { ready = true; }, 50), 50);
  // Nothing in this process runs for longer than either wait may last.
  Bun.sleepSync(3_000);
  expect((await event).title).toBe('Later');
  await condition;
  await renamed;

  const started = performance.now();
  expect(await thrown(waitFor(() => false, 300))).toThrow('timed out waiting for a condition');
  expect(await thrown(client.next('turn.finished', undefined, 300))).toThrow('timed out waiting for turn.finished');
  expect(performance.now() - started).toBeGreaterThanOrEqual(598);
});

test('a connection Windows refuses at once is tried once more and logged; a refusal that lasts, a timeout and other systems get no other try', async () => {
  const h = await startTestCore(); cores.push(h);
  const gone = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response() });
  const closed = `http://127.0.0.1:${gone.port}`;
  await gone.stop(true);
  const silent = Bun.listen({ hostname: '127.0.0.1', port: 0, socket: { data() {} } });
  const refusing = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('no', { status: 403 }) });
  const warned = spyOn(console, 'warn').mockImplementation(() => {});
  /** Connects to each address in turn; what came of it, the attempts made and the lines logged. */
  const attempt = async (urls: string[], platform = 'win32', timeoutMs = 5000) => {
    let tries = 0;
    warned.mockClear();
    const outcome = await openingTwice(() => connect(urls[Math.min(tries++, urls.length - 1)]!, h.token, { timeoutMs }), platform)
      .then(client => { client.close(); return 'open'; }, (error: Error) => error.message);
    return { outcome, tries, logged: warned.mock.calls.length };
  };
  try {
    expect(await attempt([closed, h.url])).toEqual({ outcome: 'open', tries: 2, logged: 1 });
    expect(await attempt([closed])).toEqual({ outcome: expect.stringContaining('could not connect to 127.0.0.1:'), tries: 2, logged: 1 });
    expect(await attempt([closed, h.url], 'linux')).toEqual({ outcome: expect.stringContaining('could not connect to 127.0.0.1:'), tries: 1, logged: 0 });
    expect(await attempt([`http://127.0.0.1:${silent.port}`, h.url], 'win32', 100)).toEqual({ outcome: 'timed out opening the socket', tries: 1, logged: 0 });
    expect(await attempt([`http://127.0.0.1:${refusing.port}`, h.url])).toEqual({ outcome: expect.stringContaining('refused the WebSocket upgrade'), tries: 1, logged: 0 });
  } finally {
    warned.mockRestore();
    silent.stop(true);
    await refusing.stop(true);
  }
});
