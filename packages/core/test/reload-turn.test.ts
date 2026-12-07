import { afterEach, expect, test } from 'bun:test';
import { delimiter, join } from 'node:path';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { forgetWhich } from '../src/providers/which.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | null = null;
let restoreDriver: (() => void) | null = null;
const saved = process.env['PATH'] ?? '';

afterEach(async () => {
  process.env['PATH'] = saved;
  forgetWhich();
  restoreDriver?.();
  restoreDriver = null;
  await harness?.stop();
  harness = null;
});

/** An echo driver that records the PATH each turn's agent would start under, and the threads whose warm agent was let go. */
function recording(hold: Promise<void> = Promise.resolve()) {
  const paths: string[] = [];
  const released: string[] = [];
  restoreDriver = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx: TurnContext) {
      paths.push(process.env['PATH'] ?? '');
      const done = hold.then((): TurnResult => {
        const message = ctx.emit.startMessage('assistant');
        ctx.emit.part(message, 0, { type: 'text', text: 'ok' });
        ctx.emit.complete(message, 'complete');
        return { status: 'done', sessionId: 'session', usage: null };
      });
      return { done, stop() {} };
    },
    releaseThread(threadId) { released.push(threadId); },
  });
  return { paths, released };
}

test('a turn asked while a reload holds a PATH it then puts back starts its agent under the PATH the clients were told of', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  let open = false;
  let go!: () => void;
  const gate = new Promise<void>((resolve) => { go = resolve; });
  harness.core.providers.attachPublished(() => gate, () => open);
  // The reload's PATH: another Node manager's folder first.
  process.env['PATH'] = [join(harness.dataDir, 'other-bin'), saved].join(delimiter);
  forgetWhich();
  setTimeout(() => { process.env['PATH'] = saved; forgetWhich(); open = true; go(); }, 1500);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  expect(seen.paths[0]).toBe(saved);
}, 30000);

test('a warm agent started before a reload put its PATH back goes once its turn ends', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  let finish!: () => void;
  const seen = recording(new Promise<void>((resolve) => { finish = resolve; }));
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => seen.paths.length === 1, 10000);
  // A reload that changed the PATH while the agent started, then failed and put it back.
  const before = harness.core.providers.snapshot();
  process.env['PATH'] = [join(harness.dataDir, 'other-bin'), saved].join(delimiter);
  harness.core.providers.restore(before);
  expect(process.env['PATH']).toBe(saved);
  finish();
  await waitFor(() => harness!.core.journal.listTurns(threadId).every((turn) => turn.status === 'done'), 10000);
  await waitFor(() => seen.released.includes(threadId), 10000);
}, 30000);

test('a turn with no reload put back keeps its warm agent', async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const seen = recording();
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness!.core.journal.listTurns(threadId).some((turn) => turn.status === 'done'), 10000);
  await new Promise((resolve) => setTimeout(resolve, 200));
  expect(seen.released).not.toContain(threadId);
}, 30000);
