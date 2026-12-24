/** Asks a core and waits for its answer without giving the thread back, as the tests ask the core in their own process. */
import { MessageChannel, Worker, isMainThread, parentPort, receiveMessageOnPort, type MessagePort } from 'node:worker_threads';
import type { RpcError } from '../../packages/contracts/src/index.ts';
import { RpcCallError, connect, rpcErrorOf, type CoreClient } from '../../packages/core/src/client.ts';

/** Longer, and the core waits for something that this very thread should do. */
const PATIENCE_MS = 5000;

interface Asked {
  url: string;
  token: string;
  method: string;
  params: unknown;
}
type Answer = { result: unknown } | { error: RpcError } | { broken: string };

let line: { port: MessagePort; bell: Int32Array<SharedArrayBuffer>; worker: Worker } | undefined;

/** The answer of the core at `url`, at once. */
export function askNow(asked: Asked): unknown {
  line ??= open();
  const { port, bell, worker } = line;
  Atomics.store(bell, 0, 0);
  worker.postMessage(asked);
  const heard = Atomics.wait(bell, 0, 0, PATIENCE_MS);
  const answer = receiveMessageOnPort(port)?.message as Answer | undefined;
  if (answer === undefined) {
    // What comes late would answer the next question.
    line = undefined;
    void worker.terminate();
    throw new Error(`${asked.method} had no answer in ${PATIENCE_MS} ms (${heard})`);
  }
  if ('broken' in answer) throw new Error(answer.broken);
  if ('error' in answer) throw new RpcCallError(answer.error);
  return answer.result;
}

function open(): NonNullable<typeof line> {
  const { port1, port2 } = new MessageChannel();
  const bell = new Int32Array(new SharedArrayBuffer(4));
  const worker = new Worker(new URL(import.meta.url), { workerData: null });
  worker.unref();
  worker.postMessage({ port: port2, bell }, [port2]);
  return { port: port1, bell, worker };
}

if (!isMainThread) {
  let port: MessagePort;
  let bell: Int32Array;
  const clients = new Map<string, Promise<CoreClient>>();
  const ask = async ({ url, token, method, params }: Asked, isAgain = false): Promise<Answer> => {
    try {
      const own = `${url} ${token}`;
      if (!clients.has(own)) clients.set(own, connect(url, token));
      const client = await (clients.get(own) as Promise<CoreClient>);
      return { result: await client.call(method as never, params as never) };
    } catch (error) {
      const refusal = rpcErrorOf(error);
      if (refusal !== null) return { error: refusal };
      clients.delete(`${url} ${token}`);
      // The core that was there before ended, and another one has its port.
      if (!isAgain && String(error).includes('the client is closed')) return ask({ url, token, method, params }, true);
      return { broken: String(error) };
    }
  };
  parentPort?.on('message', async (message: Asked | { port: MessagePort; bell: Int32Array }) => {
    if ('bell' in message) {
      ({ port, bell } = message);
      return;
    }
    port.postMessage(await ask(message));
    Atomics.store(bell, 0, 1);
    Atomics.notify(bell, 0);
  });
}
