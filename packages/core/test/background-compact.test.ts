import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import { DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import { makeAgent } from './agent-fixture.ts';
import type { CoreClient } from '../src/client.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { AUTO_COMPACT } from '../src/threads/auto-compact.ts';
import { BACKGROUND_COMPACT, fits } from '../src/threads/background-compact.ts';
import { setDriver } from '../src/drivers/index.ts';
import { echoDriver } from '../src/drivers/echo.ts';
import type { SpliceFrom, StepBoundary, StepDecision, TurnContext, TurnHandle } from '../src/drivers/types.ts';
import { SPLICED_STEP_PROMPT } from '../src/continuation.ts';

let h: TestCore;
const saved = { compact: { ...AUTO_COMPACT }, background: { ...BACKGROUND_COMPACT } };
beforeEach(async () => {
  AUTO_COMPACT.settleMs = 20;
  // Echo reads 100 tokens plus one per character. A limit of 1000 starts a copy from 800.
  BACKGROUND_COMPACT.minTokens = 0;
  h = await startTestCore({ version: '2.1.0', agentDefaults: 'boot' });
});
afterEach(async () => {
  await h.stop();
  Object.assign(AUTO_COMPACT, saved.compact);
  Object.assign(BACKGROUND_COMPACT, saved.background);
});

/** The copy runs under its own key, so its turns are told apart from the thread's. */
const isCopy = (ctx: TurnContext) => ctx.thread.id.endsWith('~compact');

async function turn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const done = client.next('turn.finished', t => t.threadId === threadId);
  await client.call('turns.start', { threadId, prompt });
  await done;
}
const compactions = async (client: CoreClient, threadId: string) =>
  (await client.call('threads.get', { threadId })).turns.filter(t => t.execution?.operation === 'compact');
async function setUp(client: CoreClient): Promise<string> {
  await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
  const { threadId } = await echoThread(h, client);
  await client.call('settings.set', { autoCompact: { tokens: 1000, moments: ['turn-end'] }, backgroundCompaction: true });
  return threadId;
}

/** The subagent policy of the in-turn tests: a limit of 1000, no idle moment, the copy on. */
const SUBAGENT_POLICY = { autoCompact: { tokens: 1000, moments: [] }, backgroundCompaction: true };

/** A delegated child of a fresh parent, its first and only turn running `task`. */
async function child(client: CoreClient, task: string): Promise<{ parentId: string; childId: string }> {
  const parentId = await setUp(client);
  await client.call('settings.set', { autoCompact: null, backgroundCompaction: false, compactionByType: { subagent: SUBAGENT_POLICY } });
  const { accountId, model } = h.core.threads.require(parentId);
  await client.call('delegation.configure', { threadId: parentId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true,
    profiles: [{ id: 'worker', name: 'Worker', providerId: 'echo', accountId, model: model!, effort: null }] } });
  const spawned = await client.call('delegation.spawn', { threadId: parentId, profileId: 'worker', task, requestId: `long-${Date.now()}` });
  return { parentId, childId: spawned.thread.id };
}

/** One echo turn's worth of tool calls: each adds 25 tokens to the context the next request carries. */
const TOOLS = (count: number) => '[tool]'.repeat(count);

/** A copy held until `release`, whose `stop` only counts: a test chooses when it ends. */
function heldCopy(): { run: (ctx: TurnContext) => TurnHandle; release: () => void; started: () => number; stops: () => number } {
  const gate = Promise.withResolvers<void>();
  let started = 0;
  let stops = 0;
  return {
    run: ctx => { started += 1; return { done: gate.promise.then(() => echoDriver.startTurn(ctx).done), stop: () => { stops += 1; } }; },
    release: () => gate.resolve(),
    started: () => started,
    stops: () => stops,
  };
}

interface LongTurn {
  /** How a copy runs; echo's own by default. */
  copy?: (ctx: TurnContext) => TurnHandle;
  /** Called before each step of the child's turn with what the agent reports there; returns what goes to the core. */
  boundary?: (boundary: StepBoundary, threadId: string) => StepBoundary;
}

/** A delegated child runs `task` as its one long turn, every step recorded. */
async function longTurn(client: CoreClient, task: string, options: LongTurn = {}) {
  const steps: { tokens: number; swapped: boolean }[] = [];
  const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
    if (isCopy(ctx)) return (options.copy ?? echoDriver.startTurn)(ctx);
    const step = ctx.step;
    if (step === undefined || h.core.journal.getThread(ctx.thread.id)?.parentThreadId == null) return echoDriver.startTurn(ctx);
    // The fake agent reads the task alone: the delegation guide around it would start the context past the limit.
    return echoDriver.startTurn({ ...ctx, prompt: task, step: async reported => {
      const boundary = options.boundary?.(reported, ctx.thread.id) ?? reported;
      const decision = await step(boundary);
      steps.push({ tokens: boundary.tokens, swapped: decision !== null });
      return decision;
    } });
  } });
  try {
    // One event for some forty steps: about 0.3 s, and more than the usual 5 s once on a slow Intel Mac runner.
    const done = client.next('turn.finished', t => t.threadId !== undefined && h.core.journal.getThread(t.threadId)?.parentThreadId != null, 20_000);
    const { childId } = await child(client, task);
    const turn = await done;
    const thread = await client.call('threads.get', { threadId: childId });
    const background = thread.messages.filter(m => m.turnId === turn.id).flatMap(m => m.parts).filter(p => p.type === 'compaction' && p.background === true);
    return { childId, turn, thread, steps, background };
  } finally { restore(); }
}

