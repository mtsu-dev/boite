import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Database } from 'bun:sqlite';
import { afterAll, afterEach, expect, test } from 'bun:test';
import { COUNCIL_SYSTEM, DEFAULT_DELEGATION_CONFIG } from '@boite/contracts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { AUTO_CONTINUE } from '../src/threads/auto-continue.ts';
import { JOB_WAKE_TIMING } from '../src/threads/job-wakes.ts';
import { WAKE_TIMING } from '../src/threads/scheduled-wakes.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

/**
 * Deferred work, most of it opening a turn, met by a lock in its middle: another
 * connection takes the journal's write lock right before the n-th write of the
 * work, for every n. `write`: it lets go once that write failed, so what the
 * work writes next lands. `work`: it keeps the lock until the work is over.
 */
interface Midway { thread: string; mark: string; what: string | null; child: boolean; at: number; hold: 'write' | 'work'; seen: number; entered: boolean; over: boolean; lock: Database | null }
let midway: Midway | null = null;
let inside = false;
let journal: Database | null = null;

function free(): void {
  midway?.lock?.close();
  if (midway) midway.lock = null;
}

/** One write of the journal: the one the lock comes before really meets it, in SQLite. */
function write<T>(db: Database, run: () => T): T {
  // This thread also holds the lock: a write that waits for it never gets it. Set at each write, since a checkpoint
  // the core runs on this thread puts the wait back to a minute.
  if (inside && db === journal) db.exec('PRAGMA busy_timeout = 1');
  if (!inside || midway === null || db !== journal || db.inTransaction || (midway.seen += 1) !== midway.at) return run();
  midway.lock = new Database(db.filename);
  midway.lock.exec('BEGIN IMMEDIATE');
  try { return run(); } finally { if (midway.hold === 'write') free(); }
}

const WRITES = /^\s*(INSERT|UPDATE|DELETE|REPLACE)\b/i;
const watched = new WeakSet<object>();
const { query, prepare, transaction } = Database.prototype;
for (const [name, original] of [['query', query], ['prepare', prepare]] as const) {
  Object.assign(Database.prototype, { [name](this: Database, ...args: Parameters<typeof prepare>) {
    const statement = (original as typeof prepare).apply(this, args) as unknown as Record<'run' | 'get' | 'all', (...values: unknown[]) => unknown>;
    if (WRITES.test(args[0]) && !watched.has(statement)) {
      watched.add(statement);
      for (const call of ['run', 'get', 'all'] as const) {
        const own = statement[call];
        statement[call] = (...values) => write(this, () => own.apply(statement, values));
      }
    }
    return statement;
  } });
}
// Bun opens a transaction without either: its `BEGIN` is the write that meets the lock.
type Run = (...values: unknown[]) => unknown;
type Transaction = Run & Record<'deferred' | 'immediate' | 'exclusive', Run>;
Object.assign(Database.prototype, { transaction(this: Database, work: Run) {
  const { deferred, immediate, exclusive } = (transaction as unknown as (work: Run) => Transaction).call(this, work);
  const met = (run: Run): Run => (...values) => write(this, () => run(...values));
  // Each mode carries the others, as Bun's do: the journal takes `immediate` as its default.
  const modes = { deferred: (...values: unknown[]) => deferred(...values), immediate: met(immediate), exclusive: met(exclusive) };
  for (const run of Object.values(modes)) Object.assign(run, modes);
  return Object.assign(met(deferred), modes);
} });
afterAll(() => { Object.assign(Database.prototype, { query, prepare, transaction }); });

const timing = { job: { ...JOB_WAKE_TIMING }, wake: { ...WAKE_TIMING }, resume: { ...AUTO_CONTINUE } };
let harness: TestCore | undefined;
let restore = (): void => {};
afterEach(async () => {
  free();
  midway = null;
  inside = false;
  Object.assign(JOB_WAKE_TIMING, timing.job);
  Object.assign(WAKE_TIMING, timing.wake);
  Object.assign(AUTO_CONTINUE, timing.resume);
  await harness?.stop();
  harness = undefined;
  restore();
});

const MARK = /mark-(?:write|work)-\d+-/;

