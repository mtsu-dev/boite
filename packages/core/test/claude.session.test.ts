import { describe, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Options } from '@anthropic-ai/claude-agent-sdk';
import type { Turn } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { restoredCost } from '../src/drivers/claude/mapping.ts';
import { priceUsage } from '../src/pricing/index.ts';
import { startTurn, waitFor } from './harness.ts';
import { thrown } from './settle.ts';
import {
  answerEach,
  assistant,
  calls,
  type FakeQuery,
  claudeThread,
  harness,
  init,
  openClaudeThread,
  queries,
  runTurn,
  scripted,
  sdk,
  success,
  toolResult,
  useClaudeHarness,
} from './fixtures/claude-query.ts';

useClaudeHarness();

describe('claude driver', () => {
  test.each([false, true])('an unfinished live control cannot change the next turn after Stop=%s', async stop => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const control = Promise.withResolvers<void>();
    const answered = Promise.withResolvers<void>();
    let changing = false;
    scripted(fake => {
      fake.emit(init('sess-control-owner'));
      if (queries.length !== 1) return;
      const set = fake.setPermissionMode.bind(fake);
      fake.setPermissionMode = async mode => {
        if (mode === 'bypassPermissions') {
          changing = true;
          await control.promise;
        }
        await set(mode);
        answered.resolve();
      };
    });
    const first = await client.call('turns.start', { threadId, prompt: 'First task' });
    await waitFor(() => calls[0]?.prompts.length === 1);
    await client.call('threads.update', { threadId, permissionMode: 'yolo' });
    await waitFor(() => changing);
    const previous = queries[0]!;
    if (stop) await client.call('turns.stop', { threadId });
    else previous.emit(success('sess-control-owner'));
    await waitFor(() => harness.core.journal.getTurn(first.id)?.status === (stop ? 'stopped' : 'done'));

    await client.call('threads.update', { threadId, permissionMode: 'default' });
    const next = await client.call('turns.start', { threadId, prompt: 'Next task' });
    // A control that never answers must not hold the next prompt or the finished turn.
    await waitFor(() => calls.some(call => call.prompts.some(prompt => prompt.endsWith('Next task'))));
    if (stop) expect(calls.at(-1)!.prompts.at(-1)).toContain('First task');
    expect(harness.core.journal.getTurn(next.id)?.status).toBe('running');
    control.resolve();
    await answered.promise;
    await Bun.sleep(0);
    // The former owner's delayed control lands on a retired transport, never on the next turn's.
    expect(queries.at(-1)).not.toBe(previous);
    expect(calls.at(-1)!.options.permissionMode).toBe('default');
    expect(queries.at(-1)!.setters).not.toContain('setPermissionMode bypassPermissions');
    expect(queries.flatMap(query => query.setters).some(setter => setter.startsWith('disableAllHooks'))).toBe(false);
    expect(harness.core.threads.require(threadId).permissionMode).toBe('default');
    expect(harness.core.journal.getTurn(next.id)?.execution?.permissionMode).toBe('default');
    queries.at(-1)!.emit(success('sess-control-owner'));
    await waitFor(() => harness.core.journal.getTurn(next.id)?.status === 'done');
  });

  test('permission mode changes reach a running query without another prompt and leave hooks alone', async () => {
    const { client, threadId } = await openClaudeThread();
    scripted(fake => fake.emit(init('sess-live-mode')));
    const turn = await client.call('turns.start', { threadId, prompt: 'Keep working' });
    await waitFor(() => calls[0]?.prompts.length === 1);
    // YOLO runs the CLI in bypassPermissions; entering it touches no hook setting.
    const expected = ['setPermissionMode bypassPermissions', 'setPermissionMode default'];
    for (const [index, mode] of (['yolo', 'default'] as const).entries()) {
      await client.call('threads.update', { threadId, permissionMode: mode });
      await waitFor(() => queries[0]!.setters.length === index + 1);
    }
    expect(queries[0]!.setters).toEqual(expected);
    expect(queries).toHaveLength(1);
    expect(calls[0]!.prompts).toEqual(['Keep working']);
    expect(queries[0]!.interrupts).toBe(0);
    const snapshot = await client.call('threads.get', { threadId });
    expect(snapshot.turns[0]).toMatchObject({ id: turn.id, status: 'running' });
    queries[0]!.emit(success('sess-live-mode'));
    await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  });
  test('effort and fast mode off reach a running query; fast mode on waits for the next turn', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    harness.core.providers.require('claude').models.find(model => model.id === 'claude-opus-5')!.speeds = [{ id: 'fast', label: 'Fast' }];
    await client.call('threads.update', { threadId, model: 'claude-opus-5', effort: 'low', speed: 'fast' });
    scripted(fake => fake.emit(init('sess-live-effort')), (fake, _prompt, index) => { if (index > 0) fake.emit(success('sess-live-effort')); });
    const turn = await client.call('turns.start', { threadId, prompt: 'Keep working' });
    await waitFor(() => calls[0]?.prompts.length === 1);
    expect(calls[0]!.options).toMatchObject({ effort: 'low', settings: { fastMode: true } });

    await client.call('threads.update', { threadId, effort: 'high' });
    await waitFor(() => queries[0]!.setters.includes('effortLevel high'));
    await client.call('threads.update', { threadId, speed: null });
    await waitFor(() => harness.core.journal.getTurn(turn.id)?.execution?.speed === null);
    expect(harness.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'high', speed: null });
    // A running CLI cannot be trusted to switch fast mode on: nothing is sent,
    // and the effort change queued behind it shows the speed one was handled.
    await client.call('threads.update', { threadId, speed: 'fast' });
    await client.call('threads.update', { threadId, effort: 'xhigh' });
    await waitFor(() => queries[0]!.setters.includes('effortLevel xhigh'));
    expect(queries[0]!.setters).toEqual(['effortLevel high', 'fastMode false', 'effortLevel xhigh']);
    expect(queries[0]!.interrupts).toBe(0);
    expect(calls[0]!.prompts).toEqual(['Keep working']);
    queries[0]!.emit(success('sess-live-effort'));
    await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
    expect(harness.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'xhigh', speed: null });

    // The next turn carries the speed, on the same process when the CLI reports it on.
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(queries).toHaveLength(1);
    expect(queries[0]!.setters).toEqual(['effortLevel high', 'fastMode false', 'effortLevel xhigh', 'fastMode true']);
  });

  test('a running CLI that keeps fast mode off moves the turn to a process launched with it', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    harness.core.providers.require('claude').models.find(model => model.id === 'claude-opus-5')!.speeds = [{ id: 'fast', label: 'Fast' }];
    await client.call('threads.update', { threadId, model: 'claude-opus-5' });
    scripted((fake) => { fake.fastStaysOff = true; }, answerEach('sess-fast-off'));
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    await client.call('threads.update', { threadId, speed: 'fast' });
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    // The setter was accepted and the frame that followed still said `off`.
    expect(queries[0]!.setters).toEqual(['fastMode true']);
    expect(queries).toHaveLength(2);
    expect(calls[1]!.options).toMatchObject({ resume: 'sess-fast-off', settings: { fastMode: true } });
    expect(calls.map(call => call.prompts)).toEqual([['first'], ['second']]);
    // Switching it off again needs no new process.
    await client.call('threads.update', { threadId, speed: null });
    expect(await runTurn(client, threadId, 'third')).toBe('done');
    expect(queries).toHaveLength(2);
    expect(queries[1]!.setters).toEqual(['fastMode false']);
  });

  test('legacy Fable reaches the SDK bare and changing models while Fast is active checks its state again', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    harness.core.journal.putThread({ ...harness.core.threads.require(threadId), model: 'claude/claude-fable-5-2', speed: 'fast' });
    scripted(fake => { fake.fastStaysOff = queries.length === 1; }, answerEach('sess-fable'));
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(calls[0]!.options).toMatchObject({ model: 'claude-fable-5-2', settings: { fastMode: true } });
    harness.core.journal.putThread({ ...harness.core.threads.require(threadId), model: 'claude/claude-opus-5' });
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(queries[0]!.setters).toEqual(['setModel claude-opus-5', 'fastMode true']);
    expect(calls[1]!.options).toMatchObject({ model: 'claude-opus-5', resume: 'sess-fable', settings: { fastMode: true } });
    expect(calls.map(call => call.prompts)).toEqual([['first'], ['second']]);
  });

  test('viewing initializes a prompt-free query and retains it across real turns at zero minutes', async () => {
    const { client, threadId } = await openClaudeThread();
    scripted(fake => fake.emit(init('sess-prepared')), answerEach('sess-prepared'));
    await client.call('threads.focus', { threadId });
    await waitFor(() => queries.length === 1);
    expect(calls[0]!.prompts).toEqual([]);
    expect(harness.core.journal.listTurns(threadId)).toHaveLength(0);
    expect(harness.core.journal.listMessages(threadId)).toHaveLength(0);
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(queries).toHaveLength(1);
    expect(calls[0]!.prompts).toEqual(['first', 'second']);
    await client.call('threads.focus', { threadId: null });
    await client.call('threads.focus', { threadId });
    expect(await runTurn(client, threadId, 'back')).toBe('done');
    expect(queries).toHaveLength(1);
    await client.call('threads.archive', { threadId });
    await waitFor(() => queries[0]!.closes > 0);
  });

  test('a prepared query applies the effort and speed selected before the first prompt', async () => {
    const { client, threadId } = await openClaudeThread();
    harness.core.providers.require('claude').models.find(model => model.id === 'claude-opus-5')!.speeds = [{ id: 'fast', label: 'Fast' }];
    await client.call('threads.update', { threadId, model: 'claude-opus-5' });
    scripted(fake => fake.emit(init('sess-prepared')), answerEach('sess-prepared'));
    await client.call('threads.focus', { threadId });
    await waitFor(() => queries.length === 1);
    await client.call('threads.update', { threadId, effort: 'high', speed: 'fast' });
    expect(await runTurn(client, threadId, 'real prompt')).toBe('done');
    expect(queries).toHaveLength(1);
    expect(queries[0]!.setters).toContain('effortLevel high');
    expect(queries[0]!.setters).toContain('fastMode true');
    expect(calls[0]!.options.settings).toEqual({ fastMode: false, autoMemoryEnabled: false });
    expect(calls[0]!.prompts).toHaveLength(1);
  });

  /** One plain turn on a thread set to `effort`, so the test can read what the SDK got. */
  async function turnWithEffort(effort: string | null): Promise<{ options: Options; prompt: string }> {
    const { client, threadId } = await openClaudeThread();
    const updated = await client.call('threads.update', { threadId, effort });
    expect(updated.effort).toBe(effort);

    scripted((fake) => {
      fake.emit(init('sess-effort'));
      fake.emit(success('sess-effort'));
      fake.end();
    });

    const { finished } = await startTurn(client, threadId, 'ping', 10000);
    expect((await finished).status).toBe('done');

    const call = calls[0];
    if (call === undefined) throw new Error('the driver never called the SDK');
    await waitFor(() => call.prompts.length > 0);
    return { options: call.options, prompt: call.prompts[0] ?? '' };
  }

  test('a named effort level goes to the SDK as an option and leaves the prompt alone', async () => {
    const { options, prompt } = await turnWithEffort('xhigh');
    expect(options.effort).toBe('xhigh');
    expect(prompt).toBe('ping');
  });

  test('ultrathink passes no effort option and appends the word to the prompt once', async () => {
    const { options, prompt } = await turnWithEffort('ultrathink');
    expect(options.effort).toBeUndefined();
    expect(prompt).toBe('ping ultrathink');
  });

  test('a thread with no effort sends none, so the CLI keeps its own default', async () => {
    const { options, prompt } = await turnWithEffort(null);
    expect(options.effort).toBeUndefined();
    expect(prompt).toBe('ping');
  });
  // -- warm sessions --------------------------------------------------------

  test('two turns on a warm thread share one query and one prompt stream', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });

    scripted(() => undefined, answerEach('sess-warm'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    expect(queries).toHaveLength(1);
    expect(calls[0]?.prompts).toEqual(['first', 'second']);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-warm');
  });

  test('a warm query reports a running total, and each turn is charged its own share', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });

    // The CLI counts `total_cost_usd` from the start of its process: 0.25, then 0.25 + 0.05.
    scripted(() => undefined, (fake, _prompt, index) => {
      fake.emit(init('sess-cost'));
      fake.emit(sdk({ ...(success('sess-cost') as object), total_cost_usd: index === 0 ? 0.25 : 0.3 }));
    });

    const costs: (number | null)[] = [];
    for (const prompt of ['first', 'second']) {
      const { finished } = await startTurn(client, threadId, prompt, 10000);
      costs.push((await finished).usage?.costUsdEquivalent ?? null);
    }

    expect(queries).toHaveLength(1);
    expect(costs[0]).toBeCloseTo(0.25, 10);
    expect(costs[1]).toBeCloseTo(0.05, 10);
  });

  test('a cold query that resumes a session is charged its own share, whether or not the CLI restored its totals', async () => {
    const { client, threadId } = await openClaudeThread();

    // Each turn uses 26 tokens. The second process restores the session (52 tokens held, 0.25 + 0.05);
    // the third has lost it and counts from zero. The fourth restores only what the third saved
    // (0.07 + 0.04), less than the session's turns add up to; the fifth restores the fourth's totals
    // and makes no request. The sixth reports zeroed totals, as a startup error does, and the seventh
    // still restores the fifth's (0.11 + 0.02). The eighth gets an older save back (52 tokens restored
    // where the last total held 78), so its own share is unknown.
    const held = (tokens: number) => ({ 'claude-test': { inputTokens: tokens, outputTokens: 0, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0, contextWindow: 0, maxOutputTokens: 0 } });
    const idle = { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
    const results = [
      { total_cost_usd: 0.25, modelUsage: held(26) },
      { total_cost_usd: 0.3, modelUsage: held(52) },
      { total_cost_usd: 0.07, modelUsage: held(26) },
      { total_cost_usd: 0.11, modelUsage: held(52) },
      { total_cost_usd: 0.11, modelUsage: held(52), usage: idle },
      { total_cost_usd: 0, modelUsage: {}, usage: idle },
      { total_cost_usd: 0.13, modelUsage: held(78) },
      { total_cost_usd: 0.14, modelUsage: held(78) },
    ];
    let turn = 0;
    scripted(() => undefined, (fake) => {
      fake.emit(init('sess-resumed'));
      fake.emit(sdk({ ...(success('sess-resumed') as object), ...results[turn++] }));
    });

    const costs: (number | null)[] = [];
    for (const prompt of ['first', 'second', 'third', 'fourth', 'fifth', 'sixth', 'seventh', 'eighth']) {
      const { finished } = await startTurn(client, threadId, prompt, 10000);
      costs.push((await finished).usage?.costUsdEquivalent ?? null);
    }

    expect(queries).toHaveLength(8);
    expect(costs[0]).toBeCloseTo(0.25, 10);
    expect(costs[1]).toBeCloseTo(0.05, 10);
    expect(costs[2]).toBeCloseTo(0.07, 10);
    expect(costs[3]).toBeCloseTo(0.04, 10);
    expect(costs[4]).toBeCloseTo(0, 10);
    expect(costs[5]).toBeCloseTo(0, 10);
    expect(costs[6]).toBeCloseTo(0.02, 10);
    expect(costs[7]).toBeNull();
  });

  test('a cost far above the turn\'s tokens at rates is recorded as unknown, and its log prices the tokens', async () => {
    const { client, threadId } = await openClaudeThread();
    // A running total charged again: $40 for 26 tokens, which rates price under a cent.
    scripted(() => undefined, (fake) => {
      fake.emit(init('sess-implausible'));
      fake.emit(sdk({ ...(success('sess-implausible') as object), total_cost_usd: 40 }));
    });
    const { finished } = await startTurn(client, threadId, 'first', 10000);
    const turn = await finished;
    expect(turn.usage).toMatchObject({ inputTokens: 11, costUsdEquivalent: null });
    const rates = priceUsage(turn.execution!.model, turn.usage!)!.cost;
    expect(rates).toBeGreaterThan(0);
    const [warned] = await harness.core.logs.select(record => record.event === 'turn.cost.implausible', 1);
    expect(warned).toMatchObject({ level: 'warn', turnId: turn.id, data: { reportedUsd: 40, ratesUsd: rates } });
    // The core logs the turn's end before its clients hear of it.
    const [logged] = await harness.core.logs.select(record => record.event === 'turn.finished' && record.turnId === turn.id, 1);
    expect(logged!.data).toMatchObject({ costUsdEquivalent: rates, costAtRates: true });
  });

  for (const warmProcessMinutes of [0, 5]) test(`a compaction records the tokens and cache lifetimes its running totals grew by, which its own usage leaves at zero (warm ${warmProcessMinutes} min)`, async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes });

    // Claude Code 2.1.316, measured 2026-10-31: `/compact` answers with a zeroed `usage` and no
    // iterations, while `modelUsage` and `total_cost_usd` grow by the summary request. A cold
    // process restores the session's totals, which the second turn's own usage shows; a warm
    // one keeps counting from its last result.
    const held = (input: number, output: number, read: number, write: number, hour: number) => ({
      'claude-opus-5-5': { inputTokens: input, outputTokens: output, cacheReadInputTokens: read, cacheCreationInputTokens: write,
        cacheCreationEphemeral5mInputTokens: write - hour, cacheCreationEphemeral1hInputTokens: hour, webSearchRequests: 0, costUSD: 0, contextWindow: 1_000_000, maxOutputTokens: 128_000 },
    });
    const zeroed = { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0, cache_creation: { ephemeral_1h_input_tokens: 0, ephemeral_5m_input_tokens: 0 } };
    const results = [
      { total_cost_usd: 0.1155885, modelUsage: held(2, 4, 0, 14_422, 14_422),
        usage: { input_tokens: 2, output_tokens: 4, cache_read_input_tokens: 0, cache_creation_input_tokens: 14_422, cache_creation: { ephemeral_1h_input_tokens: 14_422, ephemeral_5m_input_tokens: 0 } } },
      { total_cost_usd: 0.1194049, modelUsage: held(5, 10, 14_422, 14_522, 14_522),
        usage: { input_tokens: 3, output_tokens: 6, cache_read_input_tokens: 14_422, cache_creation_input_tokens: 100, cache_creation: { ephemeral_1h_input_tokens: 100, ephemeral_5m_input_tokens: 0 } } },
      { total_cost_usd: 0.1594049, modelUsage: held(2_013, 551, 28_847, 17_522, 16_522), usage: zeroed },
    ];
    let turn = 0;
    scripted(() => undefined, (fake) => {
      fake.emit(init('sess-compact-usage'));
      fake.emit(sdk({ ...(success('sess-compact-usage') as object), ...results[turn++] }));
    });

    const { finished: first } = await startTurn(client, threadId, 'first', 10000);
    expect((await first).usage).toMatchObject({ cacheWriteTokens: 14_422, cacheWriteHourTokens: 14_422 });
    const { finished: second } = await startTurn(client, threadId, 'second', 10000);
    expect((await second).usage?.costUsdEquivalent).toBeCloseTo(0.0038164, 10);

    const compacted = client.next('turn.finished', (finished) => finished.threadId === threadId, 10000);
    await client.call('threads.compact', { threadId });
    const usage = (await compacted).usage;

    expect(queries).toHaveLength(warmProcessMinutes === 0 ? 3 : 1);
    expect(calls.flatMap((call) => call.prompts)).toEqual(['first', 'second', '/compact']);
    expect(usage).toMatchObject({ inputTokens: 2_008, outputTokens: 541, cacheReadTokens: 14_425, cacheWriteTokens: 3_000, cacheWriteHourTokens: 2_000 });
    expect(usage?.costUsdEquivalent).toBeCloseTo(0.04, 10);
  });

  for (const [when, versions] of [['before a turn with tokens showed the CLI restoring', ['2.1.316', '2.1.316']], ['when only another CLI version was seen restoring', ['2.1.316', '2.1.316', '2.2.0']]] as const) test(`a cold compaction is not read as a restored session ${when}, even when every count grew`, async () => {
    const { client, threadId } = await openClaudeThread();

    // The resumed CLI restored nothing, so the compaction's totals hold only the summary request, which outweighs
    // the turns before it in every bucket. With no own usage to measure against, nothing tells it from a restore.
    const held = (input: number, output: number, read: number, write: number) => ({
      'claude-opus-5-5': { inputTokens: input, outputTokens: output, cacheReadInputTokens: read, cacheCreationInputTokens: write,
        cacheCreationEphemeral5mInputTokens: 0, cacheCreationEphemeral1hInputTokens: write, webSearchRequests: 0, costUSD: 0, contextWindow: 1_000_000, maxOutputTokens: 128_000 },
    });
    const zeroed = { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 };
    const turns = [
      { total_cost_usd: 0.1155885, modelUsage: held(2, 4, 0, 14_422),
        usage: { input_tokens: 2, output_tokens: 4, cache_read_input_tokens: 0, cache_creation_input_tokens: 14_422, cache_creation: { ephemeral_1h_input_tokens: 14_422, ephemeral_5m_input_tokens: 0 } } },
      // Restored: the totals hold the first turn plus this one's own usage.
      { total_cost_usd: 0.1194049, modelUsage: held(5, 10, 14_422, 14_522),
        usage: { input_tokens: 3, output_tokens: 6, cache_read_input_tokens: 14_422, cache_creation_input_tokens: 100, cache_creation: { ephemeral_1h_input_tokens: 100, ephemeral_5m_input_tokens: 0 } } },
    ].slice(0, versions.length - 1);
    const results = [...turns, { total_cost_usd: 0.2, modelUsage: held(40_000, 541, 14_425, 20_000), usage: zeroed }];
    let turn = 0;
    scripted(() => undefined, (fake) => {
      fake.emit(init('sess-compact-fresh', versions[turn]));
      fake.emit(sdk({ ...(success('sess-compact-fresh') as object), ...results[turn++] }));
    });

    for (const prompt of ['first', 'second'].slice(0, turns.length)) {
      const { finished: done } = await startTurn(client, threadId, prompt, 10000);
      await done;
    }
    const compacted = client.next('turn.finished', (finished) => finished.threadId === threadId, 10000);
    await client.call('threads.compact', { threadId });
    const usage = (await compacted).usage;

    expect(queries).toHaveLength(versions.length);
    // What the CLI restored is unknown, so the turn charges nothing it cannot account for.
    expect(usage?.costUsdEquivalent).toBeNull();
    expect(usage).toMatchObject({ inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0 });
  });

  test('a cold compaction holding less than half the session is unknown, not a CLI that started from zero', () => {
    // A small older save plus the summary request looks like a fresh start; reading it as one would charge the save
    // to the compaction. Sessions recorded before per-bucket totals carry no `held` to compare buckets with.
    const result = sdk({ ...(success('sess-old-save') as object), total_cost_usd: 0.3,
      usage: { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 },
      modelUsage: { 'claude-opus-5-5': { inputTokens: 10_000, outputTokens: 500, cacheReadInputTokens: 19_500, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0, contextWindow: 1_000_000, maxOutputTokens: 128_000 } } });
    if (result.type !== 'result') throw new Error('expected a result');
    for (const proven of [false, true]) expect(restoredCost(result, { costUsd: 1, tokens: 100_000 }, proven)).toBeNull();
  });

  test('a resumed CLI that restored less than the journal holds leaves the turn unpriced instead of charging the session again', async () => {
    const { client, threadId } = await openClaudeThread();

    // The second process restored the session's tokens (52 held for a 26-token turn) but a total of 0.1, under the 0.25
    // the journal already charged. Charging 0.1 would count the first turn twice, and every later resume more.
    const held = (tokens: number) => ({ 'claude-test': { inputTokens: tokens, outputTokens: 0, cacheReadInputTokens: 0, cacheCreationInputTokens: 0, webSearchRequests: 0, costUSD: 0, contextWindow: 0, maxOutputTokens: 0 } });
    const results = [{ total_cost_usd: 0.25, modelUsage: held(26) }, { total_cost_usd: 0.1, modelUsage: held(52) }];
    let turn = 0;
    scripted(() => undefined, (fake) => {
      fake.emit(init('sess-short'));
      fake.emit(sdk({ ...(success('sess-short') as object), ...results[turn++] }));
    });

    const finished: Turn[] = [];
    for (const prompt of ['first', 'second']) {
      const { finished: done } = await startTurn(client, threadId, prompt, 10000);
      finished.push(await done);
    }

    expect(queries).toHaveLength(2);
    expect(finished[0]?.usage?.costUsdEquivalent).toBeCloseTo(0.25, 10);
    // The tokens stay, so the usage page still prices the turn at the model's rates.
    expect(finished[1]?.usage).toMatchObject({ costUsdEquivalent: null });
    expect(finished[1]?.usage?.inputTokens).toBeGreaterThan(0);
  });

  test('warmProcessMinutes at zero keeps one query per turn', async () => {
    const { client, threadId } = await openClaudeThread();
    expect((await client.call('settings.get', {})).warmProcessMinutes).toBe(0);

    scripted(() => undefined, answerEach('sess-cold'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    expect(queries).toHaveLength(2);
    expect(calls[0]?.prompts).toEqual(['first']);
    expect(calls[1]?.prompts).toEqual(['second']);
  });

  test('a model, an effort and a mode changed between the turns go to the live query', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });

    scripted(() => undefined, answerEach('sess-live'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    // Nothing moved yet: the query opened on all three.
    expect(queries[0]?.setters).toEqual([]);

    await client.call('threads.update', {
      threadId,
      model: 'claude-opus-5',
      effort: 'xhigh',
      permissionMode: 'plan',
    });
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    // One query and one prompt stream: the CLI took all three in place.
    expect(queries).toHaveLength(1);
    expect(calls[0]?.prompts).toEqual(['first', 'second']);
    expect(calls[0]?.options.model).toBe('claude-sonnet-5');
    expect(calls[0]?.options.effort).toBeUndefined();
    expect(calls[0]?.options.permissionMode).toBe('default');
    expect(queries[0]?.setters).toEqual([
      'setModel claude-opus-5',
      'effortLevel xhigh',
      'setPermissionMode plan',
    ]);
  });

  test('a plan mode Claude entered by itself is put back to the thread mode before the next turn', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const answer = answerEach('sess-drift');
    scripted(() => undefined, (fake, prompt, index) => {
      if (index === 0) {
        // EnterPlanMode, then an ExitPlanMode the user refused: the CLI stays in plan.
        fake.emit(sdk({ type: 'system', subtype: 'status', status: null, permissionMode: 'plan', session_id: 'sess-drift' }));
      }
      answer(fake, prompt, index);
    });

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(await runTurn(client, threadId, 'third')).toBe('done');

    expect(queries).toHaveLength(1);
    expect(harness.core.threads.require(threadId).permissionMode).toBe('default');
    // Once, before the second prompt; the third finds the CLI where the thread wants it.
    expect(queries[0]?.setters).toEqual(['setPermissionMode default']);
  });

  test('a refusal fallback shows on its answer and the next turn asks for the thread model again', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const answer = answerEach('sess-fallback');
    const fallback = (scope: 'session' | 'local') => sdk({
      type: 'system', subtype: 'model_refusal_fallback', trigger: 'refusal', direction: 'retry', scope,
      original_model: 'claude-sonnet-5', fallback_model: 'claude-opus-4-8', request_id: null, api_refusal_category: 'cyber',
      content: 'Sonnet 5 refused; Opus 4.8 is answering instead.', uuid: `fallback-${scope}`, session_id: 'sess-fallback',
    });
    scripted(() => undefined, (fake, prompt, index) => {
      // The CLI swaps the whole session to the fallback model; a subagent's own fallback leaves it alone.
      if (index === 0) fake.emit(fallback('session'));
      if (index === 1) fake.emit(fallback('local'));
      answer(fake, prompt, index);
    });

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(await runTurn(client, threadId, 'third')).toBe('done');

    expect(queries).toHaveLength(1);
    // Once, before the second prompt: the thread still names its own model and the CLI runs it again.
    expect(queries[0]?.setters).toEqual(['setModel claude-sonnet-5']);
    const thread = await client.call('threads.get', { threadId });
    const notices = thread.messages.map(message => message.parts.filter(part => part.type === 'notice'));
    expect(notices.flat()).toEqual([{
      type: 'notice', notice: { kind: 'model_fallback', from: 'claude-sonnet-5', to: 'claude-opus-4-8' },
      detail: 'model_refusal_fallback: claude-sonnet-5 to claude-opus-4-8; category cyber',
    }]);
    expect(notices.findIndex(parts => parts.length > 0)).toBe(1);
  });

  test('warm queries apply Auto and YOLO in place and keep configured hooks', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    scripted(() => undefined, answerEach('sess-mode-switch'));
    for (const mode of ['default', 'bypassPermissions', 'yolo', 'bypassPermissions', 'default'] as const) {
      await client.call('threads.update', { threadId, permissionMode: mode });
      expect(await runTurn(client, threadId, mode)).toBe('done');
    }
    expect(queries).toHaveLength(1);
    expect(calls[0]!.options.allowDangerouslySkipPermissions).toBe(true);
    expect(calls[0]!.options.permissionMode).toBe('default');
    expect(calls[0]!.options.settings).toEqual({ fastMode: false, autoMemoryEnabled: false });
    expect(queries[0]!.setters).toEqual(['setPermissionMode bypassPermissions', 'setPermissionMode default']);
    expect(calls[0]!.prompts).toEqual(['default', 'bypassPermissions', 'yolo', 'bypassPermissions', 'default']);
    expect(queries[0]!.closes).toBe(0);
  });

  test('a turn that changed nothing reaches for no setter at all', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });

    scripted(() => undefined, answerEach('sess-still'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    expect(queries).toHaveLength(1);
    expect(queries[0]?.setters).toEqual([]);
  });

  test('ultrathink on a warm query clears the effort level back to the model default', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    await client.call('threads.update', { threadId, effort: 'xhigh' });

    scripted(() => undefined, answerEach('sess-ultra'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    await client.call('threads.update', { threadId, effort: 'ultrathink' });
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    expect(queries).toHaveLength(1);
    // `ultrathink` is no SDK level: the flag layer is cleared and the word goes
    // in the prompt, exactly what a query opened on `ultrathink` does.
    expect(queries[0]?.setters).toEqual(['effortLevel the default']);
    expect(calls[0]?.prompts).toEqual(['first', 'second ultrathink']);
  });

  test.each(['setModel', 'fastMode'])('a refused %s setter resumes on the new setup and the turn still runs', async (setter) => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const logs: string[] = [];
    client.on('core.log', (entry) => {
      logs.push(`${entry.level} ${entry.message}`);
    });

    scripted((fake) => {
      // Only the first query refuses; the second opens on the new setup.
      if (queries.length === 1) fake.refuse = setter;
    }, answerEach('sess-refused'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    harness.core.providers.require('claude').models.find(model => model.id === 'claude-opus-5')!.speeds = [{ id: 'fast', label: 'Fast' }];
    await client.call('threads.update', { threadId, model: 'claude-opus-5', ...(setter === 'fastMode' ? { speed: 'fast' } : {}) });
    expect(await runTurn(client, threadId, 'second')).toBe('done');

    expect(queries).toHaveLength(2);
    expect(calls[0]?.options.model).toBe('claude-sonnet-5');
    expect(calls[1]?.options.model).toBe('claude-opus-5');
    expect(calls[1]?.options.settings).toEqual({ fastMode: setter === 'fastMode', autoMemoryEnabled: false });
    expect(calls[1]?.options.resume).toBe('sess-refused');
    expect(calls[0]?.prompts).toEqual(['first']);
    expect(calls[1]?.prompts).toEqual(['second']);
    await waitFor(() => logs.some((line) => line.startsWith('warn claude: the warm session refused')));
  });

  test('the idle window ends the session and the next turn starts a new query', async () => {
    const { client, threadId } = await openClaudeThread();
    // Fractions are minutes too: 0.002 is the 120 ms this test can afford to wait.
    await client.call('settings.set', { warmProcessMinutes: 0.002 });

    scripted(() => undefined, answerEach('sess-idle'));

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(queries).toHaveLength(1);
    await waitFor(() => (queries[0]?.closes ?? 0) > 0);

    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(queries).toHaveLength(2);
    expect(calls[1]?.prompts).toEqual(['second']);
  });

  /**
   * The Stop hook as CLI 2.1.325 calls it: `session_crons` lists the jobs
   * CronCreate, ScheduleWakeup and `/loop` armed inside the process.
   */
  const stopHook = (fake: FakeQuery, sessionId: string, crons: unknown[], answer = '', active = false): Promise<unknown> => {
    const callback = calls[queries.indexOf(fake)]!.options.hooks?.Stop?.[0]?.hooks[0];
    if (callback === undefined) return Promise.resolve('no hook');
    return callback({ hook_event_name: 'Stop', session_id: sessionId, transcript_path: '', cwd: harness.dataDir, stop_hook_active: active, last_assistant_message: answer,
      background_tasks: [], session_crons: crons } as never, undefined, { signal: new AbortController().signal });
  };
  test.each(['path', 'file URI'])('an outside screenshot (%s) gets one chance to be attached before Claude finishes', async format => {
    harness.core.journal.setSetting('brain', { path: null, enabled: false, boiteGuide: true });
    const { client, threadId } = await openClaudeThread();
    const session = 'sess-screens';
    await client.call('threads.update', { threadId, model: 'claude-opus-5', effort: 'low' });
    scripted(fake => fake.emit(init(session)));
    const { finished } = await startTurn(client, threadId, 'Show the screenshots');
    await waitFor(() => calls[0]?.prompts.length === 1);
    const fake = queries[0]!;
    const stop = (text: string, active = false) => stopHook(fake, session, [], text, active);
    fake.emit(assistant(session, [{ type: 'text', text: 'Preparing the screenshots.' }]));
    await waitFor(() => harness.core.threads.require(threadId).sessionId === session);
    const updated = await client.call('threads.update', { threadId, effort: 'high' });
    await waitFor(() => harness.core.journal.lastTurn(threadId)?.execution?.selectionVersion === updated.selectionVersion);
    const outside = format === 'path' ? join(harness.dataDir, '..', 'scratch', 'desktop-208.png') : 'file:///tmp/desktop-208.png';
    const line = `![Desktop](${outside})`;
    const valid = [`![Panel](${join(harness.dataDir, 'panel.png')})`, '![](https://example.org/a.png)', '![](//server/share/a.png)', '```md', line, '```'].join('\n');
    expect(await stop(valid)).toEqual({});
    writeFileSync(join(harness.dataDir, 'attached.png'), 'sent');
    await client.call('artifacts.publish', { threadId, path: 'attached.png' });
    expect(await stop(`![Published](${join(harness.dataDir, '..', 'scratch', 'attached.png')})`)).toEqual({});
    expect(await stop(line, true)).toEqual({});
    const decision = await stop(line);
    expect(decision).toMatchObject({ decision: 'block', reason: expect.stringContaining('boite attach') });
    expect(JSON.stringify(decision)).not.toContain(outside);
    expect(await stop(line)).toEqual({});
    fake.emit(success(session));
    expect((await finished).status).toBe('done');
  });

  const cron = { id: 'cron-1', schedule: '*/5 * * * *', recurring: true, prompt: 'check the build' };
  const ended = (index: number): boolean => (queries[index] as unknown as { ended: boolean }).ended;

  test.each([false, true])('a crash reports recurring jobs while a persisted scheduled wake keeps its deadline (wake cancelled: %p)', async cancelled => {
    const { client, threadId } = await openClaudeThread();
    const sessionId = 'sess-cron-crash';
    const prompt = 'Check the test job at its deadline. '.repeat(30);
    const wakeAt = Math.ceil((Date.now() + 240_000) / 60_000) * 60_000;
    const cronAt = (at: number) => {
      const time = new Date(at);
      return `${time.getMinutes()} ${time.getHours()} * * *`;
    };
    const clipped = `${prompt.slice(0, 1000)}\u2026 [+${prompt.length - 1000} chars]`;
    const otherPrompt = 'another one-shot job';
    scripted(() => undefined, (fake, request, index) => {
      if (!request.endsWith('schedule both jobs')) return answerEach(sessionId)(fake, request, index);
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_wake', name: 'ScheduleWakeup', input: { delaySeconds: 240, prompt } }]));
      const seconds = Math.round((wakeAt - Date.now()) / 1000);
      fake.emit(toolResult(sessionId, 'toolu_wake', `Next wakeup scheduled for ${new Date(wakeAt).toTimeString().slice(0, 8)} (in ${seconds}s)`));
      void stopHook(fake, sessionId, [
        cron,
        { id: 'wake-1', schedule: cronAt(wakeAt), prompt: clipped, recurring: false },
        { id: 'cron-2', schedule: cronAt(wakeAt + 60_000), prompt, recurring: false },
        { id: 'cron-3', schedule: cronAt(wakeAt + 120_000), prompt: otherPrompt, recurring: false },
      ]).then(() => fake.emit(success(sessionId)));
    });

    expect(await runTurn(client, threadId, 'schedule both jobs')).toBe('done');
    const scheduled = harness.core.wakes.of(threadId);
    expect(scheduled?.prompt).toBe(prompt);
    // A wake Boite cancelled can still sit in the CLI as its one-shot job: it is Boite's, not lost work.
    if (cancelled) harness.core.wakes.cancel(threadId, 'the test cancelled it');
    const woke = client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true, 2500);
    queries[0]!.exitError = 'Claude Code process exited with code 137';
    queries[0]!.end();
    expect((await woke).status).toBe('done');
    expect(calls[1]?.prompts[0]).toContain(cron.prompt);
    const notice = calls[1]?.prompts[0];
    expect(notice).toContain(otherPrompt);
    expect(notice).toContain(prompt.trim());
    expect(notice).not.toContain('[+');
    expect(harness.core.wakes.of(threadId)).toEqual(cancelled ? null : scheduled);
  });

  test('a wake an earlier CLI process scheduled and Boite cancelled does not hide the next process\'s job with its prompt', async () => {
    const { client, threadId } = await openClaudeThread();
    const sessionId = 'sess-wake-next-day';
    const prompt = 'Check the nightly job.';
    const wakeAt = Math.ceil((Date.now() + 240_000) / 60_000) * 60_000;
    const schedule = `${new Date(wakeAt).getMinutes()} ${new Date(wakeAt).getHours()} * * *`;
    scripted(() => undefined, (fake, request, index) => {
      if (request.endsWith('schedule a wake')) {
        fake.emit(init(sessionId));
        fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_wake', name: 'ScheduleWakeup', input: { delaySeconds: 240, prompt } }]));
        fake.emit(toolResult(sessionId, 'toolu_wake', `Next wakeup scheduled for ${new Date(wakeAt).toTimeString().slice(0, 8)} (in ${Math.round((wakeAt - Date.now()) / 1000)}s)`));
        void stopHook(fake, sessionId, [{ id: 'wake-1', schedule, prompt, recurring: false }]).then(() => fake.emit(success(sessionId)));
      } else if (request.endsWith('schedule the job for tomorrow')) {
        // Same minute of the day, same prompt: a cron line carries no date.
        fake.emit(init(sessionId));
        fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_cron', name: 'CronCreate', input: { cron: schedule, prompt, recurring: false } }]));
        fake.emit(sdk({ ...toolResult(sessionId, 'toolu_cron', 'Scheduled one-shot job cron-2'), tool_use_result: { id: 'cron-2', durable: false, recurring: false } }));
        void stopHook(fake, sessionId, [{ id: 'cron-2', schedule, prompt, recurring: false }]).then(() => fake.emit(success(sessionId)));
      } else answerEach(sessionId)(fake, request, index);
    });

    expect(await runTurn(client, threadId, 'schedule a wake')).toBe('done');
    expect(harness.core.wakes.cancel(threadId, 'the test cancelled it')).toBe(true);
    // The first CLI goes, and its one-shot job with it.
    queries[0]!.end();
    await waitFor(() => ended(0));
    expect(await runTurn(client, threadId, 'schedule the job for tomorrow')).toBe('done');
    expect(queries).toHaveLength(2);
    const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
      && message.parts.some(part => part.type === 'text' && part.text.includes('did not finish')), 2500);
    queries[1]!.exitError = 'Claude Code process exited with code 137';
    queries[1]!.end();
    expect((await notice).parts[0]).toMatchObject({ type: 'text',
      text: `Background work did not finish before the agent process exited: "scheduled job: ${prompt}".` });
  });

  test('a session cron the CLI reports at Stop keeps it past the idle window, until a Stop reports none', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 0.002 });
    const sessionId = 'sess-cron';
    let crons: unknown[] = [cron];
    scripted(() => undefined, (fake, _prompt, index) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'text', text: `answer ${index}` }]));
      // The CLI runs the Stop hooks before it writes the turn's result.
      void stopHook(fake, sessionId, crons).then(() => fake.emit(success(sessionId)));
    });

    expect(await runTurn(client, threadId, 'watch the build every 5 minutes')).toBe('done');
    // The idle window is 120 ms: a CLI it ended takes its cron with it.
    await Bun.sleep(400);
    expect(queries[0]!.closes).toBe(0);
    expect(ended(0)).toBe(false);

    crons = [];
    expect(await runTurn(client, threadId, 'stop watching')).toBe('done');
    expect(queries).toHaveLength(1);
    // Nothing scheduled any more: the usual idle window ends the CLI.
    await waitFor(() => queries[0]!.closes > 0);
  });

  test('a confirmed session-only cron is reported if Claude dies before its Stop hook', async () => {
    const { client, threadId } = await openClaudeThread();
    const sessionId = 'sess-cron-before-stop';
    scripted(() => undefined, fake => {
      fake.emit(init(sessionId));
      for (const [id, prompt, durable, confirmedDurable] of [
        ['confirmed', 'check the nightly build', false, false],
        ['default', 'check the default job', undefined, undefined],
        ['durable', 'keep the durable job', true, undefined],
        ['pending', 'ignore the unconfirmed job', false, false],
      ] as const) {
        fake.emit(assistant(sessionId, [{ type: 'tool_use', id, name: 'CronCreate', input: { cron: cron.schedule, prompt, durable } }]));
        if (id !== 'pending') fake.emit(sdk({
          ...toolResult(sessionId, id, `Scheduled recurring job ${id}`), tool_use_result: { id, durable: confirmedDurable, recurring: true },
        }));
      }
    });

    await client.call('threads.subscribe', { threadId });
    const turn = await client.call('turns.start', { threadId, prompt: 'schedule the checks' });
    await waitFor(() => harness.core.journal.listMessages(threadId).some(message => message.parts.some(part => part.type === 'tool' && part.toolId === 'pending')));
    const notice = client.next('message.started', message => message.turnId === turn.id && message.role === 'system'
      && message.parts.some(part => part.type === 'text' && part.text.includes('did not finish')), 2500);
    queries[0]!.exitError = 'Claude Code process exited with code 137';
    queries[0]!.end();
    expect((await notice).parts[0]).toMatchObject({ type: 'text',
      text: 'Background work did not finish before the agent process exited: "scheduled job: check the nightly build", "scheduled job: check the default job".' });
  });

  test('a CronCreate call holds the CLI until the next Stop says what is scheduled, even with warm sessions off', async () => {
    const { client, threadId } = await openClaudeThread();
    expect((await client.call('settings.get', {})).warmProcessMinutes).toBe(0);
    const sessionId = 'sess-cron-unknown';
    scripted(() => undefined, (fake, prompt, index) => {
      fake.emit(init(sessionId));
      if (prompt === 'loop on it') {
        fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_cron', name: 'CronCreate', input: { cron: cron.schedule, prompt: cron.prompt, recurring: true } }]));
        fake.emit(toolResult(sessionId, 'toolu_cron', 'Scheduled cron-1'));
        fake.emit(assistant(sessionId, [{ type: 'text', text: 'scheduled' }]));
        // No Stop payload reached the core for this turn: what is scheduled is unknown.
        fake.emit(success(sessionId));
        return;
      }
      fake.emit(assistant(sessionId, [{ type: 'text', text: `answer ${index}` }]));
      void stopHook(fake, sessionId, []).then(() => fake.emit(success(sessionId)));
    });

    expect(await runTurn(client, threadId, 'loop on it')).toBe('done');
    await Bun.sleep(300);
    expect(queries[0]!.closes).toBe(0);
    expect(ended(0)).toBe(false);

    // The next turn goes to the CLI that holds the cron, not to a new one.
    expect(await runTurn(client, threadId, 'how is it going')).toBe('done');
    expect(queries).toHaveLength(1);
    // Its Stop reported nothing scheduled: warm sessions are off, so the CLI ends now.
    await waitFor(() => ended(0));
  });

  test('a CronDelete the CLI ran on its own, replayed into the turn opened later, does not undo the Stop that followed it', async () => {
    const { client, threadId } = await openClaudeThread();
    const sessionId = 'sess-cron-adopted';
    // The core opens the turn for the CLI's own run only once that run is over.
    const deferred = harness.core.threads.deferred;
    const wake = deferred.wake.bind(deferred);
    let release!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    let woken!: () => void;
    const asked = new Promise<void>(resolve => { woken = resolve; });
    deferred.wake = (...args) => { woken(); void gate.then(() => wake(...args)); };
    scripted(() => undefined, (fake) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'scheduled' }]));
      void stopHook(fake, sessionId, [cron]).then(() => fake.emit(success(sessionId)));
    });

    expect(await runTurn(client, threadId, 'loop on it')).toBe('done');
    const fake = queries[0]!;
    // The cron fired: the CLI runs it by itself and deletes the cron.
    fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_del', name: 'CronDelete', input: { id: cron.id } }]));
    await asked;
    fake.emit(toolResult(sessionId, 'toolu_del', 'Deleted cron-1'));
    await stopHook(fake, sessionId, []);
    fake.emit(success(sessionId));
    await Bun.sleep(50);

    const adopted = client.next('turn.finished', (turn) => turn.threadId === threadId && turn.execution?.operation === 'background', 10000);
    release();
    expect((await adopted).status).toBe('done');
    // Nothing is scheduled and warm sessions are off: the CLI ends.
    await Bun.sleep(300);
    expect(ended(0)).toBe(true);
  });

  test('stop on a warm session closes it and the next turn starts a new query', async () => {
    const { client, threadId } = await openClaudeThread();
    await client.call('settings.set', { warmProcessMinutes: 5 });

    scripted(
      (fake) => {
        fake.emit(init('sess-warm-stop'));
      },
      (fake, prompt, index) => {
        // The first prompt is the one the test stops: nothing answers it.
        if (prompt === 'take your time') return;
        fake.emit(init('sess-warm-again'));
        fake.emit(assistant('sess-warm-again', [{ type: 'text', text: `answer ${index}` }]));
        fake.emit(success('sess-warm-again'));
      },
    );

    const { finished } = await startTurn(client, threadId, 'take your time', 10000);
    await waitFor(() => queries.length === 1);
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    expect(queries[0]?.interrupts).toBe(1);

    expect(await runTurn(client, threadId, 'again')).toBe('done');
    expect(queries).toHaveLength(2);
    expect(calls[1]?.prompts).toHaveLength(1);
    expect(calls[1]?.prompts[0]).toContain('take your time');
    expect(calls[1]?.prompts[0]).toEndWith('Current user request:\nagain');
  });

});

