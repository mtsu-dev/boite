import { flushSync, tick } from 'svelte';
import { expect, test } from 'vitest';
import type { Message, MessagePart } from '@boite/contracts';
import { PartFold } from './part-fold.svelte';

const call = (at: number, status: 'running' | 'done' = 'done'): MessagePart => ({ type: 'tool', toolId: `t${at}`, name: 'Bash', input: {}, output: null, status });

test('a part that comes or changes has its own block read again, not the message', async () => {
  let read = 0;
  const running = new PartFold<number[]>([], (sum, part, index) => {
    read += 1;
    return part.type === 'tool' && part.status === 'running' ? [...sum, index] : sum;
  }, (sum, block) => block.length ? [...sum, ...block] : sum);
  const message = $state({ parts: Array.from({ length: 1000 }, (_, at) => call(at)) }) as unknown as Message;
  const seen: number[][] = [];
  const ask = () => $effect.root(() => { $effect(() => { seen.push(running.of(message)); }); });
  // What the first reader made is still followed once that reader is gone.
  const first = ask();
  flushSync(); await tick();
  for (const status of ['running', 'done'] as const) { message.parts[0] = call(0, status); flushSync(); }
  first(); seen.length = 0;
  const stop = ask();
  flushSync();
  read = 0;
  message.parts.push(call(1000, 'running')); flushSync();
  message.parts[1000] = call(1000); flushSync();
  message.parts[3] = call(3, 'running'); flushSync();
  expect(seen).toEqual([[], [1000], [], [3]]);
  expect(read).toBeLessThanOrEqual(3 * 64);
  // Past a whole block, and back: a rewind takes parts away.
  for (let at = 1001; at < 1100; at += 1) message.parts.push(call(at, at === 1090 ? 'running' : 'done'));
  flushSync();
  expect(seen.at(-1)).toEqual([3, 1090]);
  message.parts.length = 2; flushSync();
  expect(seen.at(-1)).toEqual([]);
  stop();
});