async function setup() {
  Object.assign(JOB_WAKE_TIMING, { settleMs: 5 });
  Object.assign(WAKE_TIMING, { graceMs: 5 });
  Object.assign(AUTO_CONTINUE, { delaysMs: [5, 5] });
  const h = harness = await startTestCore();
  const { core } = h;
  journal = core.journal.db;
  const launched: { thread: string; prompt: string }[] = [];
  const held = new Map<string, () => void>();
  /** The wake a thread's agent schedules in its next turn. */
  const schedules = new Map<string, string>();
  /** The threads whose next turn ends on an error. */
  const failing = new Set<string>();
  restore = setDriver('echo', { protocol: 'echo', startTurn(ctx) {
    const thread = ctx.thread.id;
    launched.push({ thread, prompt: ctx.prompt });
    const done = Promise.withResolvers<TurnResult>();
    const finish = (status: TurnResult['status'] = 'done') => {
      held.delete(thread);
      const id = ctx.emit.startMessage('assistant');
      const wake = schedules.get(thread);
      schedules.delete(thread);
      if (wake) ctx.emit.part(id, 0, { type: 'tool', toolId: `tool-${wake}`, name: 'ScheduleWakeup', input: { delaySeconds: 60, prompt: wake }, output: 'Next wakeup scheduled (in 0s).', status: 'done' } as Parameters<typeof ctx.emit.part>[2]);
      else ctx.emit.part(id, 0, { type: 'text', text: `answer ${MARK.exec(ctx.prompt)?.[0] ?? ''} Score: 8/10` });
      ctx.emit.complete(id, 'complete');
      done.resolve({ status, sessionId: `session:${thread}`, usage: null, ...(status === 'error' ? { error: 'API Error: 503 upstream connect error' } : {}) });
    };
    if (ctx.prompt.includes('[hold]') && !ctx.prompt.includes('Council cnl_')) held.set(thread, () => finish(failing.delete(thread) ? 'error' : 'done'));
    // A lock lasts one tick here: what an agent writes comes after it.
    else setTimeout(() => finish(ctx.prompt.includes('[fail]') || failing.delete(thread) ? 'error' : 'done'), 0);
    return { done: done.promise, stop() { finish('stopped'); } };
  } });

  // The window opens with the deferred work, or with the start of its turn when nothing defers it by name.
  const { unattended } = core.journal;
  const run = unattended.run.bind(unattended);
  unattended.run = (what, work) => run(what, () => {
    if (midway === null || midway.what !== what || midway.entered) return work();
    midway.entered = inside = true;
    try { work(); } finally { inside = false; midway.over = true; free(); }
  });
  const start = core.threads.startTurn.bind(core.threads);
  core.threads.startTurn = (threadId, ...rest) => {
    if (midway !== null && midway.what === null && !midway.entered
      && (midway.child ? threadId !== midway.thread && JSON.stringify(rest[0]).includes(midway.mark) : threadId === midway.thread)) {
      const now = midway;
      now.entered = inside = true;
      // Its caller goes on after it in the same tick.
      queueMicrotask(() => { inside = false; now.over = true; free(); });
    }
    return start(threadId, ...rest);
  };

  const client = await h.connect();
  const thread = async () => (await echoThread(h, client)).threadId;
  const idle = (threadId: string) => waitFor(() => !core.threads.isBusy(threadId));
  /** A turn that runs until the returned call. */
  const busy = async (threadId: string) => {
    core.threads.startTurn(threadId, '[hold]');
    await waitFor(() => held.has(threadId));
    return () => held.get(threadId)!();
  };
  const team = async (threadId: string) => {
    const { accountId, model } = core.threads.require(threadId);
    const profiles = [{ id: 'fast', name: 'Fast', providerId: 'echo', accountId, model: model!, effort: null }];
    await client.call('delegation.configure', { threadId, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true, profiles } });
  };
  return { h, core, client, launched, held, schedules, failing, thread, idle, busy, team };
}
type Setup = Awaited<ReturnType<typeof setup>>;

interface Scenario {
  /** The name its deferred work runs under; null: the window opens with the turn's start. */
  what: string | null;
  /** The start that opens the window is the marked one of a thread under this one. */
  child?: boolean;
  /** What the turn it launches on the marked thread says, besides the mark. */
  opens?: string;
  /** How many turns a council's two members take together. */
  asks?: number;
  /** What else holds at the end, on each marked thread. */
  leaves?(s: Setup, threadId: string): void;
  begin(s: Setup, threadId: string, mark: string): Promise<void>;
}