test('Claude discovery reports only its model capabilities, caches and refreshes without a prompt', async () => {
  const settingsAtPrompt: string[][] = [];
  const reply = answerEach('native-speeds');
  harness.core.providers.require('claude').models = [];
  scripted(fake => { fake.modelsAnswer = [
    { value: 'default', resolvedModel: 'claude-opus-5', displayName: 'Default (recommended)', description: '', supportsFastMode: true },
    { value: 'opus', resolvedModel: 'claude-opus-5', displayName: 'Opus', description: 'Opus 5.5 with 1M context', supportsEffort: true, supportedEffortLevels: ['low', 'high'], supportsAdaptiveThinking: true, supportsFastMode: true },
    { value: 'haiku', displayName: 'Haiku', description: '', supportsEffort: false, supportsFastMode: false },
    // The shape Claude Code 2.1 answers for a model the descriptor does not list yet.
    { value: 'claude-opus-5-5', resolvedModel: 'claude-opus-5-5', displayName: 'Opus 5.5', description: 'Most capable for ambitious work' },
    { value: 'claude-opus-6', resolvedModel: 'claude-opus-6', displayName: 'Claude Opus 6', description: '' },
    { value: 'claude-next', resolvedModel: 'claude-next', displayName: ' ', description: '' },
  ];
    if (calls.length > 1) fake.modelsAnswer.push({ value: 'claude-fable-6', displayName: 'Fable 6', description: '' });
  }, (fake, prompt, index) => {
    settingsAtPrompt.push([...fake.setters]);
    reply(fake, prompt, index);
  });
  const client = await harness.connect();
  await client.call('settings.set', { warmProcessMinutes: 5 });
  const id = await claudeThread(client);
  const accountId = (await client.call('threads.get', { threadId: id })).accountId;
  const result = await client.call('providers.probe', { providerId: 'claude', accountId });
  expect(result.models[0]?.name).toBe('Opus 5.5');
  expect(result.models.some(model => /default/i.test(model.name))).toBe(false);
  expect(result.models.some(model => model.id === 'claude-opus-4-8')).toBe(false);
  expect(result.models.every(model => !model.legacy)).toBe(true);
  expect(result.models.find(model => model.id === 'claude-opus-5-5')?.name).toBe('Opus 5.5');
  expect(result.models.find(model => model.id === 'claude-opus-6')?.name).toBe('Opus 6');
  expect(result.models.find(model => model.id === 'claude-next')?.name).toBe('claude-next');
  expect(result.models[0]?.effort?.levels.map(level => level.id)).toEqual(['low', 'high', 'ultrathink']);
  expect(result.models[0]?.speeds).toEqual([{ id: 'fast', label: 'Fast' }]);
  expect(result.models[1]?.effort).toBeUndefined(); expect(result.models[1]?.speeds).toBeUndefined();
  await client.call('providers.probe', { providerId: 'claude', accountId });
  expect(calls).toHaveLength(1); expect(calls[0]?.prompts).toEqual([]); expect(queries[0]?.closes).toBe(1);
  const { grant } = await client.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant });
  try {
    expect((await phone.call('providers.probe', { providerId: 'claude', accountId })).models).toEqual(result.models);
    const refreshed = await phone.call('providers.probe', { providerId: 'claude', accountId, refresh: true });
    expect(calls).toHaveLength(2);
    expect(refreshed.models.find(model => model.id === 'claude-fable-6')).toMatchObject({ name: 'Fable 6' });
    expect(refreshed.models.every(model => !model.legacy)).toBe(true);
    expect(calls.every(call => call.prompts.length === 0)).toBe(true);
  } finally { phone.close(); }
  await client.call('threads.update', { threadId: id, model: 'claude-opus-5', speed: 'fast' });
  expect(await runTurn(client, id, 'fast turn')).toBe('done');
  expect(calls.at(-1)?.options.settings).toEqual({ fastMode: true, autoMemoryEnabled: false });
  const native = queries.at(-1)!;
  const queryCount = queries.length;
  await client.call('threads.update', { threadId: id, speed: null });
  expect(await runTurn(client, id, 'standard turn')).toBe('done');
  expect(queries).toHaveLength(queryCount);
  expect(native.closes).toBe(0);
  await client.call('threads.update', { threadId: id, speed: 'fast' });
  expect(await runTurn(client, id, 'fast again')).toBe('done');
  expect(await runTurn(client, id, 'still fast')).toBe('done');
  expect(queries).toHaveLength(queryCount);
  expect(native.setters).toEqual(['fastMode false', 'fastMode true']);
  expect(calls.at(-1)?.prompts).toEqual(['fast turn', 'standard turn', 'fast again', 'still fast']);
  expect(settingsAtPrompt).toEqual([[], ['fastMode false'], ['fastMode false', 'fastMode true'], ['fastMode false', 'fastMode true']]);
  expect((await client.call('threads.get', { threadId: id })).sessionId).toBe('native-speeds');
});

