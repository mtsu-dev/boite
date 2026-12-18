import { afterEach, beforeEach, expect, test } from 'bun:test';
import { RpcErrorCode } from '@boite/contracts';
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import type { ThreadSummary, Turn, Usage, WorkflowRun } from '@boite/contracts';
import { echoThread, startTestCore } from './harness.ts';
import type { TestCore } from './harness.ts';
import { MAX_USAGE_EDGES, sessionUsage, usageHistory } from '../src/usage.ts';
import { connect } from '../src/client.ts';
import type { Connection } from '../src/router.ts';
import { priceOf } from '../src/pricing/index.ts';
import { workflowUsage } from '../src/workflows/usage.ts';
import { rejection, thrown } from './settle.ts';

const DAY = 86_400_000;
const D0 = Date.UTC(2026, 8, 1);
const EDGES = [D0, D0 + DAY, D0 + 2 * DAY, D0 + 3 * DAY];

let harness: TestCore;
let turnCount = 0;

beforeEach(async () => {
  harness = await startTestCore();
  turnCount = 0;
});

afterEach(async () => {
  await harness.stop();
});

/** A turn this core recorded: its buckets are canonical. */
function usage(inputTokens: number, outputTokens: number, cacheReadTokens = 0, cost: number | null = null): Usage {
  return { inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens: 0, buckets: 1, costUsdEquivalent: cost };
}

/** A turn an older core recorded, as its provider counted it. */
function legacy(inputTokens: number, outputTokens: number, cacheReadTokens: number, cacheWriteTokens: number): Usage {
  return { inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens, costUsdEquivalent: null };
}

function turn(thread: ThreadSummary, finishedAt: number | null, spent: Usage | null, execution?: { providerId: string; model: string | null } | null): Turn {
  turnCount += 1;
  const base: Turn = {
    id: `turn_${turnCount}`,
    threadId: thread.id,
    status: finishedAt === null ? 'running' : 'done',
    queuedAt: (finishedAt ?? D0) - 1000,
    startedAt: (finishedAt ?? D0) - 900,
    finishedAt,
    usage: spent,
    error: null,
  };
  if (execution === null) return base;
  const chosen = execution ?? { providerId: thread.providerId, model: thread.model };
  return {
    ...base,
    execution: {
      providerId: chosen.providerId,
      accountId: thread.accountId,
      model: chosen.model,
      effort: null,
      speed: null,
      permissionMode: thread.permissionMode,
      sessionId: null,
      sessionGeneration: 0,
      selectionVersion: 0,
    },
  };
}

async function threads(): Promise<{ echo: ThreadSummary; codex: ThreadSummary }> {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client, 'Echo work');
  const echo = harness.core.threads.require(threadId);
  const codex: ThreadSummary = { ...echo, id: 'thr_codex', title: 'Codex work', providerId: 'codex', model: 'gpt-legacy', archived: true };
  harness.core.journal.putThread(codex);
  return { echo, codex };
}

test('projectless usage keeps a null project identity', async () => {
  const { echo } = await threads();
  harness.core.journal.putThread({ ...echo, projectId: null });
  harness.core.journal.putTurn(turn(echo, D0, usage(1, 2)));
  expect(harness.core.journal.usageByThread(D0, D0 + DAY)[0]?.project_id).toBeNull();
});

test('usage.history skips decoding other projects for rankings but keeps their slot totals', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  journal.putThread({ ...codex, projectId: null });
  journal.putTurn(turn(echo, D0, usage(1, 2)));
  journal.putTurn(turn(codex, D0, usage(5, 6)));
  // The slot already carries the sum. Even a damaged raw report outside the project must stay unread.
  journal.db.query("UPDATE turns SET usage = '{' WHERE thread_id = ?").run(codex.id);
  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES, projectId: echo.projectId });
  expect(history.threads.map(row => row.threadId)).toEqual([echo.id]);
  expect(history.projects?.find(row => row.projectId === null)?.usage.inputTokens).toBe(5);
  expect(history.rows.map(row => row.usage.inputTokens)).toEqual([1]);
});

