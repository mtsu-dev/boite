import { afterEach, expect, test } from 'bun:test';
import { answerEach, assistant, calls, claudeThread, harness, init, queries, runTurn, scripted, sdk, streamEvent, success, toolResult, useClaudeHarness } from './fixtures/claude-query.ts';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { waitFor } from './harness.ts';
import { SPLICED_STEP_PROMPT } from '../src/continuation.ts';
import { STEP_HOOK_TIMEOUT_S } from '../src/drivers/claude/step.ts';
import { claudePrecomputes, forgetPrecompute, isPrecompute } from '../src/drivers/claude/precompute.ts';
import { ClaudeTurn } from '../src/drivers/claude/turn.ts';
import type { TurnContext } from '../src/drivers/types.ts';
import { sessionUsage } from '../src/usage.ts';

useClaudeHarness();

test('summary guidance leaves defaults and explicit manual instructions to the user', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    scripted(() => {}, answerEach('sess-summary-policy'));
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    const callback = calls.at(-1)!.options.hooks!.PreCompact![0]!.hooks[0]!;
    const input = { session_id: 'session', transcript_path: 'transcript', cwd: harness.dataDir,
      hook_event_name: 'PreCompact' as const, trigger: 'manual' as const, custom_instructions: 'Retain the exact code snippet' };
    expect(await callback(input, undefined, { signal: new AbortController().signal })).toEqual({});
    expect(await callback({ ...input, trigger: 'auto', custom_instructions: null }, undefined, { signal: new AbortController().signal })).toEqual({});
    await client.call('settings.set', { compactionSummary: 'Keep decisions under 400 words.' });
    const auto = { ...input, trigger: 'auto' as const, custom_instructions: null };
    const options = { signal: new AbortController().signal };
    expect(await callback(auto, undefined, options)).toEqual({ systemMessage: 'Keep decisions under 400 words.' });
    expect(await callback(input, undefined, options)).toEqual({});
    await client.call('settings.set', { compactionByType: { agent: {
      autoCompact: null, backgroundCompaction: false, compactionSummary: 'Keep all code and identifiers.' } } });
    expect(await callback(auto, undefined, options)).toEqual({ systemMessage: 'Keep all code and identifiers.' });
    await client.call('settings.set', { compactionByType: { agent: {
      autoCompact: null, backgroundCompaction: false, compactionSummary: null } } });
    expect(await callback(auto, undefined, options)).toEqual({});
    await client.call('settings.set', { compactionByType: {} });
    expect(await callback(auto, undefined, options)).toEqual({ systemMessage: 'Keep decisions under 400 words.' });
  } finally { client.close(); }
});

test('the independent token threshold is verified at launch before the first prompt, without guessing a reserve', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    const atPrompt: (number | undefined)[] = [];
    scripted(fake => { fake.compactionReserve = 27_419; }, (fake, prompt, index) => {
      atPrompt.push(fake.compactionThreshold);
      answerEach('sess-native-compact')(fake, prompt, index);
    });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(atPrompt).toEqual([200_000]);
    expect(queries).toHaveLength(2);
    expect(calls[0]!.prompts).toEqual([]);
    expect(calls[0]!.options.persistSession).toBe(false);
    expect(calls[1]!.options.settings).toMatchObject({ autoCompactWindow: 227_419, autoCompactEnabled: true, autoMemoryEnabled: false, fastMode: false });
    // One callback: Boite's summary focus, and the safety net of a swap at the native threshold, held up to the copy's wait.
    expect(calls[1]!.options.hooks?.PreCompact).toEqual([{ timeout: STEP_HOOK_TIMEOUT_S, hooks: [expect.any(Function)] }]);
    expect(calls[1]!.options.hooks?.PostToolBatch).toEqual([{ timeout: STEP_HOOK_TIMEOUT_S, hooks: [expect.any(Function)] }]);
    expect(calls[1]!.prompts).toEqual(['work']);
    expect(queries.every(query => query.contextUsageCalls.every(options => options.detail === 'summary'))).toBe(true);
    expect(queries.every(query => query.interrupts === 0 && query.compactionSettings.length === 0)).toBe(true);
  } finally { client.close(); }
});

test('unchanged warm policy reuses the query; a new threshold resumes between turns, and null restores native policy', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    const atPrompt: (number | undefined)[] = [];
    scripted(fake => { fake.nativeCompactionWindow = 600_000; fake.nativeCompactionEnabled = false; }, (fake, prompt, index) => {
      atPrompt.push(fake.compactionThreshold);
      answerEach('sess-warm-compact')(fake, prompt, index);
    });
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'unchanged')).toBe('done');
    expect(queries).toHaveLength(2);
    await client.call('settings.set', { autoCompact: { tokens: 250_000, moments: ['cache-expiry'] } });
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(calls[3]!.options.resume).toBe('sess-warm-compact');
    await client.call('settings.set', { autoCompact: { tokens: null, moments: ['cache-expiry'] } });
    expect(await runTurn(client, threadId, 'third')).toBe('done');
    expect(queries).toHaveLength(5);
    expect(atPrompt).toEqual([200_000, 200_000, 250_000, undefined]);
    expect(calls[4]!.options.settings).not.toHaveProperty('autoCompactWindow');
    expect(calls[4]!.options.settings).not.toHaveProperty('autoCompactEnabled');
    expect(calls[4]!.options.resume).toBe('sess-warm-compact');
    expect(queries.every(query => query.interrupts === 0)).toBe(true);
  } finally { client.close(); }
});