/** A conversation on Opus 5.5, on an account whose next list read no longer has it. */
async function formerModel(answer: Parameters<typeof scripted>[1]) {
  const levels = ['low', 'medium', 'high', 'xhigh', 'max'] as const;
  const row = (id: string, displayName: string) => ({ value: id, resolvedModel: id, displayName, description: '', supportsEffort: true, supportedEffortLevels: [...levels] });
  let listed = [row('claude-opus-5-6', 'Opus 5.6'), row('claude-opus-5-5', 'Opus 5.5')];
  // Claude Code 2.1.355: launched on a model its list lacks, it adds that model's own row.
  scripted(fake => {
    const model = calls.at(-1)?.options.model;
    fake.modelsAnswer = model === undefined || listed.some(entry => entry.value === model) ? listed : [...listed, row(model, 'Opus 5.5')];
  }, answer);
  harness.core.providers.require('claude').models = [];
  const client = await harness.connect();
  const threadId = await claudeThread(client);
  const { accountId } = await client.call('threads.get', { threadId });
  await client.call('threads.update', { threadId, model: 'claude-opus-5-5', effort: 'high' });
  listed = listed.slice(0, 1);
  const read = async () => (await client.call('providers.probe', { providerId: 'claude', accountId, refresh: true })).models.map(model => [model.id, model.legacy === true]);
  return { client, threadId, read };
}

