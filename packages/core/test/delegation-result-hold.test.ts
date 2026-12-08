import { expect, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import { setDriver } from '../src/drivers/index.ts';
import type { QuestionAsk, TurnContext, TurnResult } from '../src/drivers/types.ts';
import { HELD_RESULT, RESULT_HOLD } from '../src/delegation/pending-mail.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';

/** An idle parent with two children at work on a driver that never steers. */
async function setup() {
  const h = await startTestCore();
  const turns = new Map<string, { ctx: TurnContext; finish: (text: string) => void }>();
  const prompts = new Map<string, string[]>();
  const restore = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    const done = Promise.withResolvers<TurnResult>();
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    turns.set(ctx.thread.id, { ctx, finish(text) {
      const message = ctx.emit.startMessage('assistant');
      ctx.emit.part(message, 0, { type: 'text', text });
      ctx.emit.complete(message, 'complete');
      done.resolve({ status: 'done', sessionId: null, usage: null });
    } });
    return { done: done.promise, stop() { done.resolve({ status: 'stopped', sessionId: null, usage: null }); } };
  } });
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
  const first = await client.call('delegation.spawn', { threadId, task: 'Read the parser', requestId: 'first' });
  const second = await client.call('delegation.spawn', { threadId, task: 'Read the printer', requestId: 'second' });
  await waitFor(() => turns.has(first.thread.id) && turns.has(second.thread.id));
  const wakes = () => (prompts.get(threadId) ?? []).filter(prompt => prompt.includes('Boite delegation messages'));
  const results = () => h.core.delegation.get(threadId).messages.filter(letter => letter.origin === 'result');
  return { h, threadId, firstId: first.thread.id, secondId: second.thread.id, turns, wakes, results, async stop() { await h.stop(); restore(); } };
}

test('an idle parent gets one turn with both results once the last child finishes', async () => {
  const s = await setup();
  try {
    s.turns.get(s.firstId)!.finish('PARSER-RESULT');
    await waitFor(() => s.results()[0]?.error === HELD_RESULT);
    // Before: the first result opened a parent turn while its sibling still worked.
    await Bun.sleep(1_500);
    expect(s.wakes()).toHaveLength(0);
    expect(s.results()).toMatchObject([{ status: 'received', error: HELD_RESULT }]);
    s.turns.get(s.secondId)!.finish('PRINTER-RESULT');
    await waitFor(() => s.wakes().length === 1);
    expect(s.wakes()[0]).toContain('PARSER-RESULT');
    expect(s.wakes()[0]).toContain('PRINTER-RESULT');
    await Bun.sleep(1_200);
    expect(s.wakes()).toHaveLength(1);
    expect(s.results().every(letter => letter.status !== 'received')).toBe(true);
  } finally { await s.stop(); }
});

test('a held result goes after the hold cap while its sibling still works', async () => {
  const { maxMs } = RESULT_HOLD;
  RESULT_HOLD.maxMs = 1_500;
  const s = await setup();
  try {
    s.turns.get(s.firstId)!.finish('PARSER-RESULT');
    await waitFor(() => s.results()[0]?.error === HELD_RESULT);
    expect(s.wakes()).toHaveLength(0);
    await waitFor(() => s.wakes().length === 1, 5_000);
    expect(s.wakes()[0]).toContain('PARSER-RESULT');
    expect(s.h.core.journal.getThread(s.secondId)?.status).toBe('running');
  } finally { RESULT_HOLD.maxMs = maxMs; await s.stop(); }
});

test('a held result goes at once when the parent prompt cache is about to lapse', async () => {
  const s = await setup();
  try {
    // A cache that lapses within the minute automatic compaction keeps before expiry.
    const parent = s.h.core.threads.require(s.threadId);
    s.h.core.journal.putThread({ ...parent, promptCache: { at: Date.now() - 270_000, ttlSeconds: 300, source: 'documented', readTokens: 0, model: parent.model, accountId: parent.accountId } });
    s.turns.get(s.firstId)!.finish('PARSER-RESULT');
    await waitFor(() => s.wakes().length === 1);
    expect(s.wakes()[0]).toContain('PARSER-RESULT');
  } finally { await s.stop(); }
});

test('a sibling question flushes the held result in the same parent turn', async () => {
  const s = await setup();
  try {
    s.turns.get(s.firstId)!.finish('PARSER-RESULT');
    await waitFor(() => s.results()[0]?.error === HELD_RESULT);
    const ask: QuestionAsk = { text: 'Tabs or spaces?', options: [], allowText: true, multiple: false };
    void s.turns.get(s.secondId)!.ctx.askQuestion(ask);
    await waitFor(() => s.wakes().length === 1);
    expect(s.wakes()[0]).toContain('PARSER-RESULT');
    expect(s.wakes()[0]).toContain('Tabs or spaces?');
  } finally { await s.stop(); }
});
