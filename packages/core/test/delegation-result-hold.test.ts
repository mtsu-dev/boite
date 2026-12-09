import { expect, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG, type AgentLetter, type DelegatedAgent, type ThreadSummary } from '@boite/contracts';
import type { Core } from '../src/core.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { QuestionAsk, TurnContext, TurnResult } from '../src/drivers/types.ts';
import { HELD_RESULT, holdResults, RESULT_HOLD } from '../src/delegation/pending-mail.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';

/** An idle parent with `count` children at work on a driver that never steers. */
async function setup(count = 2) {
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
  const ids: string[] = [];
  for (const task of ['Read the parser', 'Read the printer', 'Read the lexer', 'Read the cache', 'Read the router'].slice(0, count)) {
    ids.push((await client.call('delegation.spawn', { threadId, task, requestId: task })).thread.id);
  }
  await waitFor(() => ids.every(id => turns.has(id)));
  const wakes = () => (prompts.get(threadId) ?? []).filter(prompt => prompt.includes('Boite delegation messages'));
  const results = () => h.core.delegation.get(threadId).messages.filter(letter => letter.origin === 'result');
  return { h, client, threadId, ids, firstId: ids[0]!, secondId: ids[1]!, turns, wakes, results, async stop() { await h.stop(); restore(); } };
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

test('a question after four held results goes in the batch they join, within the usual four letters', async () => {
  const s = await setup(5);
  try {
    for (const [at, id] of s.ids.slice(0, 4).entries()) {
      s.turns.get(id)!.finish(`RESULT-${at}`);
      await waitFor(() => s.results().filter(letter => letter.error === HELD_RESULT).length === at + 1);
    }
    expect(s.wakes()).toHaveLength(0);
    const ask: QuestionAsk = { text: 'Tabs or spaces?', options: [], allowText: true, multiple: false };
    void s.turns.get(s.ids[4]!)!.ctx.askQuestion(ask);
    await waitFor(() => s.wakes().length === 1);
    // Before: the four oldest results filled the prompt and the question that sent them waited for the next turn.
    expect(s.wakes()[0]).toContain('Tabs or spaces?');
    expect(['RESULT-0', 'RESULT-1', 'RESULT-2', 'RESULT-3'].filter(text => s.wakes()[0]!.includes(text))).toEqual(['RESULT-0', 'RESULT-1', 'RESULT-2']);
  } finally { await s.stop(); }
});

test('the last result to come joins the first of two prompts when five wait', async () => {
  const s = await setup(5);
  try {
    for (const [at, id] of s.ids.slice(0, 4).entries()) {
      s.turns.get(id)!.finish(`RESULT-${at}`);
      await waitFor(() => s.results().filter(letter => letter.error === HELD_RESULT).length === at + 1);
    }
    s.turns.get(s.ids[4]!)!.finish('RESULT-4');
    await waitFor(() => s.wakes().length === 1);
    // Before: the four oldest filled the prompt and the result that ended the hold waited for the next turn.
    expect(['RESULT-0', 'RESULT-1', 'RESULT-2', 'RESULT-3', 'RESULT-4'].filter(text => s.wakes()[0]!.includes(text))).toEqual(['RESULT-0', 'RESULT-1', 'RESULT-2', 'RESULT-4']);
    s.turns.get(s.threadId)!.finish('Read.');
    await waitFor(() => s.wakes().length === 2);
    expect(s.wakes()[1]).toContain('RESULT-3');
  } finally { await s.stop(); }
});

test.each(['crash', 'handoff'] as const)('a result held across a %s goes once', async mode => {
  const s = await setup();
  const old = s.turns.get(s.secondId);
  let next: Awaited<ReturnType<typeof startTestCore>> | undefined;
  try {
    s.turns.get(s.firstId)!.finish('PRE-RESTART');
    await waitFor(() => s.results()[0]?.error === HELD_RESULT);
    if (mode === 'handoff') await s.h.core.threads.handoff.begin(0);
    else s.h.core.journal.close();
    s.client.close();
    await s.h.server.stop();
    await s.h.core.close();
    next = await startTestCore({ dataDir: s.h.dataDir });
    const config = next.core.delegation.config(s.threadId);
    if (mode === 'crash') {
      // A crash pauses the team: its held result waits for the resume, then goes.
      expect(config.pausedBy).toBe('restart');
      await (await next.connect()).call('delegation.resume', { threadId: s.threadId });
      await waitFor(() => s.wakes().length === 1);
    } else {
      // A handoff carries the sibling on, and the result still waits for it.
      expect(config.paused).toBe(false);
      await waitFor(() => s.turns.get(s.secondId) !== old);
      expect(s.wakes()).toHaveLength(0);
      s.turns.get(s.secondId)!.finish('POST-RESTART');
      await waitFor(() => s.wakes().length === 1);
      expect(s.wakes()[0]).toContain('POST-RESTART');
    }
    expect(s.wakes()[0]).toContain('PRE-RESTART');
    s.turns.get(s.threadId)!.finish('Read.');
    await waitFor(() => next!.core.delegation.get(s.threadId).messages.some(letter => letter.text.includes('PRE-RESTART') && letter.status === 'delivered'));
    await Bun.sleep(1_200);
    expect(s.wakes()).toHaveLength(1);
  } finally { await next?.stop(); await s.stop(); }
});

test('a sibling on another machine still settling its worktree after its turn keeps the result held', () => {
  const now = Date.now();
  const parent = { id: 'parent', status: 'idle', parentThreadId: null, archived: false, promptCache: null } as unknown as ThreadSummary;
  const result = { id: 'letter', origin: 'result', from: { threadId: 'local-child' }, createdAt: now, error: null } as unknown as AgentLetter;
  const remote = (state: 'active' | 'kept') => ({
    thread: { id: 'remote-child', status: 'idle', archived: false }, lastTurn: { status: 'done' },
    worktree: { branch: 'boite/remote-child', path: '/elsewhere', base: 'abc', state },
  }) as unknown as DelegatedAgent;
  const core = (agent: DelegatedAgent) => ({
    journal: { db: { query: () => ({ all: () => [], get: () => null }) }, getThread: () => null },
    delegation: { remote: { parentOf: () => undefined, members: () => [agent] }, childStopped: () => false, worktrees: { isSettling: () => false } },
  }) as unknown as Core;
  const held: string[] = [];
  // Before: an idle child elsewhere counted as done while its worktree still settled, and its result came in a second turn.
  expect(holdResults(core(remote('active')), parent, [result], (letter, why) => held.push(why))).toBe(true);
  expect(held).toEqual([HELD_RESULT]);
  expect(holdResults(core(remote('kept')), parent, [result], () => {})).toBe(false);
});

test('a question behind 100 held results still wakes the idle parent at once', async () => {
  const s = await setup();
  try {
    for (let i = 0; i < 100; i++) s.h.core.delegation.send({ threadId: s.firstId, toThreadId: s.threadId, requestId: `result:burst:${i}`, text: `RESULT-${i}` }, 'result');
    await waitFor(() => s.results().filter(letter => letter.error === HELD_RESULT).length === 100);
    void s.turns.get(s.secondId)!.ctx.askQuestion({ text: 'URGENT-101', options: [], allowText: true, multiple: false });
    // Before: the inbox read the 100 oldest letters only, all held results, and the question waited behind them.
    await waitFor(() => s.wakes().length === 1);
    expect(s.wakes()[0]).toContain('URGENT-101');
  } finally { await s.stop(); }
});

test('results a prompt left over go in the next turn while their sibling still works', async () => {
  const s = await setup(5);
  try {
    for (const [at, id] of s.ids.slice(0, 4).entries()) {
      s.turns.get(id)!.finish(`RESULT-${at}`);
      await waitFor(() => s.results().filter(letter => letter.error === HELD_RESULT).length === at + 1);
    }
    void s.turns.get(s.ids[4]!)!.ctx.askQuestion({ text: 'Tabs or spaces?', options: [], allowText: true, multiple: false });
    await waitFor(() => s.wakes().length === 1);
    expect(s.wakes()[0]).not.toContain('RESULT-3');
    await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: s.ids[4]!, requestId: 'answer', text: 'Use tabs.' });
    s.turns.get(s.threadId)!.finish('Asked.');
    // Before: the leftover result was held again while the child that asked went on working.
    await waitFor(() => s.wakes().length === 2);
    expect(s.wakes()[1]).toContain('RESULT-3');
  } finally { await s.stop(); }
});