test('a conversation on a model Claude Code no longer lists keeps it and still changes its level', async () => {
  const { client, threadId, read } = await formerModel(answerEach('former-model'));
  expect(await read()).toEqual([['claude-opus-5-6', false]]);
  expect(await client.call('threads.update', { threadId, effort: 'low' })).toMatchObject({ model: 'claude-opus-5-5', effort: 'low' });
  expect(await thrown(client.call('threads.update', { threadId, effort: 'ultra' }))).toThrow('does not offer this reasoning effort');

  // The model stays in the list, among the older ones, through later reads: one launch told its levels.
  const launched = () => calls.filter(call => call.options.model !== undefined).length;
  expect(launched()).toBe(1);
  expect(await read()).toEqual([['claude-opus-5-6', false], ['claude-opus-5-5', true]]);
  expect(await client.call('threads.update', { threadId, effort: 'max' })).toMatchObject({ model: 'claude-opus-5-5', effort: 'max' });
  expect(launched()).toBe(1);
  // A model nobody was on is not looked up: the list decides what a pick may name.
  expect(await thrown(client.call('threads.update', { threadId, model: 'claude-opus-9-9' }))).toThrow('does not offer this model');
  expect(launched()).toBe(1);
  expect(calls.every(call => call.prompts.length === 0)).toBe(true);
});