test('usage.history yields to a disconnect and abandons the read', async () => {
  const { echo } = await threads();
  const { journal, router } = harness.core;
  journal.db.transaction(() => {
    for (let i = 0; i < 1024; i++) journal.putTurn(turn(echo, D0 + i, usage(i, 2)));
  })();
  const connection: Connection = {
    id: 'usage', subscriptions: new Set(), identity: { principal: 'owner', sessionId: null, threadId: null },
    sendEvent() {}, close() {},
  };
  const active = new AbortController(), queued = new AbortController();
  const read = (signal: AbortSignal) => thrown(Promise.resolve(router.dispatch('usage.history', { edges: EDGES }, { connection, signal })));
  // A worker reply can beat setImmediate. Disconnect after dispatch, before the reply can run.
  const post = Worker.prototype.postMessage;
  let scans = 0;
  Worker.prototype.postMessage = new Proxy(post, {
    apply(target, worker, args) {
      Reflect.apply(target, worker, args);
      if (args[0]?.kind === 'usage' && args[0].path === journal.db.filename) {
        scans++;
        queueMicrotask(() => active.abort());
      }
    },
  });
  try {
    const first = read(active.signal), second = read(queued.signal);
    queued.abort();
    expect(await first).toThrow('Usage history cancelled');
    expect(await second).toThrow('Usage history cancelled');
    expect(await read(AbortSignal.abort())).toThrow('Usage history cancelled');
    expect(scans).toBe(1);
  } finally {
    Worker.prototype.postMessage = post;
  }
  const client = await harness.connect();
  expect((await client.call('usage.history', { edges: EDGES })).threads[0]?.turns).toBe(1024);
});

test('usage.history reads the committed journal on a separate connection', async () => {
  const { echo } = await threads();
  const journal = harness.core.journal;
  journal.putTurn(turn(echo, D0, usage(1, 2)));
  const client = await harness.connect();
  // Only the writer sees these empty shadows. Both scans must use the reader.
  journal.db.exec('CREATE TEMP TABLE turns AS SELECT * FROM main.turns WHERE 0');
  journal.db.exec('CREATE TEMP TABLE usage_slots AS SELECT * FROM main.usage_slots WHERE 0');
  try {
    const history = await client.call('usage.history', { edges: EDGES });
    expect(history.rows.map(row => row.turns)).toEqual([1]);
    expect(history.threads.map(row => row.threadId)).toEqual([echo.id]);
  } finally {
    journal.db.exec('DROP TABLE temp.turns; DROP TABLE temp.usage_slots');
  }
});

test('usage.history puts a turn finished on an edge in the later bucket and drops turns outside the range', async () => {
  const { echo } = await threads();
  const journal = harness.core.journal;
  journal.putTurn(turn(echo, D0 - 1, usage(1000, 1000)));
  journal.putTurn(turn(echo, D0, usage(1, 10)));
  journal.putTurn(turn(echo, D0 + DAY - 1, usage(2, 20)));
  journal.putTurn(turn(echo, D0 + DAY, usage(4, 40)));
  journal.putTurn(turn(echo, D0 + 3 * DAY, usage(1000, 1000)));
  journal.putTurn(turn(echo, null, usage(1000, 1000)));

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES });
  expect(history.edges).toEqual(EDGES);
  expect(history.rows.map((row) => [row.bucket, row.turns, row.usage.inputTokens, row.usage.outputTokens])).toEqual([
    [0, 2, 3, 30],
    [1, 1, 4, 40],
  ]);
});

test('usage.history splits providers and models, counts unreported turns and reads every turn\'s buckets as stored', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  const day = D0 + 2 * DAY + 3_600_000;
  journal.putTurn(turn(echo, day, usage(10, 5, 0, 0.25), { providerId: 'claude', model: 'opus' }));
  journal.putTurn(turn(echo, day + 1, usage(20, 5, 0, 0.5), { providerId: 'claude', model: 'opus' }));
  journal.putTurn(turn(echo, day + 2, usage(7, 3), { providerId: 'claude', model: null }));
  journal.putTurn(turn(echo, day + 3, null, { providerId: 'claude', model: null }));
  // Codex turns are stored like every other: the input without the cache.
  journal.putTurn(turn(codex, day + 4, usage(200, 50, 800), { providerId: 'codex', model: 'gpt-5' }));
  // A listed model with no usage reported stays unpriced rather than $0.
  journal.putTurn(turn(codex, day + 4, null, { providerId: 'codex', model: 'gpt-5-mini' }));
  // Saved before execution snapshots: counted under the thread's provider and model.
  journal.putTurn(turn(codex, day + 5, usage(60, 10, 40), null));

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES });
  const rows = history.rows.map((row) => ({
    at: `${row.bucket}:${row.providerId}:${row.model}`,
    turns: row.turns,
    reported: row.reported,
    priced: row.priced,
    input: row.usage.inputTokens,
    cacheRead: row.usage.cacheReadTokens,
    cost: row.usage.costUsdEquivalent,
  }));
  const gpt5 = priceOf('gpt-5')!.rates;
  expect(rows).toEqual([
    { at: '2:claude:null', turns: 2, reported: 1, priced: 0, input: 7, cacheRead: 0, cost: null },
    { at: '2:claude:opus', turns: 2, reported: 2, priced: 2, input: 30, cacheRead: 0, cost: 0.75 },
    // gpt-5 has public rates: the 200 uncached input, 50 output and 800 cache reads.
    { at: '2:codex:gpt-5', turns: 1, reported: 1, priced: 1, input: 200, cacheRead: 800, cost: expect.closeTo((200 * gpt5.input + 50 * gpt5.output + 800 * gpt5.cacheRead) / 1_000_000, 12) },
    { at: '2:codex:gpt-5-mini', turns: 1, reported: 0, priced: 0, input: 0, cacheRead: 0, cost: null },
    { at: '2:codex:gpt-legacy', turns: 1, reported: 1, priced: 0, input: 60, cacheRead: 40, cost: null },
  ]);

  const byThread = Object.fromEntries(history.threads.map((thread) => [thread.threadId, thread]));
  expect(byThread[echo.id]).toMatchObject({ title: 'Echo work', providerId: 'echo', archived: false, turns: 4 });
  expect(byThread[echo.id]?.usage).toEqual({ inputTokens: 37, outputTokens: 13, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: 0.75 });
  expect(byThread[codex.id]).toMatchObject({ title: 'Codex work', providerId: 'codex', archived: true, turns: 3 });
  expect(byThread[codex.id]?.usage.inputTokens).toBe(260);
});

