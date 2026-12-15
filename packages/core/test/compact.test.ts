import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { CACHE_EXPIRY_MIN_CACHE_SECONDS, CACHE_EXPIRY_MIN_TOKENS, checkSettingsPatch, DEFAULT_DELEGATION_CONFIG, effectiveCompaction, followedPatch, effectiveSetting, type AutoCompact, type CompactionPolicy } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { AUTO_COMPACT } from '../src/threads/auto-compact.ts';
import { setDriver } from '../src/drivers/index.ts';
import { echoDriver } from '../src/drivers/echo.ts';
import { makeAgent, settled } from './agent-fixture.ts';
let h: TestCore;
beforeEach(async () => { h = await startTestCore(); });
afterEach(async () => { await h.stop(); });
test('coordination instructions never become native compaction arguments', async () => {
  const prompts: string[] = [];
  const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
    prompts.push(ctx.prompt);
    return echoDriver.startTurn(ctx);
  } });
  const client = await h.connect();
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: true });
    const { threadId } = await echoThread(h, client);
    h.core.coordination.configure(threadId, { mode: 'brief', resources: '', remote: false, paused: false });
    let done = client.next('turn.finished', t => t.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'remember this' });
    await done;
    expect(prompts[0]).toContain('boite threads send');
    done = client.next('turn.finished', t => t.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await done;
    expect(prompts[1]).toBe('[compact]');
  } finally { restore(); client.close(); }
});
test('compaction rejects missing sessions and stale selections, and preserves history on success', async () => {
  const client = await h.connect();
  const { threadId } = await echoThread(h, client);
  const refusal = async () => { try { await client.call('threads.compact', { threadId, expectedSelectionVersion: 0 }); return ''; } catch (e) { return String(e); } };
  expect(await refusal()).toContain('no native session');
  let done = client.next('turn.finished', (t) => t.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: 'remember this' }); await done;
  const before = await client.call('threads.get', { threadId });
  done = client.next('turn.finished', (t) => t.threadId === threadId);
  await client.call('threads.compact', { threadId });
  expect((await done).status).toBe('done');
  const after = await client.call('threads.get', { threadId });
  expect(after.messages[0]).toEqual(before.messages[0]);
  // Asked by hand, it still opens on Boite's labelled note: no bubble the user never typed, nothing /undo takes back.
  const opening = after.messages.find(m => m.turnId === after.turns.at(-1)!.id && m.role !== 'assistant')!;
  expect(opening.role).toBe('system');
  expect(opening.parts[0]).toMatchObject({ type: 'text', text: '[compact]', displayText: 'Compact context' });
  expect(after.messages.filter(m => m.role === 'user')).toHaveLength(1);
  expect(after.sessionId).toBe(before.sessionId);
  expect(after.messages.flatMap(m => m.parts).some(p => p.type === 'compaction')).toBe(true);
  await client.call('threads.update', { threadId, effort: 'low' });
  expect(await refusal()).toContain('selection changed');
  done = client.next('turn.finished', (t) => t.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: '[sleep:200]' });
  try { await client.call('threads.compact', { threadId }); throw new Error('accepted a busy session'); }
  catch (e) { expect(String(e)).toContain('in-flight'); }
  await done; client.close();
});

test('a new install compacts before the prompt cache expires, and a saved choice keeps its value', async () => {
  const client = await h.connect();
  const cacheExpiry: AutoCompact = { tokens: null, moments: ['cache-expiry'] };
  expect((await client.call('settings.get', {})).autoCompact).toEqual(cacheExpiry);
  // Settings an older core saved without this one, and a save of another setting, still read the default.
  h.core.journal.setSetting('settings', { shortAnswers: false });
  expect(h.core.settings.get().autoCompact).toEqual(cacheExpiry);
  expect((await client.call('settings.set', { muteAgents: false })).autoCompact).toEqual(cacheExpiry);
  // That save stores no copy of the default, so a later default still reaches this install.
  expect(Object.hasOwn(h.core.journal.getSetting('settings') as object, 'autoCompact')).toBe(false);
  // Off as an older core stored it (null), off as saved here, and a rule of the user's own, all stay.
  h.core.journal.setSetting('settings', { autoCompact: null });
  expect(h.core.settings.get().autoCompact).toBeNull();
  await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['turn-end'] } });
  expect((await client.call('settings.set', { autoCompact: null })).autoCompact).toBeNull();
  expect((await client.call('settings.set', { muteAgents: true })).autoCompact).toBeNull();
  expect((await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['turn-end'] } })).autoCompact).toEqual({ tokens: 200_000, moments: ['turn-end'] });
  expect(h.core.settings.get().autoCompact).toEqual({ tokens: 200_000, moments: ['turn-end'] });
  client.close();
});