test('a warm Claude session follows type overrides and returns to live common defaults', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { warmProcessMinutes: 5, autoCompact: { tokens: 300_000, moments: [] },
      compactionByType: { agent: { autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: false } } });
    const thresholds: (number | undefined)[] = [];
    scripted(fake => { fake.nativeCompactionEnabled = false; }, (fake, prompt, index) => {
      thresholds.push(fake.compactionThreshold);
      answerEach('sess-type-policy')(fake, prompt, index);
    });
    expect(await runTurn(client, threadId, 'override')).toBe('done');
    await client.call('settings.set', { autoCompact: { tokens: 400_000, moments: [] } });
    expect(await runTurn(client, threadId, 'common changed')).toBe('done');
    expect(queries).toHaveLength(2);
    await client.call('settings.set', { compactionByType: {} });
    expect(await runTurn(client, threadId, 'inherit')).toBe('done');
    expect(calls[3]!.options.resume).toBe('sess-type-policy');
    await client.call('settings.set', { compactionByType: { agent: { autoCompact: null, backgroundCompaction: false } } });
    expect(await runTurn(client, threadId, 'off')).toBe('done');
    expect(thresholds).toEqual([200_000, 200_000, 400_000, undefined]);
    expect(calls[4]!.options.resume).toBe('sess-type-policy');
    expect(queries.every(query => query.interrupts === 0)).toBe(true);
  } finally { client.close(); }
});

test('a model limit that prevents the exact threshold falls back to an unmodified native query', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    scripted(fake => { fake.modelWindow = 200_000; }, answerEach('sess-clamped-compact'));
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(queries).toHaveLength(3);
    expect(calls.map(call => call.prompts)).toEqual([[], [], ['work']]);
    expect(calls[2]!.options.settings).not.toHaveProperty('autoCompactWindow');
    expect(queries[2]!.compactionThreshold).toBe(167_000);
  } finally { client.close(); }
});

test('a changed threshold never restarts an active turn or a query holding background tasks', async () => {
  const client = await harness.connect();
  const release = Promise.withResolvers<void>();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    const atPrompt: (number | undefined)[] = [];
    scripted(() => undefined, (fake, prompt, index) => {
      atPrompt.push(fake.compactionThreshold);
      const answer = () => answerEach('sess-held-compact')(fake, prompt, index);
      if (index > 0) { answer(); return; }
      void release.promise.then(() => {
        fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: 'sess-held-compact',
          tasks: [{ task_id: 'held-task', task_type: 'local_bash', description: 'offline background fixture' }] }));
        answer();
      });
    });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'active' });
    await waitFor(() => atPrompt.length === 1);
    await client.call('settings.set', { autoCompact: { tokens: 250_000, moments: ['cache-expiry'] } });
    expect(queries).toHaveLength(2);
    expect(queries[1]!.closes).toBe(0);
    release.resolve();
    expect((await finished).status).toBe('done');
    expect(await runTurn(client, threadId, 'background still running')).toBe('done');
    expect(queries).toHaveLength(2);
    expect(atPrompt).toEqual([200_000, 200_000]);
    expect(queries[1]!.closes).toBe(0);
    expect(queries[1]!.interrupts).toBe(0);
  } finally { release.resolve(); client.close(); }
});

test('a model change measures its own reserve before resuming the warm transcript', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    const atPrompt: (number | undefined)[] = [];
    scripted((fake, options) => { if (options.model === 'claude-opus-5') fake.compactionReserve = 19_215; }, (fake, prompt, index) => {
      atPrompt.push(fake.compactionThreshold);
      answerEach('sess-model-compact')(fake, prompt, index);
    });
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    await client.call('threads.update', { threadId, model: 'claude-opus-5' });
    expect(await runTurn(client, threadId, 'second')).toBe('done');
    expect(queries).toHaveLength(4);
    expect(atPrompt).toEqual([200_000, 200_000]);
    expect(calls[3]!.options.settings).toMatchObject({ autoCompactWindow: 219_215 });
    expect(calls[3]!.options.resume).toBe('sess-model-compact');
  } finally { client.close(); }
});

test('Stop while native measurement is pending sends no prompt and opens no replacement query', async () => {
  const client = await harness.connect();
  const read = Promise.withResolvers<void>();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    let reading = false;
    scripted(fake => {
      const getContextUsage = fake.getContextUsage.bind(fake);
      fake.getContextUsage = async options => {
        reading = true;
        await read.promise;
        return getContextUsage(options);
      };
    });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'must not run' });
    await waitFor(() => reading);
    await client.call('turns.stop', { threadId });
    read.resolve();
    expect((await finished).status).toBe('stopped');
    expect(queries).toHaveLength(1);
    expect(calls[0]!.prompts).toEqual([]);
    expect(queries[0]!.closes).toBe(1);
  } finally { read.resolve(); client.close(); }
});

test('an older CLI without local context controls keeps its native policy and answers', async () => {
  const client = await harness.connect();
  try {
    const threadId = await claudeThread(client);
    await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    scripted(fake => { fake.getContextUsage = () => Promise.reject(new Error('unsupported control')); }, answerEach('sess-old-compact'));
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(queries).toHaveLength(2);
    expect(calls[1]!.options.settings).not.toHaveProperty('autoCompactWindow');
    expect(calls.map(call => call.prompts)).toEqual([[], ['work']]);
  } finally { client.close(); }
});

/** The `autoCompact` limit of the step tests: a copy starts from 160 000 tokens (`BACKGROUND_COMPACT.startRatio`). */
const STEP_LIMIT = 200_000;