test('a model listed without its levels is read for the conversation on it', async () => {
  const { client, threadId, read } = await formerModel(() => undefined);
  await read();
  // As a gateway that names its models alone does.
  harness.core.providers.require('claude').models = [{ id: 'claude-opus-5-5', name: 'Opus 5.5' }];
  expect(await client.call('threads.update', { threadId, effort: 'low' })).toMatchObject({ model: 'claude-opus-5-5', effort: 'low' });
});

test('an agent on a model Claude Code no longer lists changes its own level', async () => {
  const { client, threadId, read } = await formerModel(fake => fake.emit(init('former-agent')));
  const turn = await client.call('turns.start', { threadId, prompt: 'Keep working' });
  await waitFor(() => calls.at(-1)?.prompts.length === 1);
  const running = queries.at(-1)!;
  expect(await read()).toEqual([['claude-opus-5-6', false]]);
  expect(await client.call('agent.model', { threadId, effort: 'low' })).toMatchObject({ when: 'turn-end', model: 'claude-opus-5-5', effort: 'low' });
  running.emit(success('former-agent'));
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
});

test('a new Claude session learns `boite ask` once, and the setting turns it off', async () => {
  harness.core.settings.set({ asyncQuestions: true, warmProcessMinutes: 5 });
  scripted(() => undefined, answerEach('sess-teach'));
  const { client, threadId } = await openClaudeThread();
  expect(await runTurn(client, threadId, 'first')).toBe('done');
  expect(await runTurn(client, threadId, 'second')).toBe('done');
  expect(calls[0]!.prompts[0]).toContain('boite ask "<question>"');
  // The session has it already.
  expect(calls[0]!.prompts[1]).toBe('second');

  harness.core.settings.set({ asyncQuestions: false, warmProcessMinutes: 0 });
  const other = await client.call('threads.create', { projectId: harness.core.threads.require(threadId).projectId!, providerId: 'claude', accountId: harness.core.threads.require(threadId).accountId, title: 'untaught' });
  await client.call('threads.update', { threadId: other.id, title: 'untaught' });
  expect(await runTurn(client, other.id, 'third')).toBe('done');
  expect(calls.at(-1)!.prompts[0]).toBe('third');
});

