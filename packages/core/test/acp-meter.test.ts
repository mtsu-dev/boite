// The context meter and the cost of an ACP thread, across turns, compactions and account switches.
// Apart from acp.test.ts so neither file nears the runner's five-minute file deadline (docs/internals/ci.md).
import { writeFileSync } from 'node:fs';
import { afterEach, describe, expect, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { recordReadings, startTurn, waitFor } from './harness.ts';
import { acpThread, closeAcpCore, fakeLog, harness, logFile, startCore, startThread, runTurn } from './acp-fixture.ts';

afterEach(closeAcpCore);

describe('acp driver', () => {
  test('a compaction empties the context meter at once and the next reading fills it before the turn ends', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    const { finished } = await startTurn(client, threadId, '[compact-usage]', 20000);

    await waitFor(() => fakeLog().includes('compacted'));
    // The pre-compaction reading (150 of 200) no longer describes what the agent holds.
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });

    writeFileSync(`${logFile}.measure`, 'ready');
    await waitFor(() => fakeLog().includes('measured'));
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending !== true);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 40, window: 200 });

    await waitFor(() => fakeLog().includes('repatched'));
    writeFileSync(`${logFile}.end`, 'ready');
    expect((await finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 40, window: 200 });
    // The pre-compaction 150 never reaches the meter, and the compaction's later patch does not empty it again.
    expect(readings).toEqual(['pending', 40]);
  });

  test.each(['late-usage', 'idle-compact'])('between turns, a compaction and the reading after it move the meter (%s)', async (directive) => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const prompt = directive === 'late-usage' ? '[compact-quiet] [late-usage]' : '[usage] [idle-compact]';
    expect((await (await startTurn(client, threadId, prompt, 20000)).finished).status).toBe('done');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    if (directive === 'late-usage') expect(context()).toMatchObject({ tokens: 0, window: 200, pending: true });
    else expect(context()?.pending).toBeUndefined();
    writeFileSync(`${logFile}.later`, 'ready');
    if (directive === 'idle-compact') {
      await waitFor(() => fakeLog().includes('idle-compacted'));
      await waitFor(() => context()?.pending === true);
      expect(context()).toMatchObject({ tokens: 0, window: 200 });
      writeFileSync(`${logFile}.later-measure`, 'ready');
    }
    await waitFor(() => fakeLog().includes('late-measured'));
    await waitFor(() => context()?.pending !== true);
    expect(context()).toMatchObject({ tokens: 70, window: 200 });
  });

  test('a compaction between turns still moves the meter after a permission mode change', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[usage] [idle-compact]', 20000)).finished).status).toBe('done');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    expect(context()?.pending).toBeUndefined();
    // Same agent, same conversation: the mode is no reason to drop what it reports.
    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('idle-compacted'));
    await waitFor(() => context()?.pending === true);
    expect(context()).toMatchObject({ tokens: 0, window: 200 });
  });

  test('a model change while the meter is pending keeps no window of the old model on a warm session', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    // The agent compacts between turns: the session keeps that window for the next turn's first reading.
    await runTurn(client, threadId, '[usage] [idle-compact]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: null });
    await runTurn(client, threadId, '[usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: null });
  });

  test('a session taken back on its account under another model keeps no window of the model it was measured on', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    await runTurn(client, threadId, '[usage] [idle-compact]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    const back = await client.call('threads.update', { threadId, accountId, model: 'fake-smart', requireSavedSession: true });
    expect(back.sessionId).not.toBeNull();
    expect(back.context).toMatchObject({ pending: true, window: null });
    await runTurn(client, threadId, '[usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: null });
  });

  test('a turn that settles after its account was left keeps the model its window was measured on for the switch back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[compact-quiet] [child-usage]', 20000);
    // The agent logs before the core has read what it sent: wait for the meter itself.
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending === true);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    const back = await client.call('threads.update', { threadId, accountId, model: 'fake-smart', requireSavedSession: true });
    expect(back.context).toMatchObject({ pending: true, window: null });
  });

  test('a turn of a session the thread left and came back from fresh does not fill the new session\'s meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '[child-usage] [usage]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    expect((await client.call('threads.update', { threadId, accountId })).context).toBeNull();
    writeFileSync(`${logFile}.held`, 'ready');
    await finished;
    expect(harness!.core.journal.getThread(threadId)?.context).toBeNull();
  });

  test('a turn whose thread left its account and took the same session back still moves the meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[usage] [child-usage] [compact-quiet]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId, sessionId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    expect(await client.call('threads.update', { threadId, accountId, requireSavedSession: true })).toMatchObject({ sessionId });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });
  });

  test('a compaction a turn ends while the thread is on another account shows once the thread takes that session back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    const { finished } = await startTurn(client, threadId, '[usage] [child-usage] [compact-quiet]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    const { accountId, sessionId } = harness!.core.threads.require(threadId);
    harness!.core.journal.putAccount({ ...harness!.core.accounts.require(accountId), id: 'second-account', label: 'Second' });
    await client.call('threads.update', { threadId, accountId: 'second-account' });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toBeNull();
    const back = await client.call('threads.update', { threadId, accountId, requireSavedSession: true });
    expect(back).toMatchObject({ sessionId, context: { tokens: 0, window: 200, pending: true } });
  });

  test('a subagent session\'s reading does not fill the thread\'s pending meter', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[compact-quiet]', 20000)).finished).status).toBe('done');
    const { finished } = await startTurn(client, threadId, '[child-usage]', 20000);
    await waitFor(() => fakeLog().includes('child-measured'));
    await Bun.sleep(50);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
  });

  test('a compaction left pending by one turn takes the next turn\'s first reading at once', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    expect((await (await startTurn(client, threadId, '[compact-quiet]', 20000)).finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, window: 200, pending: true });
    const { finished } = await startTurn(client, threadId, '[usage-held]', 20000);
    await waitFor(() => fakeLog().includes('measured-held'));
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.pending !== true);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 200 });
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
  });

  test('a compaction ending while the next turn is prepared lets that turn\'s first reading fill the meter at once', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[mode-switch yolo] [usage]');
    expect(harness!.core.journal.getThread(threadId)?.context?.pending).toBeUndefined();
    // The next turn puts the mode back first; the agent compacts before it answers.
    writeFileSync(`${logFile}.compact-on-mode`, 'ready');
    const { finished } = await startTurn(client, threadId, '[usage-held]', 20000);
    await waitFor(() => fakeLog().includes('measured-held'));
    expect(fakeLog()).toContain('mode-compacted');
    await waitFor(() => harness!.core.journal.getThread(threadId)?.context?.tokens === 60);
    expect(harness!.core.journal.lastTurn(threadId)?.status).toBe('running');
    writeFileSync(`${logFile}.held`, 'ready');
    expect((await finished).status).toBe('done');
  });

  test('a window read while a pending turn is prepared is the one its first reading without a size keeps', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[mode-switch yolo] [compact-quiet]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ pending: true, window: 200 });
    writeFileSync(`${logFile}.window-on-mode`, 'ready');
    writeFileSync(`${logFile}.compact-on-mode`, 'ready');
    await runTurn(client, threadId, '[usage-nosize]');
    expect(fakeLog()).toContain('mode-compacted');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 400 });
  });

  test('readings that name no window keep the last window the agent named', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ window: 200 });
    await runTurn(client, threadId, '[usage-nosize] [usage-nosize]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 60, window: 200 });
  });

  test('a compaction just after a failed prompt is not undone when that turn settles', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[fail-compact]', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog()).toContain('raced');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 200, pending: true });
  });

  test('a reading between turns on a new window is the window a later compaction keeps', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage] [idle-window]');
    const context = () => harness!.core.journal.getThread(threadId)?.context;
    expect(context()).toMatchObject({ window: 200 });
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('window-noted'));
    writeFileSync(`${logFile}.later-compact`, 'ready');
    await waitFor(() => fakeLog().includes('window-compacted'));
    await waitFor(() => context()?.pending === true);
    expect(context()).toMatchObject({ tokens: 0, window: 400 });
  });

  test('a window read between turns is the one a compaction keeps before the next turn reads', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, '[usage] [idle-window]');
    writeFileSync(`${logFile}.later`, 'ready');
    await waitFor(() => fakeLog().includes('window-noted'));
    await runTurn(client, threadId, '[compact-first]');
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, window: 400, pending: true });
  });

  test("the session's running cost is split into what each turn added", async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const costs: number[] = [];
    for (const prompt of ['[usage]first', '[usage]second']) {
      const { finished } = await startTurn(client, threadId, prompt, 20000);
      const done = await finished;
      expect(done.status).toBe('done');
      costs.push(done.usage?.costUsdEquivalent ?? Number.NaN);
    }
    // The agent reported 0.0042, then 0.0084 for the whole session.
    expect(costs[0]).toBeCloseTo(0.0042, 10);
    expect(costs[1]).toBeCloseTo(0.0042, 10);
  });

  /** Each prompt as one turn on its own process; the costs the turns recorded, in order. */
  async function coldCosts(client: CoreClient, threadId: string, prompts: string[]): Promise<number[]> {
    const costs: number[] = [];
    for (const prompt of prompts) {
      const { finished } = await startTurn(client, threadId, prompt, 20000);
      const done = await finished;
      expect(done.error).toBeNull();
      costs.push(done.usage?.costUsdEquivalent ?? Number.NaN);
    }
    return costs;
  }

  test('a cold turn that loads the session is charged what it added to the restored total', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    const costs = await coldCosts(client, threadId, ['[usage]one', '[usage]two', '[usage]three']);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('loaded:'))).toHaveLength(2);
    // The agent reported 0.0042, 0.0084 and 0.0126 for the whole session.
    for (const cost of costs) expect(cost).toBeCloseTo(0.0042, 10);
  });

  test('an agent that counts a loaded session from zero is charged each cold total whole once it shows it', async () => {
    const client = await startCore({ warmProcessMinutes: 0 });
    process.env['ACP_FAKE_COST_PER_PROCESS'] = '1';
    const threadId = await acpThread(client);
    // Each process reports only its own turn: 0.0084, then 0.0042, below the
    // 0.0084 already charged, then 0.0168, above the 0.0126 charged by then.
    const costs = await coldCosts(client, threadId, [
      '[usage][usage]one',
      '[usage]two',
      '[usage][usage][usage][usage]three',
    ]);
    expect(costs[0]).toBeCloseTo(0.0084, 10);
    expect(costs[1]).toBeCloseTo(0.0042, 10);
    expect(costs[2]).toBeCloseTo(0.0168, 10);
  });
});