/**
 * One main turn of two tool batches, as the CLI runs them: the tool call, its
 * result entry, then the `PostToolBatch` hook before the next request. The
 * copy's `/compact` (a resume cut at an entry) and the turn going on on the
 * copy answer too. `preCompact`: after the second batch, the CLI's own
 * threshold is crossed and it runs `PreCompact(auto)` before compacting.
 * The second message streams when it has `secondFinalUsage`; `order` places
 * its delta as the CLI can: before the first snapshot, or between the results
 * of a batch of two reads, the first of which ran while the stream was open
 * (as the SDK interleaves them against a local endpoint), even before the
 * snapshot of its call. A `bareSnapshot` carries no usage; `perBlock`, one
 * snapshot for each block, as the CLI yields them.
 */
function stepTurn(plan: {
  first: number; second: number; secondFinalUsage?: object; finalInSnapshot?: boolean; secondContent?: unknown[]; firstOutput?: string; anonymous?: boolean;
  secondOutput?: string; order?: 'result before delta' | 'result before snapshot' | 'delta before snapshot'; bareSnapshot?: boolean; perBlock?: boolean;
  preCompact?: boolean; copyResult?: object; resumedResult?: object; window?: number;
}) {
  const hooks: { event: string; output: unknown }[] = [];
  scripted(fake => { if (plan.window !== undefined) fake.modelWindow = plan.window; }, (fake, prompt) => {
    const { options } = calls[queries.indexOf(fake)]!;
    if (options.resumeSessionAt !== undefined) {
      fake.emit(init('sess-copy'));
      fake.emit(sdk({ type: 'system', subtype: 'compact_boundary', session_id: 'sess-copy', uuid: 'copy-boundary',
        compact_metadata: { trigger: 'manual', pre_tokens: plan.first, post_tokens: 20_000 } }));
      fake.emit(sdk({ ...(success('sess-copy') as object), ...plan.copyResult }));
      return;
    }
    if (options.resume === 'sess-copy') {
      fake.emit(init('sess-copy'));
      fake.emit(sdk({ ...(assistant('sess-copy', [{ type: 'text', text: 'went on' }]) as object), uuid: 'copy-answer' }));
      fake.emit(sdk({ ...(success('sess-copy') as object), ...plan.resumedResult }));
      return;
    }
    const hook = async (event: 'PostToolBatch' | 'PreCompact', input: Record<string, unknown>): Promise<unknown> => {
      const callback = options.hooks?.[event]?.[0]?.hooks[0];
      const output = callback === undefined ? 'no hook' : await callback({ session_id: 'sess-main', transcript_path: 'transcript', cwd: harness.dataDir,
        hook_event_name: event, ...input } as never, undefined, { signal: new AbortController().signal });
      hooks.push({ event, output });
      return output;
    };
    const batch = async (index: number, tokens: number): Promise<unknown> => {
      const usage = { input_tokens: tokens, output_tokens: 10 };
      // An API message the CLI reports without an ID.
      const id = plan.anonymous ? undefined : `msg_${index}`;
      const finalUsage = index === 2 ? plan.secondFinalUsage : undefined;
      // Without partial messages, the snapshot itself carries the per-pass usage.
      const streams = finalUsage !== undefined && !plan.finalInSnapshot;
      const order = index === 2 && streams ? plan.order : undefined;
      const call = { type: 'tool_use', id: `tool-${index}`, name: 'Bash', input: { command: `echo ${index}` } };
      const late = { type: 'tool_use', id: `tool-${index}-late`, name: 'Bash', input: { command: 'echo late' } };
      const twoReads = order === 'result before delta' || order === 'result before snapshot';
      const calls = twoReads ? [call, late] : [call];
      const snapshotUsage = index === 2 && plan.bareSnapshot ? undefined : streams ? usage : finalUsage ?? usage;
      const content = [...(index === 2 ? plan.secondContent ?? [] : []), ...calls];
      const snapshot = (): void => {
        for (const blocks of index === 2 && plan.perBlock ? content.map(block => [block]) : [content]) {
          fake.emit(sdk({ type: 'assistant', session_id: 'sess-main', parent_tool_use_id: null, uuid: `call-${index}`,
            message: { id, role: 'assistant', model: 'claude-opus-5', usage: snapshotUsage, content: blocks } }));
        }
      };
      const delta = (): void => {
        fake.emit(streamEvent('sess-main', { type: 'message_delta', delta: { stop_reason: 'tool_use' }, usage: finalUsage }));
        fake.emit(streamEvent('sess-main', { type: 'message_stop' }));
      };
      const output = index === 1 ? plan.firstOutput ?? '1' : plan.secondOutput ?? `${index}`;
      const result = (): void => fake.emit(sdk({ ...(toolResult('sess-main', `tool-${index}`, output) as object), uuid: `entry-${index}` }));
      const lateResult = (): void => fake.emit(sdk({ ...(toolResult('sess-main', late.id, 'late') as object), uuid: `entry-${index}-late` }));
      if (streams) fake.emit(streamEvent('sess-main', { type: 'message_start', message: { id, usage } }));
      const sequence = order === 'delta before snapshot' ? [delta, snapshot, result]
        : order === 'result before delta' ? [snapshot, result, delta, lateResult]
          : order === 'result before snapshot' ? [result, snapshot, delta, lateResult]
            : streams ? [snapshot, delta, result] : [snapshot, result];
      for (const step of sequence) step();
      return hook('PostToolBatch', { tool_calls: calls.map(entry => ({ tool_name: 'Bash', tool_input: entry.input, tool_use_id: entry.id })) });
    };
    void (async () => {
      expect(prompt).toBe('work');
      fake.emit(init('sess-main'));
      await batch(1, plan.first);
      const second = await batch(2, plan.second) as { continue?: boolean };
      // The hook stopped the loop before its next request: the CLI ends the run on a success result.
      if (second.continue === false) { fake.emit(sdk({ ...(success('sess-main') as object), terminal_reason: 'hook_stopped', result: '' })); return; }
      if (plan.preCompact) {
        const net = await hook('PreCompact', { trigger: 'auto', custom_instructions: null }) as { decision?: string };
        // A block the driver took: it interrupted the CLI while the hook ran, and the interrupt wrote the result.
        if (net.decision === 'block') return;
      }
      fake.emit(sdk({ ...(assistant('sess-main', [{ type: 'text', text: 'finished here' }]) as object), uuid: 'main-answer' }));
      fake.emit(success('sess-main'));
    })();
  });
  return hooks;
}