const SCENARIOS: Record<string, Scenario> = {
  'a scheduled wake': { what: 'scheduled wake', async begin(s, threadId, mark) {
    s.schedules.set(threadId, mark);
    s.core.threads.startTurn(threadId, 'pace yourself');
  } },
  'a job wake': { what: 'job wake', async begin(s, threadId, mark) {
    const finish = await s.busy(threadId);
    expect(s.core.jobWakes.take(threadId, 'j1', mark)).toEqual({ outcome: 'queued' });
    finish();
  } },
  'an answer held during a turn': { what: 'held answers', async begin(s, threadId, mark) {
    const finish = await s.busy(threadId);
    s.core.threads.deferred.deliverAnswer(threadId, mark);
    finish();
  } },
  'what an agent wrote by itself': { what: 'background wake', async begin(s, threadId, mark) {
    const finish = await s.busy(threadId);
    s.core.threads.deferred.wake(threadId, mark);
    finish();
  } },
  'a loop': { what: 'goals and loops', async begin(s, threadId, mark) {
    s.core.activity.set({ threadId, loop: { prompt: mark, intervalMs: 0, maxIterations: 1 } });
  }, leaves(s, threadId) {
    expect(s.core.activity.get(threadId).loop).toMatchObject({ status: 'complete', iterations: 1, error: null, history: [{ iteration: 1, status: 'done' }] });
  } },
  'a subagent result': { what: null, opens: 'Boite delegation messages', async begin(s, threadId, mark) {
    await s.team(threadId);
    await s.client.call('delegation.spawn', { threadId, profileId: 'fast', task: mark, requestId: mark });
  } },
  'a failed workflow step': { what: null, opens: 'Boite workflow step failed', async begin(s, threadId, mark) {
    await s.team(threadId);
    const steps = [{ id: 'first', profile: 'fast', task: '[fail]' }, { id: 'other', profile: 'fast', task: '[hold]' }];
    s.core.workflows.start({ threadId, plan: { name: mark, steps }, requestId: mark }, 'user');
  } },
  'a resume after an error': { what: 'thread resume', opens: 'Your previous turn ended on an error', async begin(s, threadId, mark) {
    s.failing.add(threadId);
    s.core.threads.startTurn(threadId, mark);
  } },
  'a council member asked for its answer': { what: null, child: true, opens: 'Score: 8/10', async begin(s, threadId, mark) {
    await s.client.call('council.start', { threadId, request: `Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
  } },
  'the answer of a council member': { what: 'council member', opens: 'Score: 8/10', async begin(s, threadId, mark) {
    await s.client.call('council.start', { threadId, request: `Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
  } },
  'a council member that fails': { what: 'council member', opens: 'Score: 8/10', async begin(s, threadId, mark) {
    const now = midway!;
    await s.client.call('council.start', { threadId, request: `[hold] Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
    await waitFor(() => s.held.size === 2);
    const [alpha, beta] = [...s.held.keys()].sort((a, b) => s.core.threads.require(a).model!.localeCompare(s.core.threads.require(b).model!)) as [string, string];
    s.failing.add(alpha);
    s.held.get(alpha)!();
    await waitFor(() => now.over);
    s.held.get(beta)!();
  }, leaves(s, threadId) {
    const lines = s.core.journal.db.query("SELECT text FROM debate_posts WHERE author = ? AND debate_id IN (SELECT id FROM debates WHERE json_extract(data, '$.parentThreadId') = ?)").all(COUNCIL_SYSTEM, threadId) as { text: string }[];
    expect(lines.map(line => /^(\w+) did not answer round 1/.exec(line.text)?.[1])).toEqual(['Alpha']);
  } },
  'a council member asked again after a restart': { what: 'restart', asks: 4, opens: 'Score: 8/10', async begin(s, threadId, mark) {
    const now = midway!;
    await s.client.call('council.start', { threadId, request: `[hold] Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
    await waitFor(() => s.held.size === 2);
    // The handoff cuts both members: each keeps the turn it was asked with.
    const handoff = Object.defineProperty(s.core.threads.handoff, 'active', { configurable: true, value: true });
    const members = [...s.held.keys()];
    for (const member of members) s.core.threads.stopTurn(member);
    for (const member of members) await s.idle(member);
    delete (handoff as { active?: boolean }).active;
    now.entered = inside = true;
    s.core.council.resumeAfterRestart();
    inside = false;
    now.over = true;
    free();
    await waitFor(() => s.held.size === 2);
    for (const finish of [...s.held.values()]) finish();
    // This core goes on, unlike one that restarts: the next restart finds no round of this one open.
    const status = s.core.journal.db.query("SELECT status FROM debates WHERE json_extract(data, '$.parentThreadId') = ?");
    await waitFor(() => (status.get(threadId) as { status: string }).status !== 'running');
  } },
  'the end of a council round': { what: 'council round', opens: 'Score: 8/10', async begin(s, threadId, mark) {
    const now = midway!;
    await s.client.call('council.start', { threadId, request: `[hold] Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
    // The round's first look finds its member at work and writes nothing: the window is for the look its answer brings.
    await waitFor(() => now.over && s.held.size === 2);
    Object.assign(now, { entered: false, over: false, seen: 0 });
    for (const finish of [...s.held.values()]) finish();
  } },
  'the answers of a council': { what: 'council answers', opens: 'Council cnl_', async begin(s, threadId, mark) {
    await s.client.call('council.start', { threadId, request: `Review ${mark}`, models: ['twin/alpha', 'twin/beta'] });
  } },
};

/** `begin` once per write of its deferred work, each on a thread of its own, the lock taken before that write; then time for whatever tries again on its own. */
async function sweep(s: Setup, { what, child = false, begin }: Scenario): Promise<{ thread: string; mark: string }[]> {
  const met: { thread: string; mark: string }[] = [];
  for (const hold of ['write', 'work'] as const) for (let at = 1; ; at += 1) {
    const mark = `mark-${hold}-${at}-`;
    const thread = await s.thread();
    const now: Midway = midway = { thread, mark, what, child, at, hold, seen: 0, entered: false, over: false, lock: null };
    await begin(s, thread, mark);
    await waitFor(() => now.over);
    midway = null;
    met.push({ thread, mark });
    // Every write of the work had its turn: this last run met no lock.
    if (now.seen < at) break;
  }
  await Bun.sleep(1_300);
  return met;
}

test.each(Object.keys(SCENARIOS))('%s met by a lock before any of its writes opens one turn', async name => {
  const scenario = SCENARIOS[name]!;
  const { opens = '', asks = 2 } = scenario;
  const s = await setup();
  if (name.includes('council')) {
    const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8')) as Record<string, unknown>;
    mkdirSync(join(s.h.dataDir, 'providers'), { recursive: true });
    writeFileSync(join(s.h.dataDir, 'providers', 'twin.json'), JSON.stringify({ ...shipped, id: 'twin', name: 'twin', shortName: 'twin', models: [{ id: 'alpha', name: 'Alpha' }, { id: 'beta', name: 'Beta' }] }));
    await s.client.call('providers.reload', {});
    s.core.accounts.ensureDefaults();
  }
  const met = await sweep(s, scenario);
  // The end of the thread's next turn tries again too.
  for (const { thread } of met) await s.idle(thread);
  for (const { thread } of met) s.core.threads.startTurn(thread, 'and now?');
  await Bun.sleep(1_300);
  for (const { thread } of met) await s.idle(thread);
  const launches = met.map(({ thread, mark }) => {
    const marked = s.launched.filter(turn => turn.prompt.includes(mark));
    // A council's two members are asked once each, or again after a restart.
    return [mark, marked.filter(turn => turn.thread === thread && turn.prompt.includes(opens)).length, name.includes('council') ? marked.filter(turn => turn.thread !== thread).length : asks];
  });
  // One write met by the lock and one run without it, in both modes, at least.
  expect(met.length).toBeGreaterThanOrEqual(4);
  expect(launches).toEqual(met.map(({ mark }) => [mark, 1, asks]));
  for (const { thread } of met) scenario.leaves?.(s, thread);
}, 60_000);

test('an agent\'s Done met by a lock before any of its writes puts the thread in Done, and says so once', async () => {
  const s = await setup();
  const met = await sweep(s, { what: 'agent Done', async begin(_, threadId) {
    const finish = await s.busy(threadId);
    expect(s.core.threads.agentDone.request(threadId, true)).toEqual({ threadId, when: 'turn-end' });
    finish();
  } });
  const ends = met.map(({ thread, mark }) => [mark, s.core.journal.getThread(thread)?.archived, s.core.journal.listMessages(thread)
    .filter(message => message.role === 'system').map(message => (message.parts[0] as { text?: string }).text)]);
  expect(met.length).toBeGreaterThanOrEqual(4);
  expect(ends).toEqual(met.map(({ mark }) => [mark, true, ['Put in Done by its agent.']]));
}, 60_000);

// Stop, a restart or a failed wake pauses the thread, and his answer ends that pause: both are the same commit.
test('an answer the running turn takes, met by a lock before any of its writes, is recorded once and ends the pause', async () => {
  const s = await setup();
  const { coordination, threads, journal } = s.core;
  const said: [string, number, boolean][] = [];
  for (const hold of ['write', 'work'] as const) for (let at = 1; ; at += 1) {
    const mark = `mark-${hold}-${at}-`;
    const thread = await s.thread();
    const finish = await s.busy(thread);
    coordination.pause(thread);
    expect(coordination.config(thread).paused).toBe(true);
    threads.deferred.deliverAnswer(thread, mark);
    const now: Midway = midway = { thread, mark, what: null, child: false, at, hold, seen: 0, entered: true, over: false, lock: null };
    inside = true;
    try { threads.deferred.takeForRunningTurn(thread); } catch (error) { expect(String(error)).toContain('locked'); }
    inside = false;
    free();
    midway = null;
    // The agent's next tool asks again.
    threads.deferred.takeForRunningTurn(thread);
    finish();
    await s.idle(thread);
    const recorded = journal.listMessages(thread).filter(message => message.role === 'user' && JSON.stringify(message.parts).includes(mark));
    said.push([mark, recorded.length, coordination.config(thread).paused]);
    if (now.seen < at) break;
  }
  expect(said.length).toBeGreaterThanOrEqual(4);
  expect(said).toEqual(said.map(([mark]) => [mark, 1, false]));
}, 60_000);