test('a result left over by a prompt goes next turn when the question shares its millisecond', async () => {
  const s = await setup();
  const now = Date.now;
  try {
    try {
      const at = now();
      Date.now = () => at;
      for (let i = 1; i <= 4; i++) s.h.core.delegation.send({ threadId: s.firstId, toThreadId: s.threadId, requestId: `result:same-time:${i}`, text: `RESULT-${i}` }, 'result');
      void s.turns.get(s.secondId)!.ctx.askQuestion({ text: 'SAME-MILLISECOND', options: [], allowText: true, multiple: false });
      await waitFor(() => s.wakes().length === 1);
    } finally { Date.now = now; }
    expect(s.wakes()[0]).toContain('SAME-MILLISECOND');
    expect(s.wakes()[0]).not.toContain('RESULT-4');
    await s.client.call('delegation.send', { threadId: s.threadId, toThreadId: s.secondId, requestId: 'answer', text: 'Use tabs.' });
    s.turns.get(s.threadId)!.finish('Asked.');
    // Before: created_at alone tied with the question, so the leftover looked new and was held again.
    await waitFor(() => s.wakes().length === 2);
    expect(s.wakes()[1]).toContain('RESULT-4');
  } finally { Date.now = now; await s.stop(); }
});

test('a quiet result sent only to the chat does not release held results', async () => {
  const s = await setup();
  try {
    s.turns.get(s.firstId)!.finish('HELD-FIRST');
    await waitFor(() => s.results()[0]?.error === HELD_RESULT);
    await Bun.sleep(5);
    const quiet = s.h.core.delegation.send({ threadId: s.firstId, toThreadId: s.threadId, requestId: 'result:quiet-progress', text: 'PR still watched.' }, 'result', { quiet: true });
    expect(quiet.status).toBe('delivered');
    // Before: the quiet letter, delivered when journaled, counted as a sent prompt and released the held result.
    await Bun.sleep(1_250);
    expect(s.wakes()).toHaveLength(0);
    expect(s.results().find(letter => letter.text.includes('HELD-FIRST'))?.error).toBe(HELD_RESULT);
  } finally { await s.stop(); }
});