test('with a brain, a new Claude session reads the Boite guide in its system prompt and learns `boite ask` from it alone', async () => {
  harness.core.settings.set({ asyncQuestions: true, warmProcessMinutes: 5 });
  const brain = join(harness.dataDir, 'brain');
  mkdirSync(brain);
  writeFileSync(join(brain, 'AGENTS.md'), 'Shared convention');
  await harness.core.brain.configure({ path: brain, enabled: true, boiteGuide: true });
  scripted(() => undefined, answerEach('sess-guide'));
  const { client, threadId } = await openClaudeThread();
  expect(await runTurn(client, threadId, 'first')).toBe('done');
  expect(await runTurn(client, threadId, 'second')).toBe('done');
  const [first, second] = calls[0]!.prompts;
  const guide = appendedPrompt(calls[0]!.options);
  expect(guide).toContain('boite where');
  expect(guide.split('boite ask').length).toBe(2);
  // The session's first message carries the brain, the second none; neither has a second `boite ask` note.
  expect(calls[0]!.prompts).toHaveLength(2);
  expect(first).toContain('Shared convention');
  // No prefix at all, and the coordination note the first message carried stays in the session.
  expect(first).toContain('Boite coordination');
  expect(second).toBe('second');
  for (const prompt of [first, second]) {
    expect(prompt).not.toContain('boite where');
    expect(prompt).not.toContain('boite ask');
  }
  harness.core.settings.set({ asyncQuestions: false });
  const other = await claudeThread(client);
  expect(await runTurn(client, other, 'third')).toBe('done');
  expect(appendedPrompt(calls.at(-1)!.options)).toContain('boite where');
  expect(appendedPrompt(calls.at(-1)!.options)).not.toContain('boite ask');
});