async function stepThread(client: Awaited<ReturnType<typeof harness.connect>>): Promise<{ threadId: string; finished: string[] }> {
  const threadId = await claudeThread(client);
  await client.call('settings.set', { autoCompact: { tokens: STEP_LIMIT, moments: [] }, backgroundCompaction: true });
  const finished: string[] = [];
  client.on('turn.finished', turn => { if (turn.threadId === threadId) finished.push(turn.status); });
  return { threadId, finished };
}

test('a tool batch past the limit swaps in the copy forked at a tool result, and the turn goes on on it', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    const hooks = stepTurn({ first: 175_000, second: 200_500 });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    // Below the limit the boundary only starts the copy; at the limit the hook stops the loop before its next request.
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: { continue: false, stopReason: expect.any(String) } },
    ]);
    const copy = calls.filter(call => call.options.resumeSessionAt !== undefined);
    expect(copy).toHaveLength(1);
    expect(copy[0]!.options).toMatchObject({ resume: 'sess-main', resumeSessionAt: 'entry-1', forkSession: true });
    expect(copy[0]!.prompts).toEqual(['/compact']);
    // The same turn reopens the CLI on the copy, its first message the tail.
    const resumed = calls.filter(call => call.options.resume === 'sess-copy' && call.prompts.length > 0);
    expect(resumed).toHaveLength(1);
    expect(resumed[0]!.options.resumeSessionAt).toBeUndefined();
    expect(resumed[0]!.options.forkSession).toBeFalsy();
    expect(resumed[0]!.prompts[0]).toContain('<recent-history>');
    expect(resumed[0]!.prompts[0]!.endsWith('Continue the current task.')).toBe(true);
    expect(queries.every(query => query.interrupts === 0)).toBe(true);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-copy');
    expect(thread.sessionGeneration).toBe(1);
    expect(thread.turns.filter(turn => turn.execution?.operation === 'compact')).toEqual([]);
    const parts = thread.messages.flatMap(message => message.parts);
    expect(parts.filter(part => part.type === 'compaction')).toEqual([expect.objectContaining({ trigger: 'auto', postTokens: 20_000, background: true })]);
    expect(parts.some(part => part.type === 'text' && part.text === 'went on')).toBe(true);
    expect(parts.some(part => part.type === 'error')).toBe(false);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
  } finally { client.close(); }
});

test.each(['a delta', 'a delta before its snapshot', 'an anonymous snapshot'])('advisor usage from %s does not trigger a Claude step compaction below the limit', async (source) => {
  const client = await harness.connect();
  try {
    const { threadId } = await stepThread(client);
    // About 5 000 tokens of advice, which the final pass already read as input.
    const advice = 'Run the migration before the backfill, then check the index again. '.repeat(300);
    const hooks = stepTurn({
      first: 175_000, second: 190_000, finalInSnapshot: source === 'an anonymous snapshot', anonymous: source === 'an anonymous snapshot',
      ...(source === 'a delta before its snapshot' ? { order: 'delta before snapshot' as const } : {}),
      secondContent: [
        { type: 'text', text: 'Checking the plan with the advisor.' },
        { type: 'server_tool_use', id: 'srvtoolu_1', name: 'advisor', input: {} },
        { type: 'advisor_tool_result', tool_use_id: 'srvtoolu_1', content: { type: 'advisor_result', text: advice, stop_reason: 'end_turn' } },
        { type: 'text', text: 'The advisor agrees, running it.' },
      ],
      secondFinalUsage: {
        input_tokens: 576_000, output_tokens: 5_450,
        iterations: [
          { type: 'message', input_tokens: 190_000, output_tokens: 300 },
          { type: 'advisor_message', input_tokens: 190_300, output_tokens: 5_000 },
          { type: 'message', input_tokens: 195_700, output_tokens: 150 },
        ],
      },
    });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
    ]);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-main');
  } finally { client.close(); }
});

/** Per-pass usage of a second request whose final pass, after the advisor, names no output. */
const ADVISED_NO_OUTPUT = {
  input_tokens: 576_600, output_tokens: 5_300,
  iterations: [
    { type: 'message', input_tokens: 190_000, output_tokens: 300 },
    { type: 'advisor_message', input_tokens: 190_300, output_tokens: 5_000 },
    { type: 'message', input_tokens: 196_300 },
  ],
};

/** About 5 000 tokens of advice, which the final pass already read as input. */
const ADVISOR_BLOCKS = [
  { type: 'server_tool_use', id: 'srvtoolu_1', name: 'advisor', input: {} },
  { type: 'advisor_tool_result', tool_use_id: 'srvtoolu_1', content: {
    type: 'advisor_result', text: 'Run the migration before the backfill, then check the index again. '.repeat(300), stop_reason: 'end_turn' } },
];

