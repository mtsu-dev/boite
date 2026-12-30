import { readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, test } from 'bun:test';
import type { ImageAttachment } from '@boite/contracts';
import { setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { LIVE_SETTINGS_TIMEOUT_MS } from '../src/drivers/types.ts';
import { startTurn, waitFor } from './harness.ts';
import { harness, startCore, fakeLog, argvLines, countLines, piAccount, startThread, piSessionFile, runTurn, closePiCore } from './pi-fixture.ts';

afterEach(closePiCore);

// The effort a starting pi and its first prompt take: cleared, refused or changed while it starts.
describe('pi driver', () => {
  test('a warm process takes a new effort and a new model over RPC instead of restarting', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const created = await client.call('threads.create', {
      projectId,
      providerId: 'pi-fake',
      accountId,
      title: 'switching',
      model: 'fake-a/smart',
      effort: 'low',
    });
    const threadId = created.id;
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, '[read-effort]');
    // The title's one-shot pi writes the same log: it ends first, so the warm process's commands read in order.
    await waitFor(() => harness!.core.threads.require(threadId).titleSource === 'agent');
    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'second');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    await runTurn(client, threadId, 'third');
    const turnProcesses = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(turnProcesses).toHaveLength(1);
    expect(turnProcesses[0]).toContain('model=fake-a/smart provider=fake-a thinking=');
    expect(fakeLog()).toContain('prompt effort low');
    expect(fakeLog()).toContain('level high\n');
    expect(fakeLog()).toContain('model fake-a quick\nget_state\nset_thinking_level\nlevel high\n');
    // pi's listing names the pair of a text two pairs spell: `base` on `fake-a/team`, as at a cold start.
    await client.call('threads.update', { threadId, model: 'fake-a/team/base', effort: 'high' });
    await runTurn(client, threadId, 'fourth');
    expect(argvLines().filter((line) => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog()).toContain('model fake-a/team base\n');
    // A refresh that puts another pair behind the same id (`fake-a/team` gone, so `team/base` on `fake-a`) moves the
    // warm process to the pair image admission now checks.
    process.env['PI_FAKE_NO_TEAM'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, 'fifth');
    expect(argvLines().filter((line) => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog()).toContain('model fake-a team/base\n');
  });

  test.each([
    { source: 'account', settings: {defaultThinkingLevel: 'low'}, native: 'low' },
    { source: 'model', settings: {defaultThinkingLevel: 'low', modelThinkingLevels: {'fake-a/smart': 'minimal'}}, native: 'minimal' },
  ])('Pi restores the $source default before the first prompt when explicit effort is cleared at startup', async ({settings, native}) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify(settings);
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    expect(fakeLog()).not.toContain('prompt effort');
    await client.call('threads.update', { threadId, effort: null });
    expect(await finished).toMatchObject({ status: 'done' });
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${native}`]);
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${native}`, `prompt effort ${native}`]);
  }, 15_000);

  test('a reopened Pi uses the model default after Boite clears a persisted RPC effort', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '250';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low","modelThinkingLevels":{"fake-a/smart":"minimal"}}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, '[read-effort]');
    const transcript = piSessionFile(threadId);
    const original = readFileSync(transcript, 'utf8');
    expect(original).toContain('"thinkingLevel":"high"');
    expect(fakeLog()).toContain('level high\n');
    const reads = countLines('state asked');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => countLines('state asked') > reads);
    await client.call('threads.update', { threadId, effort: null });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await runTurn(client, threadId, '[read-effort]');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId;
    expect(argvLines().filter(line => line.startsWith(`argv sessionId=${sessionId} `))).toHaveLength(3);
    expect(piSessionFile(threadId)).toBe(transcript);
    expect(readFileSync(transcript, 'utf8').startsWith(original)).toBe(true);
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort minimal', 'prompt effort minimal']);
  }, 15_000);

  test.each([true, false])('Pi fails a refused startup effort only when it is still selected (cleared %s)', async cleared => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low"}';
    process.env['PI_FAKE_REFUSE_EFFORT'] = 'high';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    if (cleared) {
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort low', 'prompt effort low']);
      expect(fakeLog()).not.toContain('refused effort');
    } else {
      expect(await finished).toMatchObject({ status: 'error', error: 'synthetic high effort refusal' });
      expect(fakeLog()).toContain('refused effort high');
      expect(fakeLog()).not.toContain('prompt effort');
    }
  }, 15_000);

  test.each(['ready', 'slow', 'stopped', 'failed'] as const)('Pi handles effort updates during cold startup (%s)', async outcome => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = outcome === 'slow' ? '3800' : '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    const refusal = join(harness!.dataDir, 'refuse-state');
    process.env['PI_FAKE_REFUSE_STATE'] = refusal;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[read-effort]' });
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    expect(fakeLog()).not.toContain('prompt effort');

    if (outcome !== 'slow') await client.call('threads.update', { threadId, effort: 'high' });
    await client.call('threads.update', { threadId, effort: 'low' });
    if (outcome === 'stopped') await client.call('turns.stop', { threadId });
    if (outcome === 'failed') writeFileSync(refusal, '');
    const result = await finished;
    const writes = fakeLog().match(/^(?:level|prompt effort) .*$/gm) ?? [];
    const opens = outcome === 'ready' || outcome === 'slow';
    if (opens) {
      expect(result.status).toBe('done');
      expect(writes).toEqual(['level low', 'prompt effort low']);
    } else {
      if (outcome === 'stopped') expect(result.status).toBe('stopped');
      else expect(result).toMatchObject({ status: 'error', error: 'synthetic get_state refusal' });
      expect(writes).toEqual([]);
    }
    expect(harness!.core.journal.getTurn(turn.id)?.execution?.effort).toBe(opens ? 'low' : null);
  }, 15_000);

  test('the first prompt takes a live effort queued during long warm preparation', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '3800';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick' });
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
    await client.call('threads.update', { threadId, effort: 'low' });

    expect(await finished).toMatchObject({ status: 'done' });
    expect(fakeLog().match(/^(?:level|prompt effort) .*$/gm)).toEqual(['level low', 'prompt effort low']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  }, 20_000);

  test('a Pi turn joining a prepared launch after model alignment started takes the live effort', async () => {
    process.env['PI_FAKE_CASE'] = 'reasoning';
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      process.env['PI_FAKE_SLOW_STATE'] = '800';
      const { id: threadId } = await client.call('threads.create', { projectId, accountId, providerId: 'pi-fake', title: 'Prepared', model: 'fake-b/plain' });
      await client.call('threads.focus', { threadId, protectedThreadIds: [threadId] });
      await waitFor(() => fakeLog().includes('model fake-b plain\nget_state\nstate asked'));
      expect(countLines('prompt')).toBe(0);

      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      await client.call('threads.update', { threadId, effort: 'low' });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(fakeLog()).toContain('prompt on fake-b/plain low');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  test.each(['coalesced', 'responded', 'unanswered', 'stopped'] as const)('the first prompt on a warm model waits for the latest live effort (%s)', async outcome => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    if (outcome === 'responded') process.env['PI_FAKE_SLOW_EFFORT'] = '500';
    const silent = join(tmpdir(), `pi-prompt-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    if (outcome === 'unanswered') setPiStopDeadlineForTests(400);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
      await runTurn(client, threadId, 'Warm up');
      await client.call('threads.update', { threadId, model: 'fake-a/quick' });
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
      await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
      if (outcome === 'unanswered') writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: 'high' });
      if (outcome === 'responded') await waitFor(() => fakeLog().includes('level high'));
      if (outcome === 'unanswered') {
        await waitFor(() => fakeLog().includes('unanswered effort high'));
        rmSync(silent);
      }
      await client.call('threads.update', { threadId, effort: 'low' });
      if (outcome !== 'stopped') await waitFor(() => fakeLog().includes('waiting for abort'));
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped' });
      const writes = fakeLog().match(/^(?:unanswered effort|level|prompt effort) .*$/gm) ?? [];
      if (outcome === 'stopped') expect(writes).toEqual([]);
      else if (outcome === 'coalesced') expect(writes).toEqual(['level low', 'prompt effort low']);
      else expect(writes).toEqual([outcome === 'unanswered' ? 'unanswered effort high' : 'level high', 'level low', 'prompt effort low']);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test.each([false, true])('a warm model without an effort default inherits the previous native effort (unanswered %s)', async unanswered => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '80';
    const silent = join(tmpdir(), `pi-inherit-effort-${process.pid}-${Date.now()}`);
    const endOnState = silent + '-settle';
    process.env['PI_FAKE_SILENT'] = silent;
    process.env['PI_FAKE_END_ON_STATE'] = endOnState;
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      if (unanswered) {
        writeFileSync(silent, 'set_thinking_level');
        setPiStopDeadlineForTests(250);
      }
      await client.call('threads.update', { threadId, effort: 'high' });
      if (unanswered) {
        await waitFor(() => refusal !== undefined);
        expect(fakeLog()).toContain('unanswered effort high');
        rmSync(silent);
        // The next turn's own effort write takes this deadline too: a slow machine needs the real one.
        setPiStopDeadlineForTests(null);
      } else await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === 'high');
      writeFileSync(endOnState, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await handle.steer!('Use this', [image])).toBe(false);
      expect(await finished).toMatchObject({ status: 'done' });
      await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: null });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort medium', 'prompt effort medium']);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
      rmSync(endOnState, { force: true });
    }
  }, 15_000);

  test('a replacement effort reaches the first prompt when the initial write never answers', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_EFFORT'] = '150';
    const silent = join(tmpdir(), `pi-replace-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiStopDeadlineForTests(LIVE_SETTINGS_TIMEOUT_MS);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
      writeFileSync(silent, 'set_thinking_level');
      const { finished } = await startTurn(client, threadId, '[read-effort]');
      await waitFor(() => fakeLog().includes('unanswered effort high'));
      rmSync(silent);
      await client.call('threads.update', { threadId, effort: 'low' });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(fakeLog().match(/^(?:unanswered effort|level|prompt effort) .*$/gm)).toEqual([
        'unanswered effort high', 'level low', 'prompt effort low',
      ]);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test('the first prompt records its effort without waiting for live settings', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]');
    await waitFor(() => fakeLog().includes('state asked'));
    const handle = harness!.core.threads.runner.handles.get(threadId)!;
    // This turn can finish while the live queue is still waiting on the driver.
    const release = Promise.withResolvers<void>();
    const apply = handle.applySettings!;
    handle.applySettings = async (change, signal) => {
      await release.promise;
      return apply(change, signal);
    };
    try {
      await client.call('threads.update', { threadId, effort: 'low' });
      const turn = await finished;
      expect(fakeLog()).toContain('prompt effort low');
      expect(turn).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(turn.execution?.startedOn).toBeUndefined();
    } finally {
      release.resolve();
    }
  }, 15_000);

});
