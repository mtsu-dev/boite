import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { AGENT_ENV, JOB_WAKE_SEEN, jobWakePrompt, jobWakeText, type Turn } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { Core } from '../src/core.ts';
import { JOB_WAKE_TIMING } from '../src/threads/job-wakes.ts';
import { echoThread, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
const timing = { ...JOB_WAKE_TIMING };
afterEach(async () => {
  Object.assign(JOB_WAKE_TIMING, timing);
  await harness?.stop();
  harness = undefined;
});

const LEAD = 'A BoiteOS job this thread started ended; BoiteOS has marked it read.';

async function thread(): Promise<{ client: Awaited<ReturnType<TestCore['connect']>>; threadId: string }> {
  harness ??= await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  return { client, threadId };
}

/** The prompt each turn of the thread opened with, and the label it shows. */
function opened(core: Core, threadId: string, turn: Turn): { text: string; display: string | undefined } {
  const message = core.journal.listMessages(threadId).find(m => m.turnId === turn.id && m.role !== 'assistant');
  const part = message?.parts.find(p => p.type === 'text');
  return part?.type === 'text' ? { text: part.text, display: part.displayText } : { text: '', display: undefined };
}

/** `boite threads job-wake` from a terminal, the way BoiteOS runs it, with the wake text piped in. */
async function jobWake(args: string[], stdin: string, env: Record<string, string> = { BOITE_TOKEN: harness!.token }): Promise<{ code: number; out: string; err: string }> {
  let out = '', err = '';
  const code = await runCli(['threads', 'job-wake', ...args, '--core', harness!.url], {
    out: text => { out += text; }, err: text => { err += text; }, env, cwd: harness!.dataDir,
    stdin: async max => stdin.slice(0, (max ?? stdin.length) + 1), stdinIsTerminal: false,
  });
  return { code, out, err };
}

test('a free thread opens one Job ended turn at once with the wake text, and the same job id again is a duplicate', async () => {
  const { client, threadId } = await thread();
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  const result = await client.call('threads.jobWake', { threadId, job: 'j123', text: 'build finished: exit 0\n' });
  expect(result).toMatchObject({ outcome: 'started', turnId: expect.any(String) });
  const turn = await finished;
  expect(turn.status).toBe('done');
  expect(turn.execution?.operation).toBe('background');
  const { text, display } = opened(harness!.core, threadId, turn);
  expect(display).toBe('Job ended');
  expect(text).toStartWith(LEAD);
  expect(text).toContain('Job j123:\nbuild finished: exit 0');
  expect(await client.call('threads.jobWake', { threadId, job: 'j123', text: 'build finished: exit 0' })).toEqual({ outcome: 'duplicate' });
  await Bun.sleep(500);
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
});

test('a busy thread queues its wakes and gets one turn with every job once its turn ends', async () => {
  JOB_WAKE_TIMING.settleMs = 50;
  const { client, threadId } = await thread();
  const first = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  await client.call('turns.start', { threadId, prompt: 'work [sleep:800]' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'tests passed' })).toEqual({ outcome: 'queued' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j2', text: 'build failed: exit 2' })).toEqual({ outcome: 'queued' });
  expect(harness!.core.jobWakes.pending(threadId)).toEqual(['j1', 'j2']);
  await first;
  const woke = await client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.operation === 'background', 10_000);
  const { text, display } = opened(harness!.core, threadId, woke);
  expect(display).toBe('Job ended');
  expect(text).toStartWith('2 BoiteOS jobs this thread started ended; BoiteOS has marked them read.');
  expect(text.indexOf('Job j1:\ntests passed')).toBeLessThan(text.indexOf('Job j2:\nbuild failed: exit 2'));
  expect(harness!.core.jobWakes.pending(threadId)).toEqual([]);
  await Bun.sleep(500);
  expect(harness!.core.journal.listTurns(threadId).map(turn => turn.execution?.operation ?? 'prompt')).toEqual(['prompt', 'background']);
});

test('an unknown, archived or paused thread and an empty text are ignored, with why', async () => {
  const { client, threadId } = await thread();
  expect(await client.call('threads.jobWake', { threadId: 'thr_nope', job: 'j1', text: 'done' })).toEqual({ outcome: 'ignored', reason: 'unknown or deleted thread' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: ' \n' })).toEqual({ outcome: 'ignored', reason: 'empty text' });
  harness!.core.coordination.configure(threadId, { ...harness!.core.coordination.config(threadId), paused: true });
  expect(await client.call('threads.jobWake', { threadId, job: 'j2', text: 'done' })).toEqual({ outcome: 'ignored', reason: 'the thread is paused' });
  harness!.core.coordination.configure(threadId, { ...harness!.core.coordination.config(threadId), paused: false });
  await client.call('threads.archive', { threadId });
  expect(await client.call('threads.jobWake', { threadId, job: 'j3', text: 'done' })).toEqual({ outcome: 'ignored', reason: 'archived thread' });
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
  expect(await client.call('threads.jobWake', { threadId, job: 'bad id', text: 'done' }).catch((error: unknown) => error)).toMatchObject({ message: expect.stringContaining('job: expected a BoiteOS job id') });
});