test.each(['a result before its delta', 'a result before its first snapshot', 'what the final pass wrote after the advisor'])('a Claude step past the limit counts %s', async (source) => {
  const client = await harness.connect();
  try {
    const { threadId } = await stepThread(client);
    const advised = source.endsWith('advisor');
    // About 6 000 tokens of output, which the tool returned while the stream was still open; 3 000 beside
    // the 2 000 the final pass wrote after the advice, its output unknown.
    const output = 'src/build/step.ts: compiled in 12 ms, no warnings\n'.repeat(advised ? 240 : 480);
    const plan = 'Migrate the orders table, then backfill the totals column. '.repeat(140);
    const hooks = stepTurn({
      // The copy starts near enough that the tail stays within `BACKGROUND_COMPACT.tailTokens`.
      first: 178_000, second: 190_000, secondOutput: output,
      order: source.endsWith('snapshot') ? 'result before snapshot' : 'result before delta',
      ...(advised ? { bareSnapshot: true, perBlock: true, secondContent: [...ADVISOR_BLOCKS, { type: 'text', text: plan }], secondFinalUsage: ADVISED_NO_OUTPUT } : {
        secondFinalUsage: { input_tokens: 386_300, output_tokens: 450, iterations: [
          { type: 'message', input_tokens: 190_000, output_tokens: 300 },
          { type: 'message', input_tokens: 196_300, output_tokens: 150 },
        ] },
      }),
    });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: { continue: false, stopReason: expect.any(String) } },
    ]);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-copy');
  } finally { client.close(); }
});

test('with the transcripts on disk, the copy takes the source\'s entries after its fork and goes on with no text tail', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    const thread = harness.core.journal.getThread(threadId)!;
    const config = harness.core.accounts.require(thread.accountId).isolationDir!;
    const folder = join(config, 'projects', thread.cwd.replace(/[^A-Za-z0-9]/g, '-'));
    mkdirSync(folder, { recursive: true });
    const line = (entry: object): string => `${JSON.stringify(entry)}\n`;
    // What the CLIs wrote: the source's second batch after the fork entry, the copy's summary.
    writeFileSync(join(folder, 'sess-main.jsonl'), [
      { type: 'user', uuid: 'entry-1', parentUuid: null, sessionId: 'sess-main', message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'tool-1', content: '1' }] } },
      { type: 'assistant', uuid: 'call-2', parentUuid: 'entry-1', sessionId: 'sess-main', message: { role: 'assistant', content: [{ type: 'tool_use', id: 'tool-2', name: 'Bash', input: { command: 'echo 2' } }] } },
      { type: 'user', uuid: 'entry-2', parentUuid: 'call-2', sessionId: 'sess-main', message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'tool-2', content: '2' }] } },
    ].map(line).join(''));
    writeFileSync(join(folder, 'sess-copy.jsonl'), line({ type: 'user', uuid: 'copy-summary', parentUuid: null, sessionId: 'sess-copy', isCompactSummary: true, message: { role: 'user', content: 'summary' } }));
    stepTurn({ first: 175_000, second: 200_500 });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    const resumed = calls.filter(call => call.options.resume === 'sess-copy' && call.prompts.length > 0);
    expect(resumed.map(call => call.prompts[0])).toEqual([SPLICED_STEP_PROMPT]);
    const copy = readFileSync(join(folder, 'sess-copy.jsonl'), 'utf8').trim().split('\n').map(text => JSON.parse(text) as { uuid: string; parentUuid: string | null; sessionId: string });
    expect(copy.map(entry => [entry.uuid, entry.parentUuid, entry.sessionId])).toEqual([
      ['copy-summary', null, 'sess-copy'], ['call-2', 'copy-summary', 'sess-copy'], ['entry-2', 'call-2', 'sess-copy'],
    ]);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
  } finally { client.close(); }
});

test('an advisor result the final pass read does not reach the Claude step limit when its output is unknown', async () => {
  const client = await harness.connect();
  try {
    const { threadId } = await stepThread(client);
    const hooks = stepTurn({
      first: 175_000, second: 190_000, secondOutput: 'src/build/step.ts: compiled in 12 ms, no warnings\n'.repeat(240),
      order: 'result before delta', bareSnapshot: true, perBlock: true,
      secondContent: [...ADVISOR_BLOCKS, { type: 'text', text: 'The advisor agrees, running it.' }], secondFinalUsage: ADVISED_NO_OUTPUT,
    });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
    ]);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-main');
  } finally { client.close(); }
});

test('API messages without an ID each restart the Claude step estimate', async () => {
  const client = await harness.connect();
  try {
    const { threadId } = await stepThread(client);
    // About 12 000 tokens of output, which the second request already carries.
    const output = 'src/build/step.ts: compiled in 12 ms, no warnings\n'.repeat(960);
    const hooks = stepTurn({ first: 180_000, second: 192_100, firstOutput: output, anonymous: true });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
    ]);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-main');
  } finally { client.close(); }
});

test('a turn that went on on a swapped-in copy is charged its own share, not the copy\'s restored totals', async () => {
  // trn_kr7c6qd9ekp4wy29r2dg of a real journal (2026-11-15): the CLI on the copy restored its $55.632 and
  // ended at $55.767, so its own requests cost $0.135; the turn was charged all $55.767.
  const model = (tokens: { input: number; output: number; read: number; write: number }, costUSD: number) => ({ 'claude-opus-5': {
    inputTokens: tokens.input, outputTokens: tokens.output, cacheReadInputTokens: tokens.read, cacheCreationInputTokens: tokens.write,
    webSearchRequests: 0, costUSD, contextWindow: 1_000_000, maxOutputTokens: 64_000 } });
  const copy = { input: 2_400, output: 180_000, read: 48_000_000, write: 2_600_000 };
  const own = { input: 6, output: 616, read: 109_584, write: 12_591 };
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    stepTurn({ first: 175_000, second: 200_500,
      copyResult: { total_cost_usd: 55.632, usage: { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 }, modelUsage: model(copy, 55.632) },
      resumedResult: { total_cost_usd: 55.767, usage: { input_tokens: own.input, output_tokens: own.output, cache_read_input_tokens: own.read, cache_creation_input_tokens: own.write },
        modelUsage: model({ input: copy.input + own.input, output: copy.output + own.output, read: copy.read + own.read, write: copy.write + own.write }, 55.767) } });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    await waitFor(() => finished.length > 0);
    const turn = harness.core.journal.lastTurn(threadId)!;
    // The main CLI's 0.0125, then the copy's 55.767 - 55.632.
    expect(turn.usage!.costUsdEquivalent).toBeCloseTo(0.0125 + 0.135, 9);
    // Its totals are the compacted session's, which the next turn on generation 1 resumes from.
    expect(turn.execution?.sessionGeneration).toBe(0);
    expect(turn.agentTotals).toMatchObject({ costUsd: 55.767, sessionGeneration: 1 });
    expect(sessionUsage(harness.core, threadId, 1, '')).toMatchObject({ costUsd: 55.767 });
  } finally { client.close(); }
});