test('usage.history prices tokens at the public rates, whatever running total the agent reported', async () => {
  const { echo } = await threads();
  const journal = harness.core.journal;
  const day = D0 + 3_600_000;
  const spent = (cost: number | null, hourWrites = 0): Usage => ({ inputTokens: 1_000, outputTokens: 2_000, cacheReadTokens: 1_000_000, cacheWriteTokens: 100_000, ...(hourWrites > 0 ? { cacheWriteHourTokens: hourWrites } : {}), buckets: 1, costUsdEquivalent: cost });
  // A resumed Claude CLI charged a stopped turn the whole session again; the same tokens priced at the rates cost about a dollar.
  journal.putTurn(turn(echo, day, spent(180.78, 100_000), { providerId: 'claude', model: 'claude-opus-5-5' }));
  // A delegated thread records the model with its provider's prefix, and the driver could not take the turn's share apart.
  journal.putTurn(turn(echo, day + 1, spent(null, 100_000), { providerId: 'claude', model: 'claude/claude-opus-5-5' }));
  // OpenCode writes the five-minute cache, Claude Code the one-hour cache: the turn says which, not the provider's descriptor.
  journal.putTurn(turn(echo, day + 2, spent(0.01), { providerId: 'opencode', model: 'anthropic/claude-opus-5-5' }));
  // A provider removed since keeps the price its turns recorded.
  journal.putTurn(turn(echo, day + 2, spent(0.02, 100_000), { providerId: 'removed-claude', model: 'claude-opus-5-5' }));
  // A turn that wrote at both lifetimes pays each write its own rate.
  journal.putTurn(turn(echo, day + 2, spent(0.03, 40_000), { providerId: 'mixed', model: 'claude-opus-5-5' }));
  // No public rate: the agent's own figure stays.
  journal.putTurn(turn(echo, day + 3, spent(0.4), { providerId: 'opencode', model: 'house-model' }));

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES });
  const hour = priceOf('claude-opus-5-5', true)!;
  const fiveMinutes = priceOf('claude-opus-5-5')!;
  expect(hour.rates.cacheWrite).toBe(hour.rates.input * 2);
  const cost = (rates: typeof hour.rates) => (1_000 * rates.input + 2_000 * rates.output + 1_000_000 * rates.cacheRead + 100_000 * rates.cacheWrite) / 1_000_000;
  const rows = Object.fromEntries(history.rows.map((row) => [`${row.providerId}:${row.model}`, row]));
  expect(rows['claude:claude-opus-5-5']).toMatchObject({ priced: 1, price: hour });
  expect(rows['claude:claude-opus-5-5']!.usage.costUsdEquivalent).toBeCloseTo(cost(hour.rates), 10);
  expect(rows['claude:claude-opus-5-5']!.usage.costUsdEquivalent!).toBeLessThan(2);
  expect(rows['claude:claude/claude-opus-5-5']).toMatchObject({ priced: 1, price: hour });
  expect(rows['claude:claude/claude-opus-5-5']!.usage.costUsdEquivalent).toBeCloseTo(cost(hour.rates), 10);
  expect(rows['opencode:anthropic/claude-opus-5-5']).toMatchObject({ priced: 1, price: fiveMinutes });
  expect(rows['opencode:anthropic/claude-opus-5-5']!.usage.costUsdEquivalent).toBeCloseTo(cost(fiveMinutes.rates), 10);
  expect(rows['opencode:house-model']).toMatchObject({ priced: 1, price: null, usage: { costUsdEquivalent: 0.4 } });
  expect(rows['removed-claude:claude-opus-5-5']).toMatchObject({ priced: 1, price: hour });
  expect(rows['removed-claude:claude-opus-5-5']!.usage.costUsdEquivalent).toBeCloseTo(cost(hour.rates), 10);
  const mixed = cost(fiveMinutes.rates) + 40_000 * (hour.rates.cacheWrite - fiveMinutes.rates.cacheWrite) / 1_000_000;
  expect(rows['mixed:claude-opus-5-5']).toMatchObject({ priced: 1, price: fiveMinutes, usage: { cacheWriteTokens: 100_000, cacheWriteHourTokens: 40_000 } });
  expect(rows['mixed:claude-opus-5-5']!.usage.costUsdEquivalent).toBeCloseTo(mixed, 10);
  // The thread ranking prices the same way.
  expect(history.threads.find((thread) => thread.threadId === echo.id)?.usage.costUsdEquivalent).toBeCloseTo(3 * cost(hour.rates) + cost(fiveMinutes.rates) + mixed + 0.4, 10);
});