describe('background compaction', () => {
  test('a single long turn crosses the limit and takes its copy before the turn ends', async () => {
    const swaps: { turnId: string | null; generation: number; tail: string; sessionId: string; splice?: StepDecision['swap']['splice'] }[] = [];
    const prompts: { threadId: string; prompt: string }[] = [];
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (isCopy(ctx) || ctx.step === undefined) return echoDriver.startTurn(ctx);
      prompts.push({ threadId: ctx.thread.id, prompt: ctx.prompt });
      const step = ctx.step;
      // The fake agent reads the task alone: the delegation guide around it would start the context past the limit.
      return echoDriver.startTurn({ ...ctx, prompt: TOOLS(40), step: async boundary => {
        const decision = await step(boundary);
        if (decision !== null) {
          const thread = h.core.journal.getThread(ctx.thread.id)!;
          swaps.push({ turnId: h.core.journal.runningTurn(ctx.thread.id)?.id ?? null, generation: thread.sessionGeneration ?? 0, tail: decision.swap.tail, sessionId: decision.swap.sessionId, splice: decision.swap.splice });
        }
        return decision;
      } });
    } });
    const staged = spyOn(h.core.threads.spawns, 'stageResult');
    const client = await h.connect();
    try {
      // As in `longTurn`: one event for a whole long turn.
      const done = client.next('turn.finished', t => t.threadId !== undefined && h.core.journal.getThread(t.threadId)?.parentThreadId != null, 20_000);
      const { childId } = await child(client, TOOLS(40));
      const turn = await done;
      expect(turn.threadId).toBe(childId);
      // The context passed 850 tokens and then 1000 inside this one turn: the copy was taken while it ran.
      expect(swaps).toHaveLength(1);
      const swap = swaps[0]!;
      expect(swap.turnId).toBe(turn.id);
      expect(swap.generation).toBe(1);
      const thread = await client.call('threads.get', { threadId: childId });
      const source = `echo-${childId}`;
      expect(swap.sessionId.startsWith(`${source}~`)).toBe(true);
      expect(thread.sessionId).toBe(swap.sessionId);
      expect(thread.sessionGeneration).toBe(1);
      // The divider sits in this turn's own messages, and the turn went on after it on the compacted session.
      const own = thread.messages.filter(m => m.turnId === turn.id);
      const at = own.findIndex(m => m.parts.some(p => p.type === 'compaction'));
      expect(own[at]!.parts.find(p => p.type === 'compaction')).toMatchObject({ type: 'compaction', trigger: 'auto', postTokens: 300, background: true });
      expect(own.slice(at + 1).flatMap(m => m.parts).filter(p => p.type === 'tool').length).toBeGreaterThan(0);
      // The compacted session's first message is what happened since the copy, tools included.
      expect(swap.tail).toContain('<recent-history>');
      expect(swap.tail).toContain('[Assistant tool call]: fake_tool');
      expect(swap.tail.endsWith('Continue the current task.')).toBe(true);
      // A driver that joins the source's entries after the fork to the copy's transcript sends this instead.
      expect(swap.splice).toEqual({ from: { sessionId: source, entry: expect.any(String) }, prompt: SPLICED_STEP_PROMPT });
      expect(thread.context?.tokens).toBeLessThan(850);
      expect(await compactions(client, childId)).toEqual([]);
      expect(turn.status).toBe('done');
      expect(staged.mock.calls.filter(([t]) => t.threadId === childId)).toHaveLength(1);
      // Only one prompt opened the turn: the tail was not held back for the next one.
      expect(prompts.filter(p => p.threadId === childId)).toHaveLength(1);
      expect(h.core.journal.getSetting(`compaction-tail:${childId}`)).toBeUndefined();
    } finally { staged.mockRestore(); restore(); client.close(); }
  });

  test('a copy still running when the context reaches the limit is awaited, then taken', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      const run = await longTurn(client, TOOLS(40), {
        copy: copy.run,
        // The copy ends only once the step at the limit is waiting for it.
        boundary: boundary => { if (boundary.tokens >= 1000) setTimeout(copy.release, 50); return boundary; },
      });
      expect(copy.started()).toBe(1);
      // The first step at the limit (1015 tokens) waited and took it, rather than going on without it.
      expect(run.steps.filter(step => step.swapped)).toEqual([{ tokens: 1015, swapped: true }]);
      expect(run.background).toHaveLength(1);
      expect(run.thread.sessionGeneration).toBe(1);
      expect(run.turn.status).toBe('done');
    } finally { copy.release(); client.close(); }
  });

  test('a copy that fails gives no swap, and the turn still finishes', async () => {
    let copies = 0;
    const client = await h.connect();
    try {
      const run = await longTurn(client, TOOLS(40), {
        copy: ctx => { copies += 1; return { done: Promise.resolve({ status: 'error' as const, sessionId: ctx.sessionId, usage: null, error: 'copy refused' }), stop: () => undefined }; },
      });
      expect(copies).toBeGreaterThan(0);
      // Two failures in a row and the thread stops trying.
      expect(copies).toBeLessThanOrEqual(BACKGROUND_COMPACT.maxFailures);
      expect(run.steps.some(step => step.swapped)).toBe(false);
      expect(run.background).toEqual([]);
      expect(run.turn.status).toBe('done');
      expect(run.thread.sessionGeneration ?? 0).toBe(0);
    } finally { client.close(); }
  });

  test('a copy of a context that shrank since is dropped', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      let inTurn = -1, copies = 0;
      // From 940 tokens on, the agent reports less than when the copy started at 865.
      // Only the first copy is held: the one the turn's end starts can reach the
      // driver before or after the turn's driver is put back, and must not hang.
      const run = await longTurn(client, TOOLS(40), { copy: ctx => (++copies === 1 ? copy.run(ctx) : echoDriver.startTurn(ctx)), boundary: boundary => {
        // The next step: the copy was already stopped, inside the turn.
        if (boundary.tokens === 965) inTurn = copy.stops();
        return boundary.tokens >= 940 ? { ...boundary, tokens: 600 } : boundary;
      } });
      expect(copy.started()).toBe(1);
      expect(inTurn).toBe(1);
      expect(copy.stops()).toBe(1);
      // The limit reached by the end of the turn starts a second copy, cut at that end, which the idle thread takes.
      // The echo session the turn ran on, the thread read back after the turn may already hold the swapped one.
      const before = `echo-${run.childId}`;
      await waitFor(() => (h.core.journal.getThread(run.childId)!.sessionGeneration ?? 0) === 1);
      expect(h.core.journal.getThread(run.childId)!.sessionId).toBe(`${before}~${run.turn.id}`);
      // The dropped copy's late success is thrown away.
      copy.release();
      await Bun.sleep(100);
      expect(run.steps.some(step => step.swapped)).toBe(false);
      expect(h.core.journal.getThread(run.childId)!.sessionGeneration ?? 0).toBe(1);
      expect(h.core.journal.getThread(run.childId)!.sessionId).toBe(`${before}~${run.turn.id}`);
    } finally { copy.release(); client.close(); }
  });

  test('a native compaction inside the turn drops the copy, and one that finishes later is thrown away', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      // The copy starts at 857 tokens, then the agent compacts by itself at 882 and goes on from 300.
      let inTurn = -1;
      const run = await longTurn(client, `${TOOLS(23)}[compact]${TOOLS(10)}`, { copy: copy.run, boundary: boundary => {
        // The first step after the compaction, before the core sees its smaller context: the part alone dropped the copy.
        if (boundary.tokens === 325) inTurn = copy.stops();
        return boundary;
      } });
      expect(copy.started()).toBe(1);
      expect(inTurn).toBe(1);
      expect(copy.stops()).toBe(1);
      const parts = run.thread.messages.filter(m => m.turnId === run.turn.id).flatMap(m => m.parts).filter(p => p.type === 'compaction');
      expect(parts.map(p => p.type === 'compaction' && p.background === true)).toEqual([false]);
      // The dropped copy now finishes: its summary is never applied.
      const sessionId = h.core.journal.getThread(run.childId)!.sessionId;
      copy.release();
      await Bun.sleep(100);
      expect(run.steps.some(step => step.swapped)).toBe(false);
      const thread = h.core.journal.getThread(run.childId)!;
      expect(thread.sessionGeneration ?? 0).toBe(0);
      expect(thread.sessionId).toBe(sessionId);
    } finally { copy.release(); client.close(); }
  });

  test('background work in flight at the limit keeps the copy from being taken', async () => {
    const client = await h.connect();
    try {
      const run = await longTurn(client, TOOLS(40), {
        boundary: (boundary, threadId) => {
          if (boundary.tokens === 990) h.core.threads.agentState.noteBackground(threadId, [{ id: 'bg1', kind: 'shell', description: 'watch', toolId: null, startedAt: Date.now() }]);
          return boundary;
        },
      });
      expect(run.steps.some(step => step.swapped)).toBe(false);
      expect(run.background).toEqual([]);
      expect(run.turn.status).toBe('done');
      expect(run.thread.sessionGeneration ?? 0).toBe(0);
    } finally { client.close(); }
  });

  test('background work at the limit drops a running copy at once rather than waiting for it', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      let due = 0;
      const after: { stops: number; waited: number }[] = [];
      await longTurn(client, TOOLS(40), {
        copy: copy.run,
        boundary: (boundary, threadId) => {
          if (boundary.tokens === 990) h.core.threads.agentState.noteBackground(threadId, [{ id: 'bg1', kind: 'shell', description: 'watch', toolId: null, startedAt: Date.now() }]);
          // The copy would end 300 ms after the step at the limit.
          if (boundary.tokens === 1015) { due = Date.now(); setTimeout(copy.release, 300); }
          if (boundary.tokens === 1040) after.push({ stops: copy.stops(), waited: Date.now() - due });
          return boundary;
        },
      });
      expect(copy.started()).toBe(1);
      // The step at 1015 went on without waiting, the copy stopped.
      expect(after).toHaveLength(1);
      expect(after[0]!.stops).toBe(1);
      expect(after[0]!.waited).toBeLessThan(250);
    } finally { copy.release(); client.close(); }
  });

  test('a turn whose boundaries name another session than the thread\'s drops the copy of the thread\'s', async () => {
    const client = await h.connect();
    try {
      // From 915 on, the agent runs on a session it forked away to, which the thread does not name.
      const run = await longTurn(client, TOOLS(40), { boundary: boundary =>
        boundary.tokens >= 915 && boundary.checkpoint !== null ? { ...boundary, checkpoint: { ...boundary.checkpoint, sessionId: 'forked-elsewhere' } } : boundary });
      expect(run.steps.some(step => step.tokens >= 1000)).toBe(true);
      expect(run.steps.some(step => step.swapped)).toBe(false);
      // Past the limit at its end, the idle thread takes the copy cut there, on its own session, never the forked one.
      await waitFor(() => (h.core.journal.getThread(run.childId)!.sessionGeneration ?? 0) === 1);
      expect(h.core.journal.getThread(run.childId)!.sessionId).toBe(`echo-${run.childId}~${run.turn.id}`);
    } finally { client.close(); }
  });

  test('a copy past its time is dropped at its deadline, and the success it reports later is thrown away', async () => {
    BACKGROUND_COMPACT.timeoutMs = 80;
    // One failure is the thread's last here: a turn still under the limit 80 ms after its copy began,
    // on a slow runner, would start the second copy the thread is otherwise allowed.
    BACKGROUND_COMPACT.maxFailures = 1;
    const copy = heldCopy();
    const client = await h.connect();
    try {
      // The copy reports a good compaction at 100 ms, after its 80 ms deadline.
      const run = await longTurn(client, TOOLS(40), { copy: ctx => { setTimeout(copy.release, 100); return copy.run(ctx); } });
      expect(copy.started()).toBe(1);
      expect(copy.stops()).toBe(1);
      expect(run.steps.some(step => step.swapped)).toBe(false);
      await Bun.sleep(150);
      const thread = await client.call('threads.get', { threadId: run.childId });
      expect(thread.sessionGeneration ?? 0).toBe(0);
      expect(thread.messages.flatMap(m => m.parts).filter(p => p.type === 'compaction' && p.background === true)).toEqual([]);
    } finally { copy.release(); client.close(); }
  });

  test('a parent with a delegated child still at work crosses the limit and does not swap', async () => {
    const client = await h.connect();
    let restore = () => {};
    let childId = '';
    try {
      const created = await child(client, '[sleep:2000]');
      childId = created.childId;
      await waitFor(() => h.core.journal.runningTurn(childId) !== null);
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] }, backgroundCompaction: true, compactionByType: {} });
      const steps: { tokens: number; swapped: boolean }[] = [];
      let copies = 0;
      restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
        if (isCopy(ctx)) { copies += 1; return echoDriver.startTurn(ctx); }
        const step = ctx.step;
        if (ctx.thread.id !== created.parentId || step === undefined) return echoDriver.startTurn(ctx);
        return echoDriver.startTurn({ ...ctx, prompt: TOOLS(40), step: async boundary => {
          const decision = await step(boundary);
          steps.push({ tokens: boundary.tokens, swapped: decision !== null });
          return decision;
        } });
      } });
      await turn(client, created.parentId, TOOLS(40));
      // The copy was made, then refused at the limit while the child still ran.
      expect(copies).toBe(1);
      expect(steps.some(step => step.tokens >= 1000)).toBe(true);
      expect(steps.some(step => step.swapped)).toBe(false);
      expect(h.core.journal.runningTurn(childId)).not.toBeNull();
      expect(h.core.journal.getThread(created.parentId)!.sessionGeneration ?? 0).toBe(0);
    } finally { if (childId) h.core.threads.stopTurn(childId); restore(); client.close(); }
  });

  test('stopping a turn that waits on a running copy stops the copy and lets the turn finish stopped', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      const run = await longTurn(client, TOOLS(40), {
        copy: copy.run,
        // Stop once the step at the limit is waiting for the copy.
        boundary: (boundary, threadId) => { if (boundary.tokens >= 1000) setTimeout(() => h.core.threads.stopTurn(threadId), 20); return boundary; },
      });
      expect(run.turn.status).toBe('stopped');
      expect(copy.stops()).toBe(1);
      expect(run.steps.some(step => step.swapped)).toBe(false);
    } finally { copy.release(); client.close(); }
  });

  test('stopping a turn between the start band and the limit stops its running copy once', async () => {
    const copy = heldCopy();
    const client = await h.connect();
    try {
      // The copy starts at 865; Stop arrives at 890, below the limit, with no step waiting.
      const run = await longTurn(client, TOOLS(40), {
        copy: copy.run,
        boundary: (boundary, threadId) => { if (boundary.tokens === 890) setTimeout(() => h.core.threads.stopTurn(threadId), 0); return boundary; },
      });
      expect(run.turn.status).toBe('stopped');
      expect(copy.started()).toBe(1);
      expect(copy.stops()).toBe(1);
      expect(run.steps.some(step => step.tokens >= 1000)).toBe(false);
      copy.release();
      await Bun.sleep(100);
      // Its late summary is never applied.
      expect(h.core.journal.getThread(run.childId)!.sessionGeneration ?? 0).toBe(0);
    } finally { copy.release(); client.close(); }
  });

  test('a copy compacts near the limit and the thread takes it at the next pause, then sends what came after', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const prompts: string[] = [];
    const before: TurnContext['sessionBefore'][] = [];
    // What the copy's agent counted by its end, which the compacted session resumes with.
    const copyTotals = { costUsd: 55.632, tokens: 50_782_400 };
    // A driver that cannot swap inside a turn takes its copy at the pause.
    const restore = setDriver('echo', { ...echoDriver, capabilities: {}, startTurn(ctx) {
      if (!isCopy(ctx)) { prompts.push(ctx.prompt); before.push(ctx.sessionBefore); return echoDriver.startTurn({ ...ctx, step: undefined }); }
      // The copy waits until the conversation went on without it.
      let stopped = false;
      const done = gate.then(async () => stopped ? { status: 'stopped' as const, sessionId: ctx.sessionId, usage: null } : { ...await echoDriver.startTurn(ctx).done, agentTotals: copyTotals });
      return { done, stop: () => { stopped = true; release(); } };
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      const source = h.core.journal.getThread(threadId)!;
      expect(source.context?.tokens).toBe(860);
      const cut = h.core.journal.lastTurn(threadId)!.id;
      // The thread stays free while its copy runs.
      await turn(client, threadId, `meanwhile ${'y'.repeat(760)}`);
      expect(h.core.journal.getThread(threadId)!.sessionId).toBe(source.sessionId);
      release();
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      const swapped = await client.call('threads.get', { threadId });
      // The fork the copy compacted, taken without a compaction turn.
      expect(swapped.sessionId).toBe(`${source.sessionId}~${cut}`);
      expect(swapped.context?.tokens).toBe(300);
      expect(await compactions(client, threadId)).toEqual([]);
      const divider = swapped.messages.flatMap(m => m.parts).find(p => p.type === 'compaction');
      expect(divider).toMatchObject({ type: 'compaction', trigger: 'auto', postTokens: 300, background: true });

      await turn(client, threadId, 'next request');
      const carried = prompts.at(-1)!;
      expect(carried).toContain('<recent-history>');
      expect(carried).toContain('meanwhile');
      expect(carried).not.toContain('x'.repeat(760));
      expect(carried.endsWith('Current user request:\nnext request')).toBe(true);
      // The first turn on the compacted session starts from the copy's totals, which no turn of its own recorded.
      expect(before.at(-1)).toEqual(copyTotals);
      // Once carried, the tail is not sent again.
      await turn(client, threadId, 'after that');
      expect(prompts.at(-1)).toBe('after that');
    } finally { release(); restore(); client.close(); }
  });

  test('a driver that joins what came after the fork to the compacted transcript sends the next request alone', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const prompts: string[] = [];
    const spliced: { cwd: string; from: SpliceFrom; into: string }[] = [];
    const restore = setDriver('echo', { ...echoDriver, capabilities: { spliceTail: (_env, cwd, from, into) => { spliced.push({ cwd, from, into }); return true; } }, startTurn(ctx) {
      if (!isCopy(ctx)) { prompts.push(ctx.prompt); return echoDriver.startTurn({ ...ctx, step: undefined }); }
      // The copy waits until the conversation went on without it.
      return { done: gate.then(() => echoDriver.startTurn(ctx).done), stop: release };
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      const source = h.core.journal.getThread(threadId)!;
      await turn(client, threadId, `meanwhile ${'y'.repeat(760)}`);
      release();
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      const swapped = h.core.journal.getThread(threadId)!;
      expect(spliced).toEqual([{ cwd: source.cwd, from: { sessionId: source.sessionId!, entry: expect.any(String) }, into: swapped.sessionId! }]);
      // The compacted transcript holds the turn after the fork: the next prompt carries no text tail.
      await turn(client, threadId, 'next request');
      expect(prompts.at(-1)).toBe('next request');
    } finally { release(); restore(); client.close(); }
  });

  test('a copy is kept while its summary and what came after it land below the start of the band', async () => {
    // A small fixed tail bound: the copy's own summary size decides instead.
    BACKGROUND_COMPACT.tailTokens = 50;
    const copy = heldCopy();
    const restore = setDriver('echo', { ...echoDriver, capabilities: {}, startTurn(ctx) {
      if (isCopy(ctx)) return copy.run(ctx);
      return echoDriver.startTurn({ ...ctx, step: undefined });
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      const source = h.core.journal.getThread(threadId)!;
      const cut = h.core.journal.lastTurn(threadId)!.id;
      // 100 tokens more than the copy saw: its 300-token summary plus them stays under 800.
      await turn(client, threadId, 'y'.repeat(860));
      expect(h.core.journal.getThread(threadId)!.context?.tokens).toBe(960);
      copy.release();
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      expect(h.core.journal.getThread(threadId)!.sessionId).toBe(`${source.sessionId}~${cut}`);
      expect(copy.started()).toBe(1);
      expect(await compactions(client, threadId)).toEqual([]);
    } finally { copy.release(); restore(); client.close(); }
  });

  test('a copy fits while its summary and tail stay below the start of the band', () => {
    // 80% of a 200 000 limit is 160 000.
    expect(fits(200_000, 60_000, { postTokens: 20_000 })).toBe(true);
    expect(fits(200_000, 20_000, { postTokens: 145_000 })).toBe(false);
    // Still running: no summary size yet, only a tail the size of the limit stops it.
    expect(fits(200_000, 150_000, null)).toBe(true);
    expect(fits(200_000, 200_000, null)).toBe(false);
    // No summary size: the fixed bound, 30 000 tokens or a quarter of the limit.
    expect(fits(200_000, 30_000, { postTokens: null })).toBe(true);
    expect(fits(200_000, 30_001, { postTokens: null })).toBe(false);
    expect(fits(null, 30_001, { postTokens: 10 })).toBe(false);
  });

  test('a driver that swaps inside a turn takes a ready copy at the pause once a turn like the last would reach the limit', async () => {
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      // No idle moment: only the copy or the limit may compact at a pause.
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
      await turn(client, threadId, 'x'.repeat(740));
      const source = h.core.journal.getThread(threadId)!;
      const cut = h.core.journal.lastTurn(threadId)!.id;
      // 840 tokens and no growth known yet: the copy waits for a step at the limit.
      await Bun.sleep(150);
      expect(h.core.journal.getThread(threadId)!.sessionGeneration ?? 0).toBe(source.sessionGeneration ?? 0);
      // 950 tokens, 110 more than the last turn: one more like it would pass 1000.
      await turn(client, threadId, 'x'.repeat(850));
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      expect(h.core.journal.getThread(threadId)!.sessionId).toBe(`${source.sessionId}~${cut}`);
      expect(await compactions(client, threadId)).toEqual([]);
    } finally { client.close(); }
  });

  test('the limit waits for a copy still running rather than compacting while it does', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>(resolve => { release = resolve; });
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (!isCopy(ctx)) return echoDriver.startTurn(ctx);
      return { done: gate.then(() => echoDriver.startTurn(ctx).done), stop: () => release() };
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      const generation = h.core.journal.getThread(threadId)!.sessionGeneration ?? 0;
      // 1050 tokens, within the tail a copy may leave behind.
      await turn(client, threadId, 'z'.repeat(950));
      await new Promise(resolve => setTimeout(resolve, 150));
      expect(await compactions(client, threadId)).toEqual([]);
      release();
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === generation + 1);
      expect(await compactions(client, threadId)).toEqual([]);
    } finally { release(); restore(); client.close(); }
  });

  test('a copy that fails leaves the limit to the blocking compaction', async () => {
    let copies = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (!isCopy(ctx)) return echoDriver.startTurn(ctx);
      copies += 1;
      return { done: Promise.resolve({ status: 'error' as const, sessionId: ctx.sessionId, usage: null, error: 'copy refused' }), stop: () => undefined };
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      // No moment of its own, so only the limit compacts in place.
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: [] } });
      await turn(client, threadId, 'x'.repeat(760));
      await waitFor(() => copies === 1);
      const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
      await turn(client, threadId, 'x'.repeat(950));
      expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
      const thread = await client.call('threads.get', { threadId });
      expect(thread.messages.flatMap(m => m.parts).some(p => p.type === 'compaction' && p.background === true)).toBe(false);
    } finally { restore(); client.close(); }
  });

  test('a ready copy that background work keeps from being taken leaves the background moment to compact in place', async () => {
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await client.call('settings.set', { autoCompact: { tokens: 1000, moments: ['background'] } });
      h.core.threads.agentState.noteBackground(threadId, [{ id: 'bg1', kind: 'shell', description: 'watch', toolId: null, startedAt: Date.now() }]);
      const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact');
      await turn(client, threadId, 'x'.repeat(760));
      expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
      const thread = await client.call('threads.get', { threadId });
      expect(thread.messages.flatMap(m => m.parts).some(p => p.type === 'compaction' && p.background === true)).toBe(false);
    } finally { client.close(); }
  });

  test('per-type background switches cover real children and mochis, and a policy change cancels the old copy', async () => {
    const copies: TurnContext[] = [];
    let stops = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (!isCopy(ctx)) return echoDriver.startTurn({ ...ctx, context: use => ctx.context({ ...use, tokens: 860 }) });
      copies.push(ctx);
      const held = Promise.withResolvers<Awaited<ReturnType<typeof echoDriver.startTurn>['done']>>();
      return { done: held.promise, stop() { stops++; held.resolve({ status: 'stopped', sessionId: ctx.sessionId, usage: null }); } };
    } });
    const client = await h.connect();
    try {
      const parentId = await setUp(client);
      await client.call('settings.set', { autoCompact: null, backgroundCompaction: false });
      const { threadId: botId } = await makeAgent(h, client);
      const { accountId, model } = h.core.threads.require(parentId);
      await client.call('delegation.configure', { threadId: parentId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true,
        profiles: [{ id: 'worker', name: 'Worker', providerId: 'echo', accountId, model: model!, effort: null }] } });
      const child = await client.call('delegation.spawn', { threadId: parentId, profileId: 'worker', task: 'initialize', requestId: 'background-child' });
      await waitFor(() => h.core.threads.require(child.thread.id).status === 'idle' && h.core.threads.require(parentId).status === 'idle');
      const policy = { autoCompact: { tokens: 1000, moments: [] }, backgroundCompaction: true };
      await client.call('settings.set', { compactionByType: { subagent: policy, bot: { ...policy, backgroundCompaction: false } } });
      await turn(client, child.thread.id, 'x'.repeat(760));
      await turn(client, botId, 'x'.repeat(760));
      await Bun.sleep(100);
      expect(copies.map(ctx => ctx.thread.id)).toEqual([`${child.thread.id}~compact`]);
      // The copy is maintenance: it carries no native threshold or parent delivery callback.
      expect(copies[0]!.autoCompactTokens?.()).toBeNull();
      await client.call('settings.set', { compactionByType: { subagent: { ...policy, autoCompact: { tokens: 2000, moments: [] } }, bot: policy } });
      expect(stops).toBe(1);
      await turn(client, botId, 'x'.repeat(760));
      await waitFor(() => copies.length === 2);
      expect(copies[1]!.thread.id).toBe(`${botId}~compact`);
      await client.call('settings.set', { compactionByType: {} });
      expect(stops).toBe(2);
    } finally { restore(); client.close(); }
  });

  test('an idle moment compacts a copy out of sight instead of a compaction turn, with no token limit', async () => {
    const copies: string[] = [];
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (isCopy(ctx)) copies.push(ctx.prompt);
      return echoDriver.startTurn(ctx);
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
      await turn(client, threadId, 'short');
      const source = h.core.journal.getThread(threadId)!;
      const cut = h.core.journal.lastTurn(threadId)!.id;
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      const swapped = await client.call('threads.get', { threadId });
      expect(copies).toEqual(['[compact]']);
      expect(swapped.sessionId).toBe(`${source.sessionId}~${cut}`);
      // No compaction turn and no busy thread: only the divider marks it.
      expect(await compactions(client, threadId)).toEqual([]);
      expect(swapped.messages.flatMap(m => m.parts).filter(p => p.type === 'compaction')).toEqual([
        expect.objectContaining({ trigger: 'auto', background: true }),
      ]);
      // The compacted session's own turn never chains another copy.
      await Bun.sleep(150);
      expect(copies.length).toBe(1);
    } finally { restore(); client.close(); }
  });

  test.each(['nothing', 'a small reading before the cut'])('a copy whose agent named no size after the cut (%s) leaves the meter pending, and starts nothing until a reading comes', async (before) => {
    const copies: string[] = [];
    let copyBefore: number | null | undefined;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (!isCopy(ctx)) return echoDriver.startTurn(ctx);
      copies.push(ctx.prompt);
      // An agent that compacts and measures nothing: no size on the divider, no reading after it.
      // A reading before the cut measured the old context, however small it is.
      if (before !== 'nothing') ctx.context({ tokens: 1, window: ctx.thread.context?.window ?? null });
      // Like Codex at the end of an uncounted cut: pending, with the cumulative total it had billed.
      ctx.context({ tokens: 0, window: null, pending: true, billed: 4321 });
      const emit = Object.assign(Object.create(ctx.emit) as typeof ctx.emit, {
        part: (messageId: Parameters<typeof ctx.emit.part>[0], index: number, part: Parameters<typeof ctx.emit.part>[2]) =>
          ctx.emit.part(messageId, index, part.type === 'compaction' ? (copyBefore = part.preTokens, { ...part, postTokens: null }) : part),
      });
      return echoDriver.startTurn({ ...ctx, emit, context: () => undefined });
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
      await turn(client, threadId, 'short');
      const source = h.core.journal.getThread(threadId)!;
      const window = source.context?.window;
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) === (source.sessionGeneration ?? 0) + 1);
      const swapped = await client.call('threads.get', { threadId });
      expect(swapped.context).toMatchObject({ tokens: 0, window, pending: true });
      // The copy's count before its cut, which its agent may send again before measuring the compacted session.
      expect(typeof copyBefore).toBe('number');
      expect(swapped.context?.before).toBe(copyBefore!);
      // And the total its agent had billed, which tells a request billed since from that reading sent again.
      expect(swapped.context?.billed).toBe(4321);
      expect(swapped.messages.flatMap(m => m.parts).filter(p => p.type === 'compaction')).toEqual([
        expect.objectContaining({ trigger: 'auto', background: true, postTokens: null }),
      ]);
      // Nothing measured is nothing to compact: no second copy, no compaction turn.
      await Bun.sleep(150);
      expect(copies.length).toBe(1);
      expect(await compactions(client, threadId)).toEqual([]);
      // The next answer measures this session. By the time threads.get returns,
      // turn-end may already have swapped in another unmeasured copy.
      const reading = client.next('thread.updated', t => t.id === threadId &&
        t.sessionGeneration === swapped.sessionGeneration && (t.context?.tokens ?? 0) > 0);
      const [measured] = await Promise.all([reading, turn(client, threadId, 'next request')]);
      expect(measured.context?.pending).toBeUndefined();
    } finally { restore(); client.close(); }
  });

  test('an agent that compacts in the background by itself gets no copy, and the limit compacts as usual', async () => {
    let copies = 0;
    const restore = setDriver('echo', { ...echoDriver, capabilities: { ownBackgroundCompaction: () => true }, startTurn(ctx) {
      if (isCopy(ctx)) copies += 1;
      return echoDriver.startTurn({ ...ctx, step: undefined });
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      // A turn-end moment inside the band must not open a blocking compaction.
      await waitFor(() => !h.core.threads.autoCompact.planned(threadId));
      expect(await compactions(client, threadId)).toHaveLength(0);
      await turn(client, threadId, 'z'.repeat(950));
      await waitFor(() => h.core.journal.lastTurn(threadId)?.execution?.operation === 'compact' && h.core.journal.lastTurn(threadId)?.status === 'done');
      expect(copies).toBe(0);
    } finally { restore(); client.close(); }
  });

  test('an agent that compacts in the background by itself still gets a copy with no limit to start its own', async () => {
    let copies = 0;
    const restore = setDriver('echo', { ...echoDriver, capabilities: { ownBackgroundCompaction: () => true }, startTurn(ctx) {
      if (isCopy(ctx)) copies += 1;
      return echoDriver.startTurn(ctx);
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
      await turn(client, threadId, 'short');
      await waitFor(() => copies > 0 || h.core.journal.lastTurn(threadId)?.execution?.operation === 'compact');
      expect(copies).toBe(1);
      expect(await compactions(client, threadId)).toHaveLength(0);
    } finally { restore(); client.close(); }
  });

  test('a copy that no longer fits once the limit passed while it ran leaves the thread to compact anyway', async () => {
    const gate = Promise.withResolvers<void>();
    let copies = 0;
    const restore = setDriver('echo', { ...echoDriver, capabilities: {}, startTurn(ctx) {
      if (!isCopy(ctx)) return echoDriver.startTurn({ ...ctx, step: undefined });
      copies += 1;
      return { done: gate.promise.then(() => echoDriver.startTurn(ctx).done), stop: () => gate.resolve() };
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await turn(client, threadId, 'x'.repeat(760));
      const generation = h.core.journal.getThread(threadId)!.sessionGeneration ?? 0;
      await turn(client, threadId, 'z'.repeat(1300));
      expect(copies).toBe(1);
      // The limit's own moment passes first and finds the copy still running, so only its end can act.
      await new Promise(resolve => setTimeout(resolve, 150));
      const log = spyOn(h.core, 'log');
      gate.resolve();
      await waitFor(() => (h.core.journal.getThread(threadId)!.sessionGeneration ?? 0) > generation || h.core.journal.lastTurn(threadId)?.execution?.operation === 'compact');
      expect(log.mock.calls.some(([, message]) => message.includes('would not fit under the limit'))).toBe(true);
    } finally { gate.resolve(); restore(); client.close(); }
  });

  test('off, a thread near its limit starts no copy', async () => {
    let copies = 0;
    const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
      if (isCopy(ctx)) copies += 1;
      return echoDriver.startTurn(ctx);
    } });
    const client = await h.connect();
    try {
      const threadId = await setUp(client);
      await client.call('settings.set', { backgroundCompaction: false });
      await turn(client, threadId, 'x'.repeat(760));
      await new Promise(resolve => setTimeout(resolve, 150));
      expect(copies).toBe(0);
    } finally { restore(); client.close(); }
  });
});