test('a later turn swaps too, judged on the context its boundaries report rather than the last turn\'s', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    scripted(() => {}, answerEach('sess-main'));
    expect(await runTurn(client, threadId, 'seed')).toBe('done');
    // The seed turn ended at 160 000 tokens: Claude reports the next context only with that turn's final result.
    harness.core.threads.agentState.noteContext(threadId, { tokens: 160_000, window: 1_000_000 });
    finished.length = 0;
    const hooks = stepTurn({ first: 175_000, second: 200_500 });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: { continue: false, stopReason: expect.any(String) } },
    ]);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-copy');
    expect(thread.sessionGeneration).toBe(1);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
  } finally { client.close(); }
});

test('the CLI reaching its own threshold first blocks its compaction for a ready copy, then the same swap', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    // Boite's estimate stays under the limit at the batch; the CLI's own count crosses it.
    const hooks = stepTurn({ first: 175_000, second: 190_000, preCompact: true });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
      { event: 'PreCompact', output: { decision: 'block' } },
    ]);
    // `continue: false` does not stop a PreCompact hook (CLI 2.1.318): the interrupt sent while it runs does.
    const main = queries[calls.findIndex(call => call.prompts[0] === 'work')]!;
    expect(main.interrupts).toBe(1);
    const resumed = calls.filter(call => call.options.resume === 'sess-copy' && call.prompts.length > 0);
    expect(resumed).toHaveLength(1);
    expect(resumed[0]!.prompts[0]).toContain('<recent-history>');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-copy');
    expect(thread.sessionGeneration).toBe(1);
    const parts = thread.messages.flatMap(message => message.parts);
    expect(parts.some(part => part.type === 'error')).toBe(false);
    expect(parts.some(part => part.type === 'text' && part.text === 'went on')).toBe(true);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
  } finally { client.close(); }
});

afterEach(() => forgetPrecompute());

test('a PreCompact well ahead of the limit is Claude Code precomputing: it runs, and the core stops its own copies', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    expect(claudePrecomputes()).toBe(false);
    // A copy starts at the first batch, past 80% of the limit; the CLI's PreCompact comes at 170 000, under 90% of it.
    const hooks = stepTurn({ first: 165_000, second: 170_000, preCompact: true });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
      { event: 'PreCompact', output: {} },
    ]);
    expect(queries.every(query => query.interrupts === 0)).toBe(true);
    expect(claudePrecomputes()).toBe(true);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.flatMap(message => message.parts).some(part => part.type === 'text' && part.text === 'finished here')).toBe(true);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
    // The copy that started before the precompute was seen.
    expect(calls.filter(call => call.options.resumeSessionAt !== undefined)).toHaveLength(1);
    // From now on the core makes no copy: a second thread past 80% starts none.
    const next = await stepThread(client);
    stepTurn({ first: 165_000, second: 170_000 });
    expect(await runTurn(client, next.threadId, 'work')).toBe('done');
    expect(calls.filter(call => call.options.resumeSessionAt !== undefined)).toEqual([]);
  } finally { client.close(); }
});

test('a native threshold the CLI kept below the limit makes its PreCompact no precompute', async () => {
  const client = await harness.connect();
  try {
    const { threadId } = await stepThread(client);
    // A 200 000-token model window cannot hold a 200 000-token threshold: the CLI keeps its own, lower one.
    stepTurn({ first: 150_000, second: 167_000, preCompact: true, window: 200_000 });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(queries.some(query => (query.compactionThreshold ?? STEP_LIMIT) < STEP_LIMIT)).toBe(true);
    expect(claudePrecomputes()).toBe(false);
  } finally { client.close(); }
});

test('a precompute is a PreCompact under 90% of the limit or of another trigger', () => {
  expect(isPrecompute('auto', 170_000, 200_000)).toBe(true);
  expect(isPrecompute('auto', 180_000, 200_000)).toBe(false);
  expect(isPrecompute('auto', null, 200_000)).toBe(false);
  expect(isPrecompute('auto', 10_000, null)).toBe(false);
  expect(isPrecompute('manual', 10_000, 200_000)).toBe(false);
  expect(isPrecompute('precompute', null, null)).toBe(true);
});

test('a boundary the core answers with no swap leaves the loop and the native compaction alone', async () => {
  const client = await harness.connect();
  try {
    const { threadId, finished } = await stepThread(client);
    // Too far from the limit for a copy at the first batch: none exists when the limit is reached.
    const hooks = stepTurn({ first: 100_000, second: 200_500, preCompact: true });
    expect(await runTurn(client, threadId, 'work')).toBe('done');
    expect(hooks).toEqual([
      { event: 'PostToolBatch', output: {} },
      { event: 'PostToolBatch', output: {} },
      { event: 'PreCompact', output: {} },
    ]);
    expect(calls.filter(call => call.options.resumeSessionAt !== undefined || call.options.resume === 'sess-copy')).toEqual([]);
    expect(queries.every(query => query.interrupts === 0)).toBe(true);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-main');
    expect(thread.sessionGeneration ?? 0).toBe(0);
    expect(thread.messages.flatMap(message => message.parts).some(part => part.type === 'text' && part.text === 'finished here')).toBe(true);
    await waitFor(() => finished.length > 0);
    expect(finished).toEqual(['done']);
  } finally { client.close(); }
});