test('a turn that reported a cost and no tokens keeps that cost when its row is priced at the rates', async () => {
  const { echo } = await threads();
  const journal = harness.core.journal;
  const day = D0 + 3_600_000;
  const model = { providerId: 'claude', model: 'claude-opus-5-5' };
  const priced: Usage = { inputTokens: 1_000, outputTokens: 2_000, cacheReadTokens: 1_000_000, cacheWriteTokens: 100_000, cacheWriteHourTokens: 100_000, buckets: 1, costUsdEquivalent: 1 };
  // A Claude compaction an earlier core recorded: the CLI reported zero tokens and charged the summary request.
  const compaction: Usage = { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, buckets: 1, costUsdEquivalent: 0.21 };
  journal.putTurn(turn(echo, day, priced, model));
  journal.putTurn(turn(echo, day + 1, compaction, model));
  journal.putTurn(turn(echo, day + 2, { ...compaction, costUsdEquivalent: null }, model));
  // An older core charged a stopped turn the resumed session's whole total: that figure stays out.
  journal.putTurn(turn(echo, day + 3, { ...legacy(0, 0, 0, 0), costUsdEquivalent: 180.78 }, model));

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES });
  const hour = priceOf('claude-opus-5-5', true)!.rates;
  const rated = (1_000 * hour.input + 2_000 * hour.output + 1_000_000 * hour.cacheRead + 100_000 * hour.cacheWrite) / 1_000_000;
  const [row] = history.rows;
  expect(row).toMatchObject({ turns: 4, reported: 4, estimated: 1 });
  expect(row!.usage.costUsdEquivalent).toBeCloseTo(rated + 0.21, 10);
  expect(history.threads[0]!.usage.costUsdEquivalent).toBeCloseTo(rated + 0.21, 10);
});

test('usage.history reads turns an older core recorded with the provider\'s current protocol and counts them as estimated', async () => {
  const { codex } = await threads();
  const journal = harness.core.journal;
  const day = D0 + 3_600_000;
  // Codex counted both caches inside its input; a turn recorded since did not.
  journal.putTurn(turn(codex, day, legacy(1000, 50, 800, 100), { providerId: 'codex', model: 'gpt-5' }));
  journal.putTurn(turn(codex, day + 1, usage(100, 50, 800), { providerId: 'codex', model: 'gpt-5' }));
  // Claude Code wrote for an hour.
  journal.putTurn(turn(codex, day + 2, legacy(1_000, 2_000, 1_000_000, 100_000), { providerId: 'claude', model: 'claude-opus-5-5' }));
  // No provider says what this one counted: its turn stays as stored, and estimated.
  journal.putTurn(turn(codex, day + 3, legacy(500, 5, 300, 0), { providerId: 'gone', model: 'house-model' }));
  journal.putTurn(turn(codex, day + 4, usage(500, 5, 300), { providerId: 'kept', model: 'house-model' }));

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES });
  const rows = Object.fromEntries(history.rows.map((row) => [row.providerId, row]));
  expect(rows.codex).toMatchObject({ turns: 2, reported: 2, estimated: 1, usage: { inputTokens: 200, cacheReadTokens: 1600, cacheWriteTokens: 100 } });
  const hour = priceOf('claude-opus-5-5', true)!;
  expect(rows.claude).toMatchObject({ estimated: 1, price: hour, usage: { cacheWriteHourTokens: 100_000 } });
  expect(rows.claude!.usage.costUsdEquivalent).toBeCloseTo((1_000 * hour.rates.input + 2_000 * hour.rates.output + 1_000_000 * hour.rates.cacheRead + 100_000 * hour.rates.cacheWrite) / 1_000_000, 10);
  expect(rows.gone).toMatchObject({ estimated: 1, usage: { inputTokens: 500, cacheReadTokens: 300 } });
  expect(rows.kept).not.toHaveProperty('estimated');
  expect(rows.kept!.usage.inputTokens).toBe(500);
});