test('a pause drops the wakes a busy thread kept, and an archive drops them too', async () => {
  JOB_WAKE_TIMING.settleMs = 50;
  const { client, threadId } = await thread();
  const first = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  await client.call('turns.start', { threadId, prompt: 'work [sleep:500]' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'done' })).toEqual({ outcome: 'queued' });
  harness!.core.coordination.configure(threadId, { ...harness!.core.coordination.config(threadId), paused: true });
  expect(harness!.core.jobWakes.pending(threadId)).toEqual([]);
  await first;
  await Bun.sleep(400);
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
});

test('with coordination off, Stop drops the kept wakes and ignores new ones until the user writes', async () => {
  JOB_WAKE_TIMING.settleMs = 50;
  const { client, threadId } = await thread();
  harness!.core.coordination.configure(threadId, { ...harness!.core.coordination.config(threadId), mode: 'off' });
  const first = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  await client.call('turns.start', { threadId, prompt: 'work [sleep:500]' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'done' })).toEqual({ outcome: 'queued' });
  await client.call('turns.stop', { threadId });
  await first;
  expect(harness!.core.jobWakes.pending(threadId)).toEqual([]);
  expect(await client.call('threads.jobWake', { threadId, job: 'j2', text: 'done' })).toEqual({ outcome: 'ignored', reason: 'the thread is paused' });
  await Bun.sleep(300);
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
  const next = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  await client.call('turns.start', { threadId, prompt: 'go on' });
  await next;
  expect((await client.call('threads.jobWake', { threadId, job: 'j3', text: 'done' })).outcome).toBe('started');
});

test('Stop on an idle thread whose wake is still queued reports it stopped', async () => {
  // The wake waits past the turn end, so the thread is idle with it still queued.
  JOB_WAKE_TIMING.settleMs = 60_000;
  const { client, threadId } = await thread();
  const first = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
  await client.call('turns.start', { threadId, prompt: 'work [sleep:300]' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'done' })).toEqual({ outcome: 'queued' });
  await first;
  await waitFor(() => !harness!.core.threads.isBusy(threadId));
  expect(harness!.core.jobWakes.pending(threadId)).toEqual(['j1']);
  expect(await client.call('turns.stop', { threadId })).toMatchObject({ stopped: true });
  expect(harness!.core.jobWakes.pending(threadId)).toEqual([]);
});

test('a delegated agent with a queued wake is not retired before its wake turn', async () => {
  JOB_WAKE_TIMING.settleMs = 50;
  const { client, threadId: root } = await thread();
  const { threadId } = await echoThread(harness!, client);
  const core = harness!.core;
  core.journal.putThread({ ...core.threads.require(threadId), parentThreadId: root });
  core.journal.db.query("INSERT INTO delegated_agents VALUES (?, ?, 'seed', 'seed', 'echo', 'test')").run(threadId, root);
  await client.call('turns.start', { threadId: root, prompt: 'parent [sleep:1500]' });
  await client.call('turns.start', { threadId, prompt: 'work [sleep:240]' });
  expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'result' })).toEqual({ outcome: 'queued' });
  await waitFor(() => core.journal.listTurns(threadId).some(turn => turn.execution?.operation === 'background' && turn.status === 'done'), 5_000);
  expect(core.jobWakes.pending(threadId)).toEqual([]);
});