test('a boundary wait that timed out leaves no waiter for the next entry to wake', async () => {
  const turn = new ClaudeTurn({ log: () => undefined, thread: { context: null } } as unknown as TurnContext);
  const timers: unknown[] = [];
  const cleared: unknown[] = [];
  let polling = false;
  const realSet = globalThis.setTimeout;
  const realClear = globalThis.clearTimeout;
  globalThis.setTimeout = ((...args: Parameters<typeof setTimeout>) => { const timer = realSet(...args); if (polling) timers.push(timer); return timer; }) as typeof setTimeout;
  globalThis.clearTimeout = ((timer: Parameters<typeof clearTimeout>[0]) => { cleared.push(timer); realClear(timer); }) as typeof clearTimeout;
  try {
    for (let poll = 0; poll < 3; poll += 1) {
      polling = true;
      const wait = turn.nextEntry(0);
      polling = false;
      await wait;
    }
    turn.handle(sdk({ type: 'user', uuid: 'entry-late', session_id: 'sess', parent_tool_use_id: null, message: { role: 'user', content: [] } }));
  } finally {
    globalThis.setTimeout = realSet;
    globalThis.clearTimeout = realClear;
  }
  expect(timers).toHaveLength(3);
  // A wait that ended on its timer is gone: the entry that came after wakes nothing of it.
  expect(cleared.filter(timer => timers.includes(timer))).toEqual([]);
});

/** A main-loop turn on session `fixture-session` fed by hand, and the meter reading its result gives. */
function lateTurn(): { turn: ClaudeTurn; stream: (event: object) => void; meter: () => number | null } {
  const noop = (): undefined => undefined;
  let tokens: number | null = null;
  const turn = new ClaudeTurn({
    thread: { id: 'thread-late', model: 'claude-sonnet-5' }, turn: { id: 'turn-late' }, sessionId: 'fixture-session',
    context: (context: { tokens: number }) => { tokens = context.tokens; }, log: noop, commands: noop,
    emit: { startMessage: () => 'message-late', part: noop, delta: noop, complete: noop, patchTool: noop },
  } as unknown as TurnContext);
  const stream = (event: object): void => turn.handle(sdk({ type: 'stream_event', session_id: 'fixture-session', parent_tool_use_id: null, event }));
  const meter = (): number | null => {
    turn.handle(sdk({ type: 'result', subtype: 'success', session_id: 'fixture-session', usage: { input_tokens: 199_000 }, modelUsage: {}, result: '' }));
    return tokens;
  };
  return { turn, stream, meter };
}

const lateTool = (id: string): object => ({ type: 'tool_use', id, name: 'Read', input: { file_path: `${id}.txt` } });
const lateSnapshot = (turn: ClaudeTurn, uuid: string, content: object[], id = 'msg_named'): void => turn.handle(sdk({
  type: 'assistant', uuid, session_id: 'fixture-session', parent_tool_use_id: null, message: { id, content, usage: { input_tokens: 190_000 } },
}));
const lateResult = (turn: ClaudeTurn, uuid: string, id: string, output: string): void => turn.handle(sdk({
  type: 'user', uuid, session_id: 'fixture-session', parent_tool_use_id: null, message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content: output }] },
}));

test.each([['alone', false], ['after a text block of it', true]] as const)(
  'a late named snapshot of an unnamed stream %s keeps the step boundary at its tool result',
  (_name, textFirst) => {
    const { turn, stream, meter } = lateTurn();
    stream({ type: 'message_start', message: {} });
    stream({ type: 'content_block_start', index: 0, content_block: lateTool('tool-a') });
    stream({ type: 'message_delta', delta: { stop_reason: 'tool_use' }, usage: { iterations: [{ type: 'message', input_tokens: 199_000, output_tokens: 100 }] } });
    stream({ type: 'message_stop' });
    lateResult(turn, 'entry-result', 'tool-a', 'a'.repeat(16_000));
    const handoff = { checkpoint: { sessionId: 'fixture-session', entry: 'entry-result' }, tokens: 199_000 + 100 + 4_000, window: null };
    expect(turn.boundary(['tool-a'], 0)).toEqual(handoff);
    // The SDK yields the message's snapshots only now: the chain already holds them before the result.
    if (textFirst) lateSnapshot(turn, 'entry-text', [{ type: 'text', text: 'Read the fixture' }]);
    lateSnapshot(turn, 'entry-snapshot', [lateTool('tool-a')]);
    expect(turn.boundary(['tool-a'], 0)).toEqual(handoff);
    expect(meter()).toBe(199_000);
  },
);