test('a row that joins newer five-minute writes and older hour writes shows the rate most of its writes paid', async () => {
  const { codex } = await threads();
  const model = { providerId: 'claude', model: 'claude-opus-5-5' };
  harness.core.journal.putTurn(turn(codex, D0 + 1, { ...usage(10, 10), cacheWriteTokens: 10 }, model));
  harness.core.journal.putTurn(turn(codex, D0 + 2, legacy(10, 10, 0, 1000), model));

  const client = await harness.connect();
  const [row] = (await client.call('usage.history', { edges: EDGES, providerId: 'claude' })).rows;
  expect(row).toMatchObject({ estimated: 1, usage: { cacheWriteTokens: 1010, cacheWriteHourTokens: 1000 } });
  expect(row!.price).toEqual(priceOf('claude-opus-5-5', true));
});

test('every reader sums an older Codex turn and a newer one as the same disjoint buckets', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  journal.putThread({ ...codex, parentThreadId: echo.id });
  journal.db.run("INSERT INTO delegated_agents VALUES (?, ?, 'req', 'fp', 'default', 'task')", [codex.id, echo.id]);
  journal.db.run("INSERT INTO workflow_steps VALUES (?, 'run_mixed', 'step')", [codex.id]);
  journal.putTurn(turn(codex, D0 + 1, legacy(1000, 50, 800, 100), { providerId: 'codex', model: 'gpt-5' }));
  journal.putTurn(turn(codex, D0 + 2, usage(10, 5, 20), { providerId: 'codex', model: 'gpt-5' }));
  const buckets = (spent: Usage | undefined) => spent && [spent.inputTokens, spent.outputTokens, spent.cacheReadTokens, spent.cacheWriteTokens];
  const expected = [110, 55, 820, 100];

  const client = await harness.connect();
  const history = await client.call('usage.history', { edges: EDGES, providerId: 'codex' });
  expect(history.rows.map((row) => row.estimated)).toEqual([1]);
  expect(buckets(history.rows[0]?.usage)).toEqual(expected);
  expect(buckets(history.threads[0]?.usage)).toEqual(expected);
  expect(buckets((await client.call('usage.get', { threadId: codex.id })).total)).toEqual(expected);
  expect(sessionUsage(harness.core, codex.id, 0, '').tokens).toBe(1085);
  expect(buckets(workflowUsage(harness.core, { id: 'run_mixed', nodes: [] } as unknown as WorkflowRun).usage)).toEqual(expected);
  expect(buckets(harness.core.delegation.get(echo.id).usage)).toEqual(expected);
});

test('usage.history keeps the top threads of each ranking', async () => {
  const { echo } = await threads();
  const journal = harness.core.journal;
  for (let index = 0; index < 14; index++) {
    const thread: ThreadSummary = { ...echo, id: `thr_many_${index}`, title: `Thread ${index}` };
    journal.putThread(thread);
    journal.putTurn(turn(thread, D0 - index - 1, usage(1, 0)));
    for (let count = 0; count <= index; count++) journal.putTurn(turn(thread, D0 + index * 100 + count, usage(100, 0)));
  }
  // The previous day's ties must select the same ten threads regardless of SQLite's scan order.
  const tied = (projectId?: string | null) => usageHistory(harness.core, [D0 - DAY, D0], undefined, projectId)
    .threads.map(thread => thread.threadId).sort();
  journal.db.exec('PRAGMA reverse_unordered_selects = ON');
  try {
    const all = tied();
    expect(all).toHaveLength(10);
    expect(all).toEqual(tied(echo.projectId));
  } finally {
    journal.db.exec('PRAGMA reverse_unordered_selects = OFF');
  }
  // The cheapest in tokens, but the only one priced.
  const priced: ThreadSummary = { ...echo, id: 'thr_priced', title: 'Priced' };
  journal.putThread(priced);
  journal.putTurn(turn(priced, D0 + 5000, usage(1, 0, 0, 3)));

  const client = await harness.connect();
  const ids = (await client.call('usage.history', { edges: EDGES })).threads.map((thread) => thread.threadId).sort();
  expect(ids).toEqual(['thr_many_10', 'thr_many_11', 'thr_many_12', 'thr_many_13', 'thr_many_4', 'thr_many_5', 'thr_many_6', 'thr_many_7', 'thr_many_8', 'thr_many_9', 'thr_priced']);
  // A low-usage provider must still get its own ranking, even after a thread switched providers.
  journal.putTurn(turn(priced, D0 + 6000, usage(4, 2), { providerId: 'muse', model: 'default' }));
  const filtered = await client.call('usage.history', { edges: EDGES, providerId: 'muse' });
  expect(filtered.rows).toHaveLength(1);
  expect(filtered.rows[0]).toMatchObject({ providerId: 'muse', turns: 1 });
  expect(filtered.threads).toHaveLength(1);
  expect(filtered.threads[0]).toMatchObject({ threadId: priced.id, providerId: 'muse', turns: 1, usage: { inputTokens: 4, outputTokens: 2, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } });
});