describe('automatic compaction', () => {
  const saved = { ...AUTO_COMPACT };
  beforeEach(() => { AUTO_COMPACT.settleMs = 20; });
  afterEach(() => { Object.assign(AUTO_COMPACT, saved); });
  const pause = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
  /**
   * One prompt run to its end; echo reads 100 tokens plus one per character.
   * It waits for the turn it started: the first `turn.finished` of the thread
   * can be an earlier turn's, still on its way to the client.
   */
  async function turn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
    const started = await client.call('turns.start', { threadId, prompt });
    await waitFor(() => h.core.journal.listTurns(threadId).find(t => t.id === started.id)?.finishedAt != null, 10_000);
  }
  const compactions = async (client: CoreClient, threadId: string) =>
    (await client.call('threads.get', { threadId })).turns.filter(t => t.execution?.operation === 'compact');
  async function quiet(client: CoreClient): Promise<{ threadId: string }> {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    return echoThread(h, client);
  }

  test('the threshold leaves a small context alone and compacts a large one once, as Boite', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: ['turn-end'] } });
    await turn(client, threadId, 'short');
    await pause(120);
    expect(await compactions(client, threadId)).toEqual([]);

    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await turn(client, threadId, 'x'.repeat(950));
    expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
    const thread = await client.call('threads.get', { threadId });
    const turns = thread.turns.filter(t => t.execution?.operation === 'compact');
    expect(turns).toHaveLength(1);
    const opening = thread.messages.find(m => m.turnId === turns[0]!.id && m.role !== 'assistant')!;
    expect(opening.role).toBe('system');
    expect(opening.parts[0]).toMatchObject({ type: 'text', displayText: 'Automatic compaction' });
    expect(thread.messages.flatMap(m => m.parts).find(p => p.type === 'compaction')).toMatchObject({ trigger: 'auto' });
    client.close();
  });

  test('a prompt sent before the delay runs first, and the compaction follows it', async () => {
    AUTO_COMPACT.settleMs = 150;
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    // Start after settlement, before the timer can fire even on a busy runner.
    const auto = h.core.threads.autoCompact;
    const armed = new Promise<void>(resolve => onceArmed(threadId, resolve));
    await Promise.all([
      turn(client, threadId, 'first'),
      armed.then(() => {
        expect(auto.planned(threadId)).toBe(true);
        h.core.threads.startTurn(threadId, 'second');
        expect(auto.planned(threadId)).toBe(false);
      })
    ]);
    await compacted;
    // No size condition, so only the rule that a compaction never chains keeps this at one.
    await pause(400);
    const turns = (await client.call('threads.get', { threadId })).turns;
    expect(turns.map(t => t.execution?.operation ?? 'prompt')).toEqual(['prompt', 'prompt', 'compact']);
    client.close();
  });

  test('work left in the background waits for its own moment', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    const task = { id: 'bg1', kind: 'shell' as const, description: 'watch', toolId: null, startedAt: Date.now() };
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
    h.core.threads.agentState.noteBackground(threadId, [task]);
    await turn(client, threadId, 'start the watch');
    await pause(120);
    expect(await compactions(client, threadId)).toEqual([]);

    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['background'] } });
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await turn(client, threadId, 'keep watching');
    expect((await compacted).status).toBe('done');
    client.close();
  });

  test('with a token limit, the turn-end and background moments compact from where a background copy starts', async () => {
    let reading = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.prompt === '[compact]') return echoDriver.startTurn(ctx);
      return echoDriver.startTurn({ ...ctx, context: use => ctx.context({ ...use, tokens: reading }) });
    } });
    const client = await h.connect();
    try {
      const { threadId } = await quiet(client);
      const automatic = () => {
        const last = h.core.journal.lastTurn(threadId);
        return last?.execution?.operation === 'compact' && last.execution.automatic === true && last.status === 'done';
      };
      // The band starts at 85% of the limit, 170000 here, above the 64000 floor.
      await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['turn-end', 'background'] } });
      reading = 150_000;
      await turn(client, threadId, 'below the band');
      await pause(120);
      expect(await compactions(client, threadId)).toEqual([]);

      reading = 180_000;
      await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['background'] } });
      h.core.threads.agentState.noteBackground(threadId, [{ id: 'bg1', kind: 'shell', description: 'watch', toolId: null, startedAt: Date.now() }]);
      const finished = client.next('turn.finished', t => t.threadId === threadId);
      await client.call('turns.start', { threadId, prompt: 'start the watch' });
      const watched = await finished;
      await waitFor(automatic, 2000);
      // The settle delay still lets a queued prompt go first.
      expect(h.core.journal.lastTurn(threadId)!.queuedAt).toBeGreaterThanOrEqual(watched.finishedAt! + AUTO_COMPACT.settleMs);

      h.core.threads.agentState.noteBackground(threadId, []);
      await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['turn-end'] } });
      await turn(client, threadId, 'the watch ended');
      await waitFor(automatic, 2000);
      expect(await compactions(client, threadId)).toHaveLength(2);
    } finally { restore(); client.close(); }
  });

  /**
   * Runs `change` in the core right after the thread's next finished turn arms
   * its timer, in the same tick, so a slow runner cannot let the delay lapse first.
   */
  function onceArmed(threadId: string, change: () => void): void {
    const auto = h.core.threads.autoCompact;
    const original = auto.turnFinished;
    auto.turnFinished = function (thread, finished) {
      original.call(this, thread, finished);
      if (thread.id !== threadId) return;
      auto.turnFinished = original;
      change();
    };
  }

  test('a moment switched off, or work that ended, before the delay is up starts nothing', async () => {
    AUTO_COMPACT.settleMs = 150;
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
    // Echo's cache lives 300 s, so the only moment left is minutes away.
    onceArmed(threadId, () => h.core.settings.set({ autoCompact: { tokens: null, moments: ['cache-expiry'] } }));
    await turn(client, threadId, 'first');
    await pause(400);
    expect(await compactions(client, threadId)).toEqual([]);

    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['background'] } });
    h.core.threads.agentState.noteBackground(threadId, [{ id: 'bg1', kind: 'shell', description: 'watch', toolId: null, startedAt: Date.now() }]);
    onceArmed(threadId, () => h.core.threads.agentState.noteBackground(threadId, []));
    await turn(client, threadId, 'second');
    await pause(400);
    expect(await compactions(client, threadId)).toEqual([]);
    client.close();
  });

  test('an idle thread compacts just before its prompt cache lapses', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: null } });
    // Echo's cache lives 300 s: the margin puts the moment 200 ms after the turn.
    AUTO_COMPACT.cacheMarginMs = 300_000 - 200;
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    const finished = client.next('turn.finished', t => t.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    const hello = await finished;
    const compaction = await compacted;
    expect(compaction.execution?.automatic).toBe(true);
    // The cache's clock starts when the turn ends: the compaction opens at the
    // cache moment, not before. Polling for "nothing yet" a little after the
    // turn raced the 200 ms on a slow runner.
    expect(compaction.queuedAt).toBeGreaterThanOrEqual(hello.finishedAt! + 300_000 - AUTO_COMPACT.cacheMarginMs);
    client.close();
  });

  test('cache expiry leaves a conversation under its floor alone: 100 000 tokens by default, the rule\'s own when it names one', async () => {
    // A conversation nobody reopens paid for its summary at the cache's last minute, whatever its size.
    let reading = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.prompt === '[compact]') return echoDriver.startTurn(ctx);
      return echoDriver.startTurn({ ...ctx, context: use => ctx.context({ ...use, tokens: reading }) });
    } });
    const client = await h.connect();
    try {
      const { threadId } = await quiet(client);
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinCacheSeconds: null } });
      AUTO_COMPACT.cacheMarginMs = 300_000 - 200;
      expect(CACHE_EXPIRY_MIN_TOKENS.agent).toBe(100_000);
      reading = CACHE_EXPIRY_MIN_TOKENS.agent - 1;
      await turn(client, threadId, 'below the default floor');
      await pause(500);
      expect(await compactions(client, threadId)).toEqual([]);

      let compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
      reading = CACHE_EXPIRY_MIN_TOKENS.agent;
      await turn(client, threadId, 'at the default floor');
      expect((await compacted).execution?.automatic).toBe(true);

      // The owner's own floor, lower or higher, replaces the default.
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: 150_000, cacheExpiryMinCacheSeconds: null } });
      reading = 120_000;
      await turn(client, threadId, 'below a raised floor');
      await pause(500);
      expect(await compactions(client, threadId)).toHaveLength(1);
      compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: 5_000, cacheExpiryMinCacheSeconds: null } });
      reading = 5_000;
      await turn(client, threadId, 'at a lowered floor');
      expect((await compacted).status).toBe('done');
    } finally { restore(); client.close(); }
  }, 20_000);

  test('cache expiry leaves a short prompt cache alone: an hour by default, the rule\'s own minimum when it names one', async () => {
    // On a 5 minute cache the moment came 4 minutes after an answer, often while the owner was still reading it.
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null } });
    // Echo's cache lives 300 s: the margin puts the moment 200 ms after the turn.
    AUTO_COMPACT.cacheMarginMs = 300_000 - 200;
    expect(CACHE_EXPIRY_MIN_CACHE_SECONDS).toBe(3600);
    await turn(client, threadId, 'a five minute cache');
    await pause(500);
    expect(await compactions(client, threadId)).toEqual([]);

    // A minimum the cache reaches, then any lifetime, compact it again.
    let compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: 300 } });
    await turn(client, threadId, 'a minimum the cache reaches');
    expect((await compacted).execution?.automatic).toBe(true);
    compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: null } });
    await turn(client, threadId, 'any lifetime');
    expect((await compacted).status).toBe('done');
    // One above the cache's lifetime leaves it alone again.
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: 301 } });
    await turn(client, threadId, 'just short of the minimum');
    await pause(500);
    expect(await compactions(client, threadId)).toHaveLength(2);
    client.close();
  }, 20_000);

  test('a mochi idle until its cache lapses compacts from its floor without the cache-expiry moment, never during a turn', async () => {
    // 155 cold wakes of the real mochis wrote 103 000 tokens each into the cache, 156 $ over six weeks (C5).
    let reading = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.prompt === '[compact]') return echoDriver.startTurn(ctx);
      return echoDriver.startTurn({ ...ctx, context: use => ctx.context({ ...use, tokens: reading }) });
    } });
    const client = await h.connect();
    try {
      // The policy of the real mochis: a token limit, no idle moment. Echo's
      // cache lives 300 s: taken as long enough here, its last minute 200 ms after a turn.
      await client.call('settings.set', { autoCompact: { tokens: 160_000, moments: [], cacheExpiryMinCacheSeconds: 300 } });
      const { threadId: conversation } = await quiet(client);
      const { threadId: mochi } = await makeAgent(h, client);
      AUTO_COMPACT.cacheMarginMs = 300_000 - 200;

      reading = CACHE_EXPIRY_MIN_TOKENS.bot - 1;
      await turn(client, mochi, 'below the threshold');
      reading = CACHE_EXPIRY_MIN_TOKENS.bot;
      await turn(client, conversation, 'not a mochi');
      await pause(500);
      expect(await compactions(client, mochi)).toEqual([]);
      expect(await compactions(client, conversation)).toEqual([]);

      // A turn that opens before the moment disarms it; the compaction follows that turn, not during it.
      let held: Promise<unknown> | undefined;
      onceArmed(mochi, () => { held = client.call('turns.start', { threadId: mochi, prompt: '[sleep:600] still at work' }); });
      const compacted = client.next('turn.finished', t => t.threadId === mochi && t.execution?.operation === 'compact');
      await turn(client, mochi, 'above the threshold');
      await held;
      const compaction = await compacted;
      expect(compaction.execution?.automatic).toBe(true);
      const work = h.core.journal.listTurns(mochi).find(t => t.status === 'done' && t.execution?.operation !== 'compact' && t.queuedAt < compaction.queuedAt && t.finishedAt! - t.startedAt! >= 500)!;
      expect(work).toBeDefined();
      expect(compaction.queuedAt).toBeGreaterThanOrEqual(work.finishedAt! + 300_000 - AUTO_COMPACT.cacheMarginMs);

      // A cache shorter than the default hour, or automatic compaction off, leaves the mochi alone.
      await client.call('settings.set', { autoCompact: { tokens: 160_000, moments: [] } });
      await turn(client, mochi, 'a five minute cache');
      await client.call('settings.set', { autoCompact: null });
      await turn(client, mochi, 'compaction off');
      await pause(500);
      expect(await compactions(client, mochi)).toHaveLength(1);
    } finally { restore(); client.close(); }
  }, 20_000);

  test('a thread read before its compaction or a stop stays read: neither is news', async () => {
    // Read bots lit up again an hour later, when their prompt cache lapsed and the core compacted them.
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: null } });
    AUTO_COMPACT.cacheMarginMs = 300_000 - 200;
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await turn(client, threadId, 'hello');
    expect((await client.call('threads.get', { threadId })).unread).toBe(true);
    await client.call('threads.markRead', { threadId });
    expect((await compacted).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).unread).toBe(false);

    // The next cache moment minutes away again: only the stop settles here.
    AUTO_COMPACT.cacheMarginMs = saved.cacheMarginMs;
    const stopped = client.next('turn.finished', t => t.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: '[sleep:5000]' });
    await waitFor(() => h.core.threads.require(threadId).status === 'running');
    await client.call('turns.stop', { threadId });
    expect((await stopped).status).toBe('stopped');
    expect((await client.call('threads.get', { threadId })).unread).toBe(false);
    client.close();
  });

  test('a thread left above a limit set later compacts once when a client shows it, not at its next prompt', async () => {
    // A thread idle at 212k before a 200k limit existed made its next prompt wait a minute for the agent's own compaction.
    // Its turn armed the cache's moment minutes ahead: the lower limit must not wait for that timer.
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: 100_000, moments: ['cache-expiry'] } });
    await turn(client, threadId, 'x'.repeat(950));
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: ['cache-expiry'] } });
    await pause(120);
    expect(await compactions(client, threadId)).toEqual([]);
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await client.call('threads.focus', { threadId });
    expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
    client.close();
  });

  test('a shown thread whose last turn was stopped is left to the user, over its limit or not', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await turn(client, threadId, 'x'.repeat(950));
    const started = await client.call('turns.start', { threadId, prompt: `[sleep:5000] ${'x'.repeat(950)}` });
    const stopped = client.next('turn.finished', t => t.id === started.id);
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await stopped).status).toBe('stopped');
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
    expect((await client.call('threads.get', { threadId })).context?.tokens ?? 0).toBeGreaterThanOrEqual(1000);
    await client.call('threads.focus', { threadId });
    await pause(150);
    expect(await compactions(client, threadId)).toEqual([]);
    client.close();
  });

  test('a failed cache keepalive ping does not stand for the conversation\'s last turn', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await turn(client, threadId, 'x'.repeat(950));
    const pinged = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'keepalive');
    h.core.threads.startTurn(threadId, '[error]', { kind: 'keepalive' });
    expect((await pinged).status).toBe('error');
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
    expect((await client.call('threads.get', { threadId })).context?.tokens ?? 0).toBeGreaterThanOrEqual(1000);
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await client.call('threads.focus', { threadId });
    expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
    client.close();
  });

  test('a compaction that keeps more than the limit is not chained by the next looks', async () => {
    // Each look brings a new context reading; without a guard every one compacted again, with no prompt between.
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.turn.execution?.operation !== 'compact') return echoDriver.startTurn(ctx);
      return echoDriver.startTurn({ ...ctx, context: (use) => ctx.context({ ...use, tokens: 1_500 }) });
    } });
    const client = await h.connect();
    try {
      const { threadId } = await quiet(client);
      await turn(client, threadId, 'x'.repeat(950));
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
      const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
      await client.call('threads.focus', { threadId });
      await compacted;
      expect((await client.call('threads.get', { threadId })).context?.tokens).toBe(1_500);
      for (let look = 0; look < 3; look++) {
        await client.call('threads.focus', { threadId: null });
        await client.call('threads.focus', { threadId });
        await pause(60);
      }
      expect((await compactions(client, threadId)).map(t => t.status)).toEqual(['done']);
    } finally { restore(); client.close(); }
  });

  test('a shown thread whose agent names its compact command only after preparing still compacts', async () => {
    // An ACP session restored after a restart advertises `/compact` once prepared, after the focus that showed it.
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await turn(client, threadId, 'x'.repeat(950));
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
    const threads = h.core.threads;
    const refusal = threads.compactRefusal.bind(threads);
    threads.compactRefusal = () => 'this agent has not advertised a compact command';
    await client.call('threads.focus', { threadId });
    await pause(120);
    expect(await compactions(client, threadId)).toEqual([]);
    threads.compactRefusal = refusal;
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    threads.agentState.noteCommands(threadId, [{ name: 'compact', description: null, hint: null }]);
    expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
    client.close();
  });

  test('the token limit does not wait for the cache-expiry moment', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: 1000, moments: ['cache-expiry'] } });
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await turn(client, threadId, 'x'.repeat(950));
    expect((await compacted).status).toBe('done');
    expect((await compactions(client, threadId)).map(t => t.status)).toEqual(['done']);
    client.close();
  });

  test('cache expiry compacts a context below the independent token limit', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: 100_000, moments: ['cache-expiry'], cacheExpiryMinTokens: null, cacheExpiryMinCacheSeconds: null } });
    AUTO_COMPACT.cacheMarginMs = 300_000 - 50;
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
    await turn(client, threadId, 'short');
    expect((await compacted).status).toBe('done');
    expect((await compactions(client, threadId)).map(t => t.status)).toEqual(['done']);
    client.close();
  });

  test('working children do not block compaction, and their result waits until it finishes', async () => {
    let finishChild: (() => void) | undefined;
    let compactContext: Parameters<typeof echoDriver.startTurn>[0] | undefined;
    const compact = Promise.withResolvers<Awaited<ReturnType<typeof echoDriver.startTurn>['done']>>();
    const steered: string[] = [];
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.turn.execution?.operation === 'compact') {
        compactContext = ctx;
        return { done: compact.promise, stop() {}, async steer(text) { steered.push(text); return true; } };
      }
      if (ctx.thread.parentThreadId) {
        const child = Promise.withResolvers<Awaited<ReturnType<typeof echoDriver.startTurn>['done']>>();
        finishChild = () => {
          const id = ctx.emit.startMessage('assistant');
          ctx.emit.part(id, 0, { type: 'text', text: 'child result after compaction' });
          ctx.emit.complete(id, 'complete');
          child.resolve({ status: 'done', sessionId: 'child', usage: null });
        };
        return { done: child.promise, stop() { child.resolve({ status: 'stopped', sessionId: 'child', usage: null }); } };
      }
      return echoDriver.startTurn(ctx);
    } });
    const client = await h.connect();
    try {
      const { threadId } = await quiet(client);
      const { accountId, model } = h.core.threads.require(threadId);
      await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true,
        profiles: [{ id: 'worker', name: 'Worker', providerId: 'echo', accountId, model: model!, effort: null }] } });
      await client.call('delegation.spawn', { threadId, profileId: 'worker', task: 'Wait', requestId: 'child' });
      await waitFor(() => finishChild !== undefined);
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
      await turn(client, threadId, 'parent waits');
      await waitFor(() => compactContext !== undefined);
      expect(h.core.threads.canSteer(threadId)).toBe(false);
      expect(await h.core.threads.steer(threadId, 'must wait')).toBe(false);
      const delivered = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'delegation');
      finishChild!();
      await waitFor(() => h.core.delegation.hasMail(threadId));
      expect(compactContext!.coordination?.()).toBeNull();
      expect(steered).toEqual([]);
      // Disable future automatic compactions so only this held one is observed.
      await client.call('settings.set', { autoCompact: null });
      compact.resolve({ status: 'done', sessionId: compactContext!.sessionId, usage: null });
      expect((await delivered).status).toBe('done');
      expect(h.core.delegation.hasMail(threadId)).toBe(false);
      const thread = await client.call('threads.get', { threadId });
      expect(thread.messages.some(m => m.parts.some(p => p.type === 'text' && p.text.includes('child result after compaction')))).toBe(true);
    } finally { restore(); client.close(); }
  });

  test('an active goal keeps its next iteration: the core does not compact under it', async () => {
    const client = await h.connect();
    const { threadId } = await quiet(client);
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
    const get = h.core.activity.get.bind(h.core.activity);
    h.core.activity.get = id => id === threadId ? { ...get(id), goal: { objective: 'ship', status: 'active', iterations: 1, error: null } } : get(id);
    await turn(client, threadId, 'work');
    await pause(120);
    expect(await compactions(client, threadId)).toEqual([]);
    client.close();
  });

  test('type policies inherit live defaults, normalize complete overrides and reject malformed policies', async () => {
    const client = await h.connect();
    try {
      const policy: CompactionPolicy = { autoCompact: { tokens: 200_000, moments: ['cache-expiry', 'turn-end', 'turn-end'] }, backgroundCompaction: true, compactionSummary: 'Keep identifiers.' };
      const next = await client.call('settings.set', { compactionByType: { subagent: policy } });
      expect(next.compactionByType?.subagent?.autoCompact?.moments).toEqual(['turn-end', 'cache-expiry']);
      for (const bad of [null, [], { worker: policy }, { bot: {} }, { bot: { autoCompact: null } }, { bot: { autoCompact: 'on', backgroundCompaction: false } }, { bot: { autoCompact: null, backgroundCompaction: 1 } }, { bot: { ...policy, compactionSummary: 42 } }]) {
        expect(checkSettingsPatch({ compactionByType: bad } as never)).toMatchObject({ ok: false, field: 'compactionByType' });
      }
      expect(checkSettingsPatch({ compactionByType: {} })).toEqual({ ok: true, patch: { compactionByType: {} } });
      expect(followedPatch(next, { compactionByType: {} })).toEqual({ compactionByType: {} });
      expect(effectiveSetting(h.core.settings.get(), 'compactionByType')).toEqual(next.compactionByType);
      const common = { autoCompact: { tokens: 3000, moments: [] }, backgroundCompaction: false, compactionSummary: 'Keep decisions.' } satisfies CompactionPolicy;
      const settings = { ...common, compactionByType: next.compactionByType };
      expect(effectiveCompaction(settings, {})).toEqual(common);
      expect(effectiveCompaction(settings, { agentSessionId: 'bot' })).toEqual(common);
      expect(effectiveCompaction(settings, { parentThreadId: 'parent', agentSessionId: 'bot' })).toEqual(next.compactionByType!.subagent!);
    } finally { client.close(); }
  });

  test('a real delegated child inherits the common limit and compaction never delivers a second result', async () => {
    const client = await h.connect();
    try {
      const { threadId } = await quiet(client);
      const { accountId, model } = h.core.threads.require(threadId);
      await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true,
        profiles: [{ id: 'worker', name: 'Worker', providerId: 'echo', accountId, model: model!, effort: null }] } });
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
      const child = await client.call('delegation.spawn', { threadId, profileId: 'worker', task: 'x'.repeat(1100), requestId: 'compact-child' });
      const childId = child.thread.id;
      await waitFor(() => h.core.journal.lastTurn(childId)?.status === 'done');
      await pause(180);
      expect(await compactions(client, childId)).toHaveLength(1);
      await waitFor(() => !h.core.delegation.hasMail(threadId) && h.core.threads.require(threadId).status === 'idle');
      const view = await client.call('delegation.get', { threadId });
      const member = view.agents.find(a => a.thread.id === childId)!;
      expect(member.lastTurn?.execution?.operation).not.toBe('compact');
      expect(member.result).toContain('x'.repeat(1100));
      expect(view.messages.filter(letter => letter.origin === 'result' && letter.from.threadId === childId)).toHaveLength(1);
    } finally { client.close(); }
  });

  test('resolved driver and idle policies differ by type, explicit off and removal restore live inheritance', async () => {
    const client = await h.connect();
    const seen = new Map<string, (number | null | undefined)[]>();
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (ctx.turn.execution?.operation !== 'compact') seen.set(ctx.thread.id, [...(seen.get(ctx.thread.id) ?? []), ctx.autoCompactTokens?.()]);
      return echoDriver.startTurn(ctx);
    } });
    try {
      const { threadId } = await quiet(client);
      const { threadId: botId } = await makeAgent(h, client);
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] }, compactionByType: {
        agent: { autoCompact: { tokens: 2000, moments: [] }, backgroundCompaction: false },
        bot: { autoCompact: { tokens: null, moments: ['turn-end'] }, backgroundCompaction: false },
      } });
      await turn(client, threadId, 'x'.repeat(1100));
      await turn(client, botId, 'mochi work');
      await pause(180);
      expect(await compactions(client, threadId)).toHaveLength(0);
      expect(await compactions(client, botId)).toHaveLength(1);
      expect(seen.get(threadId)?.at(-1)).toBe(2000);
      expect(seen.get(botId)?.at(-1)).toBeNull();
      const before = (await client.call('agents.snapshot', {})).status[0]!.last;
      expect(before?.text).toContain('mochi work');
      await client.call('settings.set', { compactionByType: { bot: { autoCompact: null, backgroundCompaction: false } } });
      await turn(client, botId, 'x'.repeat(1100));
      await pause(100);
      expect(await compactions(client, botId)).toHaveLength(1);
      expect(seen.get(botId)?.at(-1)).toBeNull();
      // A prompt this long would start an automatic goal where the owner turned them on: this one only measures compaction.
      await client.call('settings.set', { autoCompact: { tokens: 1500, moments: [] }, compactionByType: {}, autoGoals: false });
      await turn(client, botId, 'x'.repeat(1500));
      await pause(180);
      expect(await compactions(client, botId)).toHaveLength(2);
      expect(seen.get(botId)?.at(-1)).toBe(1500);
      expect(settled(h, botId)).toBe(true);
    } finally { restore(); client.close(); }
  });

  test('the setting refuses a threshold out of range and an empty or unknown list of moments', () => {
    expect(checkSettingsPatch({ autoCompact: null }).ok).toBe(true);
    expect(checkSettingsPatch({ autoCompact: { tokens: 200_000, moments: [] } }))
      .toEqual({ ok: true, patch: { autoCompact: { tokens: 200_000, moments: [] } } });
    expect(checkSettingsPatch({ autoCompact: { tokens: 200_000, moments: ['cache-expiry', 'turn-end', 'turn-end'] } }))
      .toEqual({ ok: true, patch: { autoCompact: { tokens: 200_000, moments: ['turn-end', 'cache-expiry'] } } });
    expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: 80_000 } }))
      .toEqual({ ok: true, patch: { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: 80_000 } } });
    expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: null } }).ok).toBe(true);
    for (const floor of [999, 1500.5, '100k']) {
      expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinTokens: floor as never } })).toMatchObject({ ok: false, field: 'autoCompact' });
    }
    expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinCacheSeconds: 1800 } }))
      .toEqual({ ok: true, patch: { autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinCacheSeconds: 1800 } } });
    expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinCacheSeconds: null } }).ok).toBe(true);
    for (const life of [59, 86_401, 300.5, '1h']) {
      expect(checkSettingsPatch({ autoCompact: { tokens: null, moments: ['cache-expiry'], cacheExpiryMinCacheSeconds: life as never } }))
        .toMatchObject({ ok: false, field: 'autoCompact', message: expect.stringContaining('cacheExpiryMinCacheSeconds') });
    }
    for (const bad of [{ tokens: 999, moments: ['turn-end'] }, { tokens: 1.5e3 + 0.5, moments: ['turn-end'] }, { tokens: null, moments: [] }, { tokens: null, moments: ['mid-turn'] }, 'on']) {
      expect(checkSettingsPatch({ autoCompact: bad as never })).toMatchObject({ ok: false, field: 'autoCompact' });
    }
  });
});