function appendedPrompt(options: Options): string {
  const prompt = options.systemPrompt;
  return typeof prompt === 'object' && prompt !== null && !Array.isArray(prompt) && 'append' in prompt ? prompt.append ?? '' : '';
}


test('Send now during cold Claude startup stops the old turn and sends one new prompt before model output', async () => {
  const { client, threadId } = await openClaudeThread();
  const ready = Promise.withResolvers<void>();
  scripted(fake => fake.emit(init('sess-startup')), undefined, ready.promise);
  try {
    const turn = await client.call('turns.start', { threadId, prompt: 'Keep working' });
    await waitFor(() => harness.core.threads.runner.handles.has(threadId));
    await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0, sendNow: true,
      value: { input: { text: '', attachments: [], paused: false, queued: [{ id: 'claude-startup-followup', text: 'Also check the mochis', attachments: [] }] } } });
    await Bun.sleep(30);
    expect(calls).toHaveLength(0);
    ready.resolve();
    await waitFor(() => calls.some(call => call.prompts.some(prompt => prompt.endsWith('Also check the mochis'))));
    expect(calls.flatMap(call => call.prompts).filter(prompt => prompt.endsWith('Also check the mochis'))).toHaveLength(1);
    await waitFor(() => harness.core.composer.storage.get('inputs', threadId).value?.input.queued.length === 0);
    const turns = harness.core.journal.listTurns(threadId);
    expect(turns).toHaveLength(2);
    expect(harness.core.journal.getTurn(turn.id)?.status).toBe('stopped');
    expect(turns[1]?.status).toBe('running');
    expect(queries.at(-1)!.interrupts).toBe(0);
    queries.at(-1)!.emit(success('sess-startup'));
  } finally { ready.resolve(); }
});