test('usage.history rejects edges that are not ascending timestamps', async () => {
  const client = await harness.connect();
  const bad: unknown[] = [[], [D0], [D0, D0], [D0 + 1, D0], [D0, Number.NaN], [D0, '2026-09-02'], Array.from({ length: MAX_USAGE_EDGES + 1 }, (_, index) => D0 + index), undefined];
  for (const edges of bad) {
    let failure = '';
    try {
      await client.call('usage.history', { edges } as { edges: number[] });
    } catch (error) {
      failure = (error as Error).message;
    }
    expect(failure).toBe(`edges: expected 2 to ${MAX_USAGE_EDGES} strictly ascending timestamps in milliseconds`);
  }
  for (const providerId of ['', ' ', null, 42]) {
    expect(await thrown(client.call('usage.history', { edges: EDGES, providerId } as { edges: number[]; providerId: string }))).toThrow('providerId: expected a non-empty provider id');
  }
  expect((await client.call('usage.history', { edges: EDGES, providerId: 'removed-provider' })).rows).toEqual([]);
});

/** What the journal still holds of the turns a removal erased. */
function kept(): { finished_at: number; provider_id: string; model: string | null; usage: string | null }[] {
  return harness.core.journal.db.query('SELECT * FROM removed_turn_usage ORDER BY finished_at, rowid').all() as ReturnType<typeof kept>;
}

test('removing a project preserves usage totals and marks its rankings until restoration', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  const project = harness.core.projects.require(echo.projectId);
  const cwd = join(harness.dataDir, 'staying');
  mkdirSync(cwd);
  journal.putProject({ id: 'prj_staying', name: 'Staying', path: cwd, createdAt: D0 });
  const staying: ThreadSummary = { ...echo, id: 'thr_staying', title: 'Staying work', projectId: 'prj_staying', cwd };
  journal.putThread(staying);
  const opus = { providerId: 'claude', model: 'claude-opus-5-5' };
  journal.putTurn(turn(echo, D0 + 1, usage(10, 5, 0, 0.25), opus));
  // The same day, provider and model in a project that stays: one row joins both.
  journal.putTurn(turn(staying, D0 + 2, usage(20, 5, 0, 0.5), opus));
  journal.putTurn(turn(echo, D0 + DAY - 1, null, opus));
  // On the edge, so the later day; a compaction that charged a cost and no token.
  journal.putTurn(turn(echo, D0 + DAY, { ...usage(0, 0), costUsdEquivalent: 0.21 }, opus));
  // Saved by an older core before execution snapshots: its thread names the provider and model.
  journal.putTurn(turn(codex, D0 + DAY + 1, legacy(1000, 50, 800, 100), null));
  journal.putTurn(turn(codex, D0 + 2 * DAY, usage(200, 50, 800), { providerId: 'codex', model: 'gpt-5' }));
  // Never finished: counted neither before nor after.
  journal.putTurn(turn(echo, null, usage(1000, 1000)));

  const client = await harness.connect();
  // Days, and edges a millisecond apart around the turns, so a kept time rounded at all would move a turn.
  const fine = [D0, D0 + DAY - 1, D0 + DAY, D0 + DAY + 1, D0 + 3 * DAY];
  const read = () => Promise.all([EDGES, fine].flatMap((edges) => [client.call('usage.history', { edges }), client.call('usage.history', { edges, providerId: 'codex' })]));
  const before = await read();
  expect(before[0]!.rows.map((row) => [row.bucket, row.providerId, row.model, row.turns, row.reported, row.estimated ?? 0])).toEqual([
    [0, 'claude', 'claude-opus-5-5', 3, 2, 0],
    [1, 'claude', 'claude-opus-5-5', 1, 1, 0],
    [1, 'codex', 'gpt-legacy', 1, 1, 1],
    [2, 'codex', 'gpt-5', 1, 1, 0],
  ]);
  expect(before[1]!.rows.map((row) => row.providerId)).toEqual(['codex', 'codex']);
  expect(before[2]!.rows.map((row) => [row.bucket, row.turns])).toEqual([[0, 2], [1, 1], [2, 1], [3, 1], [3, 1]]);

  await client.call('projects.remove', { projectId: echo.projectId! });
  expect(journal.getThread(echo.id)).toBeNull();
  expect(journal.getThread(codex.id)).toBeNull();
  expect(await read()).toEqual(before.map(history => ({
    ...history,
    threads: history.threads.map(thread => thread.projectId === project.id ? { ...thread, archived: true } : thread),
    projects: history.projects?.map(entry => entry.projectId === project.id ? { ...entry, removed: true } : entry),
  })));
  expect((await client.call('projects.add', { path: project.path })).id).toBe(project.id);
  expect(await read()).toEqual(before);
});