test('a late snapshot of a batch with a call still running hands no step boundary over, then the stream\'s reading', () => {
  const { turn, stream, meter } = lateTurn();
  stream({ type: 'message_start', message: {} });
  stream({ type: 'content_block_start', index: 0, content_block: lateTool('tool-a') });
  stream({ type: 'content_block_start', index: 1, content_block: lateTool('tool-b') });
  stream({ type: 'message_delta', delta: { stop_reason: 'tool_use' }, usage: { iterations: [{ type: 'message', input_tokens: 199_000, output_tokens: 100 }] } });
  stream({ type: 'message_stop' });
  lateResult(turn, 'entry-a', 'tool-a', 'a'.repeat(16_000));
  // A text block of the message first: the streamed calls its next snapshot carries name it, B still running.
  lateSnapshot(turn, 'entry-text', [{ type: 'text', text: 'Read both fixtures' }]);
  lateSnapshot(turn, 'entry-snapshot', [lateTool('tool-a'), lateTool('tool-b')]);
  expect(turn.boundary(['tool-a'], 0)).toBeNull();
  expect(turn.boundary(['tool-a', 'tool-b'], 0)).toBeNull();
  lateResult(turn, 'entry-b', 'tool-b', 'b'.repeat(4_000));
  expect(turn.boundary(['tool-a', 'tool-b'], 0)).toMatchObject({ checkpoint: { entry: 'entry-b' }, tokens: 199_000 + 100 + 5_000 });
  expect(meter()).toBe(199_000);
});

/** An unnamed stream that opened `calls`, its final pass 199,000 tokens in and 100 out, and its stop. */
function lateStream(stream: (event: object) => void, calls: string[]): void {
  stream({ type: 'message_start', message: {} });
  calls.forEach((id, index) => stream({ type: 'content_block_start', index, content_block: lateTool(id) }));
  stream({ type: 'message_delta', delta: { stop_reason: 'tool_use' }, usage: { iterations: [{ type: 'message', input_tokens: 199_000, output_tokens: 100 }] } });
  stream({ type: 'message_stop' });
}

test('a result of the stream between its late text and tool snapshots moves the step boundary to it', () => {
  const { turn, stream, meter } = lateTurn();
  lateStream(stream, ['tool-a', 'tool-b']);
  lateResult(turn, 'entry-a', 'tool-a', 'a'.repeat(16_000));
  lateSnapshot(turn, 'entry-text', [{ type: 'text', text: 'Read both fixtures' }]);
  lateResult(turn, 'entry-b', 'tool-b', 'b'.repeat(4_000));
  // The call the stream opened names the text's message only now: both results are that message's.
  lateSnapshot(turn, 'entry-snapshot', [lateTool('tool-b')]);
  expect(turn.boundary(['tool-a', 'tool-b'], 0)).toMatchObject({ checkpoint: { entry: 'entry-b' }, tokens: 199_000 + 100 + 5_000 });
  expect(meter()).toBe(199_000);
});

test.each([
  ['a result of another call', (turn: ClaudeTurn): void => lateResult(turn, 'entry-x', 'tool-x', 'x'.repeat(4_000))],
  ['a new request', (_turn: ClaudeTurn, stream: (event: object) => void): void => stream({ type: 'message_start', message: {} })],
  ['a compaction', (turn: ClaudeTurn): void => turn.handle(sdk({ type: 'system', subtype: 'compact_boundary', uuid: 'entry-compact', session_id: 'fixture-session',
    compact_metadata: { trigger: 'auto', pre_tokens: 199_000 } }))],
] as const)('%s after a late named text snapshot leaves it its own message', (_name, between) => {
  const { turn, stream, meter } = lateTurn();
  lateStream(stream, ['tool-a']);
  lateResult(turn, 'entry-a', 'tool-a', 'a'.repeat(16_000));
  lateSnapshot(turn, 'entry-text', [{ type: 'text', text: 'Read the fixture' }]);
  between(turn, stream);
  lateSnapshot(turn, 'entry-snapshot', [lateTool('tool-a')]);
  expect(turn.boundary(['tool-a'], 0)?.checkpoint?.entry).not.toBe('entry-a');
  expect(meter()).not.toBe(199_000);
});

test('a late text snapshot with the ID a tool snapshot gave the stream keeps the step boundary, another ID ends it', () => {
  const { turn, stream, meter } = lateTurn();
  lateStream(stream, ['tool-a']);
  lateResult(turn, 'entry-a', 'tool-a', 'a'.repeat(16_000));
  lateSnapshot(turn, 'entry-snapshot', [lateTool('tool-a')]);
  lateSnapshot(turn, 'entry-text', [{ type: 'text', text: 'Read the fixture' }]);
  expect(turn.boundary(['tool-a'], 0)).toEqual({ checkpoint: { sessionId: 'fixture-session', entry: 'entry-a' }, tokens: 199_000 + 100 + 4_000, window: null });
  lateSnapshot(turn, 'entry-other', [{ type: 'text', text: 'Something else' }], 'msg_other');
  expect(turn.boundary(['tool-a'], 0)).toBeNull();
  expect(meter()).toBe(190_000);
});

test('a swap to a copy that named no size writes the first request\'s last model pass at once', () => {
  const readings: number[] = [];
  const turn = new ClaudeTurn({
    log: () => undefined, sessionId: 'sess-old', provider: {}, turn: { id: 'trn', startedAt: 1 },
    thread: { context: { tokens: 150_000, window: 200_000, at: 1 }, sessionGeneration: 0 },
    emit: { startMessage: () => 'msg', part: () => undefined, delta: () => undefined },
    context: (use: { tokens: number }) => readings.push(use.tokens),
  } as unknown as TurnContext);
  turn.beginSwap({ sessionId: 'sess-copy', tail: 'go on', attachments: [], postTokens: null });
  turn.takeSwap();
  turn.handle(sdk({ type: 'assistant', uuid: 'a-1', session_id: 'sess-copy', parent_tool_use_id: null,
    message: { id: 'm-1', role: 'assistant', content: [], usage: {
      input_tokens: 50_000, output_tokens: 25,
      iterations: [
        { type: 'message', input_tokens: 20_000, output_tokens: 20 },
        { type: 'message', input_tokens: 29_000, cache_read_input_tokens: 1_000, output_tokens: 5 },
      ],
    } } }));
  expect(readings).toEqual([30_000]);
});