test.each(['separate', 'merged', 'legacy-merged', 'capped', 'unnamed', 'foreign'] as const)('Claude keeps steered input in the same turn (%s results)', async results => {
  const { client, threadId } = await openClaudeThread();
  scripted(fake => fake.emit(init('sess-steer')));
  const turn = await client.call('turns.start', { threadId, prompt: 'Keep working' });
  await waitFor(() => calls[0]?.prompts.length === 1);
  const image = { kind: 'image' as const, mimeType: 'image/png' as const, data: 'aGVsbG8=', name: 'sample.png' };
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this image', attachments: [image], clientRequestId: 'claude_steer_01' })).toEqual({ accepted: true });
  await waitFor(() => calls[0]?.prompts.length === 2);
  expect(JSON.parse(calls[0]!.prompts[1]!)).toEqual([
    { type: 'text', text: 'Use this image' },
    { type: 'image', source: { type: 'base64', media_type: 'image/png', data: image.data } },
  ]);
  if (results === 'capped') {
    for (let index = 0; index < 63; index++) {
      expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: `More context ${index}`, clientRequestId: `claude_batch_${index}` })).toEqual({ accepted: true });
    }
    await waitFor(() => calls[0]?.ids.length === 65);
  }
  expect(queries[0]!.interrupts).toBe(0);
  expect(harness.core.journal.listTurns(threadId)).toHaveLength(1);
  const finished = client.next('turn.finished', record => record.id === turn.id, 2000);
  const [initial, followUp] = calls[0]!.ids;
  if (results === 'separate') {
    queries[0]!.emit(assistant('sess-steer', [{ type: 'text', text: 'Initial reply' }]));
    queries[0]!.emit(sdk({ ...success('sess-steer'), user_message_uuid: initial, user_message_uuids: [initial] }));
  }
  queries[0]!.emit(assistant('sess-steer', [{ type: 'text', text: 'Follow-up applied' }]));
  queries[0]!.emit(sdk({ ...success('sess-steer'), ...(results === 'merged' ? { user_message_uuids: [initial, followUp] }
    : results === 'capped' ? { user_message_uuid: calls[0]!.ids.at(-1), user_message_uuids: calls[0]!.ids.slice(-64) }
    : results === 'separate' || results === 'legacy-merged' ? { user_message_uuid: followUp }
    // A replayed or rewritten stream names ids this turn never sent: its result still ends the turn.
    : results === 'foreign' ? { user_message_uuid: 'not-ours', user_message_uuids: ['not-ours'] } : {}) }));
  const result = await finished;
  expect(result.status).toBe('done');
  if (results === 'separate') expect(result.usage?.outputTokens).toBe(6);
  const messages = [...harness.core.journal.walkTurnMessages(threadId, turn.id)];
  expect(messages.some(message => message.role === 'assistant' && message.parts.some(part => part.type === 'text' && part.text.includes('Follow-up applied')))).toBe(true);
});