test('purging a deleted conversation leaves usage.history as it was', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  const opus = { providerId: 'claude', model: 'claude-opus-5-5' };
  journal.putTurn(turn(echo, D0 + 1, usage(10, 5, 0, 0.25), opus));
  journal.putTurn(turn(echo, D0 + DAY + 2, null, opus));
  journal.putTurn(turn(codex, D0 + 3, usage(7, 3)));

  const client = await harness.connect();
  const read = () => client.call('usage.history', { edges: EDGES });
  const before = await read();
  expect(before.rows.map((row) => [row.bucket, row.providerId, row.turns, row.reported])).toEqual([[0, 'claude', 1, 1], [0, 'codex', 1, 1], [1, 'claude', 1, 0]]);
  await client.call('threads.remove', { threadId: echo.id });
  // In the deleted list the conversation still counts.
  expect((await read()).rows).toEqual(before.rows);
  expect(journal.purgeDeletedThreads(Date.now())).toBe(1);
  expect(journal.getThread(echo.id)).toBeNull();
  const after = await read();
  expect(after.rows).toEqual(before.rows);
  expect(after.threads.map((thread) => thread.threadId)).toEqual([codex.id]);
});

test('a removed project keeps its history and usage attribution', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client, 'Secret plans');
  const thread = harness.core.threads.require(threadId);
  const finished = client.next('turn.finished', (finishedTurn) => finishedTurn.threadId === threadId, 10000);
  await client.call('turns.start', { threadId, prompt: 'whisper the launch codes' });
  await finished;
  expect(harness.core.journal.listMessages(threadId).length).toBeGreaterThan(0);
  const now = Date.now();
  const query = { edges: [now - DAY, now + DAY] };
  const before = await client.call('usage.history', query);

  await client.call('projects.remove', { projectId: thread.projectId! });
  expect(kept()).toEqual([]);
  expect(await client.call('usage.history', { ...query, projectId: thread.projectId })).toEqual({
    ...before,
    threads: before.threads.map(thread => ({ ...thread, archived: true })),
    projects: before.projects?.map(project => ({ ...project, removed: true })),
  });
  const detail = await client.call('usage.thread', { ...query, threadId });
  expect(detail.thread).toEqual({ ...before.threads[0]!, archived: true });
  expect(detail.turns).toHaveLength(1);
  await client.call('projects.add', { path: thread.cwd });
  expect(await client.call('usage.history', query)).toEqual(before);
  expect(harness.core.journal.listMessages(threadId).find(message => message.role === 'user')?.parts[0])
    .toMatchObject({ type: 'text', text: 'whisper the launch codes' });
});