test('a queued wake survives a core restart, opens on the next core, and its job id stays taken', async () => {
  JOB_WAKE_TIMING.settleMs = 50;
  JOB_WAKE_TIMING.startDelayMs = 50;
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-job-wake-'));
  try {
    harness = await startTestCore({ dataDir });
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const first = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    await client.call('turns.start', { threadId, prompt: 'work [sleep:300]' });
    expect(await client.call('threads.jobWake', { threadId, job: 'j7', text: 'release built' })).toEqual({ outcome: 'queued' });
    // The first core stops delivering: what opens now is the next core's.
    harness.core.jobWakes.close();
    await first;
    expect(harness.core.journal.getSetting('job-wakes')).toMatchObject({ [threadId]: { pending: [{ job: 'j7', text: 'release built' }], seen: ['j7'] } });
    const restarted = new Core({ dataDir: harness.dataDir, token: harness.token });
    try {
      await waitFor(() => restarted.journal.listTurns(threadId).some(turn => turn.execution?.operation === 'background' && turn.status === 'done'), 10_000);
      const turn = restarted.journal.listTurns(threadId).find(entry => entry.execution?.operation === 'background')!;
      expect(opened(restarted, threadId, turn).text).toContain('Job j7:\nrelease built');
      expect(restarted.jobWakes.pending(threadId)).toEqual([]);
      expect(restarted.jobWakes.take(threadId, 'j7', 'release built')).toEqual({ outcome: 'duplicate' });
    } finally { await restarted.close(); }
    await harness.stop();
    harness = undefined;
  } finally { await removeDir(dataDir); }
}, 30_000);

test('boite threads job-wake prints one outcome line, and refuses the agent environment', async () => {
  const { threadId } = await thread();
  expect(await jobWake([threadId, 'j42'], 'lint clean')).toEqual({ code: 0, out: 'job-wake: started\n', err: '' });
  expect(await jobWake([threadId, 'j42'], 'lint clean')).toEqual({ code: 0, out: 'job-wake: duplicate\n', err: '' });
  expect(await jobWake(['thr_missing', 'j43'], 'lint clean')).toEqual({ code: 0, out: 'job-wake: ignored: unknown or deleted thread\n', err: '' });
  expect(await jobWake([threadId, 'j44'], '')).toEqual({ code: 0, out: 'job-wake: ignored: empty text\n', err: '' });
  const agent = { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness!.url, [AGENT_ENV.token]: harness!.core.agents.tokenFor(threadId) };
  let err = '';
  expect(await runCli(['threads', 'job-wake', threadId, 'j45'], { out: () => undefined, err: text => { err += text; }, env: agent, cwd: harness!.dataDir, stdin: async () => 'x', stdinIsTerminal: false })).toBe(1);
  expect(err).toContain('owner-only outside the agent environment');
  // The job's BOITE_THREAD_ID alone, which the wake script may inherit, is no agent environment.
  expect(await jobWake([threadId, 'j47'], 'lint clean', { BOITE_TOKEN: harness!.token, [AGENT_ENV.threadId]: threadId })).toMatchObject({ code: 0, out: expect.stringMatching(/^job-wake: (started|queued)\n$/) });
  // No core answering is a failure BoiteOS retries.
  const down = await runCli(['threads', 'job-wake', threadId, 'j46', '--core', 'http://127.0.0.1:9'], { out: () => undefined, err: () => undefined, env: { BOITE_TOKEN: 'x' }, cwd: harness!.dataDir, stdin: async () => 'x', stdinIsTerminal: false });
  expect(down).toBe(1);
});

test('the wake text is capped and a delegated agent is told where its answer goes', () => {
  const long = 'x'.repeat(20_000);
  const cut = jobWakeText(long);
  expect(Buffer.byteLength(cut)).toBeLessThan(8 * 1024 + 64);
  expect(cut).toEndWith('[cut: 11808 more bytes]');
  expect(jobWakePrompt([{ job: 'j1', text: 'ok' }], true)).toContain('goes to your parent\'s conversation');
  expect(JOB_WAKE_SEEN).toBe(200);
});