test('paired usage keeps totals and hides conversations and projects no longer visible', async () => {
  const owner = await harness.connect();
  const { echo } = await threads();
  harness.core.journal.putTurn(turn(echo, D0, usage(10, 5)));
  const deleted = { ...echo, id: 'thr_deleted_usage', title: 'Deleted usage' };
  harness.core.journal.putThread(deleted);
  harness.core.journal.putTurn(turn(deleted, D0, usage(20, 5)));
  const query = { edges: EDGES };
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    expect(phone.principal).toBe('session');
    const before = await phone.call('usage.history', query);
    expect(before.threads.map(thread => thread.threadId).sort()).toEqual([echo.id, deleted.id].sort());
    expect((await phone.call('usage.thread', { ...query, threadId: echo.id })).thread.title).toBe(echo.title);
    await owner.call('projects.remove', { projectId: echo.projectId! });
    expect((await rejection(phone.call('threads.get', { threadId: echo.id }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.NotFound } });
    const history = await phone.call('usage.history', query);
    expect(history.rows).toEqual(before.rows);
    expect(history.threads).toEqual([]);
    expect(history.projects).toEqual([]);
    expect((await phone.call('usage.history', { ...query, projectId: echo.projectId })).rows).toEqual([]);
    expect((await rejection(phone.call('usage.thread', { ...query, threadId: echo.id }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.NotFound } });
    expect(await phone.call('usage.get', {})).toEqual({ byThread: {}, total: (await owner.call('usage.get', {})).total });
    expect((await rejection(phone.call('usage.get', { threadId: echo.id }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.NotFound } });
    await owner.call('projects.add', { path: echo.cwd });
    expect(await phone.call('usage.history', query)).toEqual(before);
    await owner.call('threads.remove', { threadId: deleted.id });
    const afterDelete = await phone.call('usage.history', query);
    expect(afterDelete.rows).toEqual(before.rows);
    expect(afterDelete.threads.map(thread => thread.threadId)).toEqual([echo.id]);
    expect((await rejection(phone.call('usage.thread', { ...query, threadId: deleted.id }))).reason).toMatchObject({ rpc: { code: RpcErrorCode.NotFound } });
  } finally {
    phone.close();
  }
});

test('an incognito conversation leaves no usage behind, whether erased, purged at startup or swept with a project', async () => {
  const client = await harness.connect();
  const journal = harness.core.journal;
  const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
  const incognito = await client.call('threads.create', { projectId: harness.core.projects.drafts().id, providerId: 'echo', accountId: account.id, incognito: true });
  const finished = client.next('turn.finished', (finishedTurn) => finishedTurn.threadId === incognito.id, 10000);
  await client.call('turns.start', { threadId: incognito.id, prompt: 'nobody may know' });
  await finished;
  const now = Date.now();
  const edges = [now - DAY, now + DAY];
  expect((await client.call('usage.history', { edges })).rows).toHaveLength(1);
  await client.call('threads.remove', { threadId: incognito.id });
  expect((await client.call('usage.history', { edges })).rows).toEqual([]);

  // What a core that stopped left: erased at the next start.
  const { echo } = await threads();
  const left: ThreadSummary = { ...echo, id: 'thr_left', incognito: true };
  journal.putThread(left);
  journal.putTurn(turn(left, D0 + 1, usage(1, 1)));
  journal.purgeIncognitoThreads();
  // An incognito conversation and its subagent caught in a project removal.
  const root: ThreadSummary = { ...echo, id: 'thr_hidden', incognito: true };
  const child: ThreadSummary = { ...echo, id: 'thr_hidden_child', parentThreadId: root.id };
  journal.putThread(root);
  journal.putThread(child);
  journal.putTurn(turn(root, D0 + 2, usage(2, 2)));
  journal.putTurn(turn(child, D0 + 3, usage(3, 3)));
  await client.call('projects.remove', { projectId: echo.projectId! });
  expect(journal.getThread(root.id)).toBeNull();
  expect(kept()).toEqual([]);
  expect((await client.call('usage.history', { edges: EDGES })).rows).toEqual([]);
});

test('usage.history says what open incognito conversations and every thread below them spent, archived subagents included', async () => {
  const { echo, codex } = await threads();
  const journal = harness.core.journal;
  const root: ThreadSummary = { ...echo, id: 'thr_private', incognito: true };
  // Archived, so `threads.list` no longer names it, and a level further down.
  const child: ThreadSummary = { ...echo, id: 'thr_private_child', parentThreadId: root.id, archived: true };
  const grandchild: ThreadSummary = { ...codex, id: 'thr_private_grandchild', parentThreadId: child.id, archived: false };
  for (const thread of [root, child, grandchild]) journal.putThread(thread);
  const day = D0 + 3_600_000;
  journal.putTurn(turn(echo, day, usage(1000, 100)));
  journal.putTurn(turn(root, day + 1, usage(1, 10)));
  journal.putTurn(turn(child, day + 2, usage(2, 20)));
  journal.putTurn(turn(grandchild, day + 3, usage(4, 40), { providerId: 'codex', model: 'gpt-5' }));
  // Outside the range: not part of the answer.
  journal.putTurn(turn(child, D0 - 1, usage(500, 500)));

  const client = await harness.connect();
  const tokens = (spent: Usage | undefined) => spent && [spent.inputTokens, spent.outputTokens];
  const history = await client.call('usage.history', { edges: EDGES });
  expect(history.rows.reduce((sum, row) => sum + row.usage.inputTokens, 0)).toBe(1007);
  expect(tokens(history.incognito)).toEqual([7, 70]);
  expect(tokens((await client.call('usage.history', { edges: EDGES, providerId: 'codex' })).incognito)).toEqual([4, 40]);
  expect(tokens((await client.call('usage.history', { edges: EDGES, projectId: null })).incognito)).toEqual([0, 0]);
});

test('usage.history reads a real echo turn', async () => {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const finished = client.next('turn.finished', (finishedTurn) => finishedTurn.threadId === threadId, 10000);
  await client.call('turns.start', { threadId, prompt: 'one two three' });
  await finished;
  const now = Date.now();
  const history = await client.call('usage.history', { edges: [now - DAY, now + DAY] });
  expect(history.rows).toHaveLength(1);
  expect(history.rows[0]).toMatchObject({ bucket: 0, providerId: 'echo', turns: 1, reported: 1 });
  expect(history.rows[0]?.usage.outputTokens).toBe(3);
  expect(history.threads.map((thread) => thread.threadId)).toEqual([threadId]);
});
