import { rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, test } from 'bun:test';
import type { ImageAttachment, RpcEvents } from '@boite/contracts';
import { setPiReadDeadlineForTests, setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { startTurn, waitFor } from './harness.ts';
import { countLogLines } from './scripted-provider.ts';
import { harness, startCore, fakeLog, argvLines, countLines, piThread, startThread, runTurn, closePiCore } from './pi-fixture.ts';

afterEach(closePiCore);

// The effort and model a warm pi reports: slow state reads, pi's own hooks and live changes.
describe('pi driver', () => {
  test('a warm model can restore its own default after the state read times out', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify({ modelThinkingLevels: { 'fake-a/quick': 'minimal' } });
    const silent = join(tmpdir(), `pi-model-default-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(200);
    try {
      writeFileSync(silent, 'get_state');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nget_state unanswered\n'));
      rmSync(silent);
      await waitFor(() => fakeLog().includes('waiting for abort'));
      expect(fakeLog()).toContain('prompt effort high');
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null, 1_500);
      expect(fakeLog().match(/^level .*$/gm)?.at(-1)).toBe('level minimal');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort minimal']);
    } finally {
      setPiReadDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test('a warm model already active in Pi keeps its default when the state read times out', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify({ modelThinkingLevels: { 'fake-a/quick': 'minimal' } });
    const silent = join(tmpdir(), `pi-same-model-default-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up [switch-quick]');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(800);
    try {
      writeFileSync(silent, 'get_state');
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nget_state unanswered\n'));
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort minimal']);
    } finally {
      setPiReadDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort minimal', 'prompt effort minimal']);
  }, 15_000);

  test.each([false, true])('a warm model already active in Pi keeps the later hook effort (state unanswered %s)', async silent => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'high';
    process.env['PI_FAKE_SLOW_STATE'] = '200';
    if (silent) process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up [switch-quick]');
    const writes = fakeLog().match(/^level .*$/gm);
    expect(writes).toEqual(['level low']);
    expect(fakeLog()).toContain('later hook effort high');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(800);
    try {
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      const read = silent ? 'model state unanswered' : 'state asked';
      await waitFor(() => fakeLog().includes(`model fake-a quick\nget_state\n${read}\n`));
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high']);
      expect(fakeLog().match(/^level .*$/gm)).toEqual(writes);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 15_000);

  test('a warm model follows the level set by a later model_select hook', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: null });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog()).toContain('model fake-a quick\nlater hook effort low\nget_state\n');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort low']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([null, 'low'])('a warm model sees Pi effort changes during an unanswered state read (selected %s)', async effort => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/smart":"low"}}';
    process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    process.env['PI_FAKE_DURING_MODEL_STATE_EFFORT'] = 'high';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'low' });
    setPiReadDeadlineForTests(800);
    try {
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      if (effort === null) {
        await waitFor(() => fakeLog().includes('effort during state read high'));
        await client.call('threads.update', { threadId, effort });
      }
      expect(await finished).toMatchObject({ status: 'done', execution: { effort } });
      const writes = effort === null ? '' : 'set_thinking_level\nlevel low\n';
      expect(fakeLog()).toContain(`model fake-a quick\nget_state\nmodel state unanswered\neffort during state read high\n${writes}prompt\nprompt effort ${effort ?? 'high'}`);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 15_000);

  test.each([
    { order: 'state-first', selected: null, expected: 'high', log: 'state low then effort high', write: '' },
    { order: 'state-first', selected: 'low', expected: 'low', log: 'state low then effort high', write: 'set_thinking_level\nlevel low\n' },
    { order: 'event-first', selected: null, expected: 'low', log: 'effort high then state low', write: '' },
  ])('a warm model uses the newest effort in one RPC read ($order, picked $expected)', async ({ order, selected, expected, log, write }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/smart":"low"}}';
    process.env['PI_FAKE_MODEL_STATE_ORDER'] = order;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', selected ?? undefined);
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: selected });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(fakeLog()).toContain(`model fake-a quick\nget_state\n${log}\n${write}prompt\nprompt effort ${expected}`);
    if (selected === null) {
      await client.call('threads.update', { threadId, effort: 'minimal' });
      await waitFor(() => harness!.core.journal.getTurn(started.id)?.execution?.effort === 'minimal');
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => harness!.core.journal.getTurn(started.id)?.execution?.effort === null);
      expect(fakeLog().match(/^level .*$/gm)).toEqual(['level minimal', `level ${expected}`]);
    }
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: selected } });
  });

  test('a warm Pi in automatic mode keeps the level selected by a hook between prompts', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, '[end-effort-high] Warm up');
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog()).toContain('end hook effort high');
    expect(fakeLog().match(/^(?:level|prompt effort) .*$/gm)).toEqual(['prompt effort high']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test('a warm Pi applies explicit effort using the model selected by an extension', async () => {
    process.env['PI_FAKE_TEXT_ONLY_SMART'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, '[read-effort] [switch-quick]');
    await client.call('threads.update', { threadId, effort: 'high' });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual(['prompt on fake-a/smart off', 'prompt on fake-a/quick high']);
    await client.call('threads.update', { threadId, effort: 'low' });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'low');
    await client.call('threads.update', { threadId, effort: null });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null);
    expect(fakeLog().match(/^level .*$/gm)).toEqual(['level high', 'level medium', 'level off']);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
  });

  test.each(['get_state', 'set_model'])('Pi uses the model reported after %s in the same read', async command => {
    process.env['PI_FAKE_TEXT_ONLY_SMART'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_LATE_MODEL_REPORT'] = command;
    const warm = command === 'set_model';
    if (warm) process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, warm ? 'fake-a/quick' : 'fake-a/smart', 'high');
    if (warm) {
      await runTurn(client, threadId, 'Warm up');
      await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: 'high' });
    }
    setPiReadDeadlineForTests(800);
    try {
      await runTurn(client, threadId, '[read-effort]');
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
    expect(fakeLog()).toContain(`${command} then model_select fake-a/quick`);
    if (warm) expect(fakeLog()).toContain('model state unanswered');
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual(['prompt on fake-a/quick high']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test('a warm Pi can select its former default explicitly after a restore and a later hook', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const warm = await client.call('turns.start', { threadId, prompt: '[slow] [end-effort-high] Warm up' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    for (const effort of ['high', null] as const) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => harness!.core.journal.getTurn(warm.id)?.execution?.effort === effort);
    }
    // An image steer reads state. The fake settles the run before answering it, without stopping the warm peer.
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });

    const reads = countLines('state asked');
    const next = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    await client.call('turns.start', { threadId, prompt: '[read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    await client.call('threads.update', { threadId, effort: 'medium' });
    expect(await next).toMatchObject({ status: 'done', execution: { effort: 'medium' } });
    expect(fakeLog().match(/^(?:level|end hook effort|prompt effort) .*$/gm)).toEqual([
      'level high', 'level medium', 'end hook effort high', 'level medium', 'prompt effort medium',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { order: 'ack-first', held: [], selected: 'low', native: 'high' },
    { order: 'event-first', held: [], selected: 'low', native: 'high' },
    { order: 'hook-first', held: [], selected: 'low', native: 'high' },
    { order: 'superseded', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'coalesced', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'crossed', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'chain', held: ['high', 'low'], selected: 'high', native: 'minimal' },
    { order: 'clamped', held: [], selected: 'low', effective: 'medium', native: 'high' },
    { order: 'clamped-noop', held: ['high'], selected: 'low', effective: 'medium', native: 'medium' },
  ])('Pi preserves selected and automatic effort across several records in one read ($order)', async ({ order, held, selected, effective = selected, native }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    if (order === 'clamped') process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"minimal"}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    const reads = countLines('state asked');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    await client.call('turns.start', { threadId, prompt: '[read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    for (const effort of held) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => fakeLog().includes(`held effort output ${effort}`));
    }
    await client.call('threads.update', { threadId, effort: selected });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: selected } });
    await client.call('threads.update', { threadId, effort: null });
    await runTurn(client, threadId, '[read-effort]');
    const levels = [...(fakeLog().match(/^(?:level|effort ACK hook|held effort output|prompt effort) .*$/gm) ?? [])];
    expect(levels).toEqual([
      ...(held.length ? held.map(effort => `held effort output ${effort}`) : ['effort ACK hook high']),
      ...(order === 'hook-first' || order === 'clamped' ? [] : [`level ${effective}`]),
      `prompt effort ${effective}`, ...(native === effective ? [] : [`level ${native}`]), `prompt effort ${native}`,
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { order: 'clamped-coalesced-noop', third: 'high' },
    { order: 'clamped-coalesced-missing-refusal', third: 'minimal' },
    { order: 'clamped-coalesced-native', third: 'high', native: 'xhigh' },
  ])('a setter without an echo leaves the later echoes for their own replies ($order)', async ({ order, third, native = 'off' }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"off"}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, effort: 'medium' });
    const reads = countLines('state asked');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    for (const effort of ['medium', 'low', third]) {
      if (effort !== 'medium') await client.call('threads.update', { threadId, effort });
      await waitFor(() => fakeLog().includes(`held effort output ${effort}`));
    }
    await client.call('threads.update', { threadId, effort: 'medium' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(harness!.core.journal.getTurn(turn.id)?.execution?.effort).toBe('medium');
    await client.call('threads.update', { threadId, effort: null });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null);
    expect(fakeLog().match(/^(?:level|held effort output|native effort|prompt effort) .*$/gm)).toEqual([
      'level high', 'held effort output medium', ...(native === 'off' ? [] : [`native effort ${native}`]),
      'held effort output low', `held effort output ${third}`, 'level medium', 'prompt effort medium', `level ${native}`,
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
  });

  test.each([
    { order: 'model-first', requested: 'high', effective: 'high' },
    { order: 'model-first-clamped', requested: 'low', effective: 'medium' },
  ])('live Pi effort preserves the default when a model report precedes the setter ($order)', async ({ order, requested, effective }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/quick":"off"}}';
    process.env['PI_FAKE_SLOW_STATE'] = '100';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    for (const effort of [requested, null]) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === effort);
    }
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^(?:model_select|level|prompt on) .*$/gm)).toEqual([
      'prompt on fake-a/smart medium', `model_select fake-a/quick before effort ${requested}`,
      `level ${effective}`, 'level off', 'prompt on fake-a/quick off',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each(['live-clear', 'live-clear-split'] as const)('clearing live effort restores the native level reported during the write (%s)', async order => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"off"}';
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      if (order === 'live-clear-split') {
        const handle = core.threads.runner.handles.get(threadId)!;
        const apply = handle.applySettings!;
        let refusal: unknown;
        handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
        // Only the held write runs out: on a slow runner the writes pi answers can take longer than 250 ms.
        setPiStopDeadlineForTests(250);
        await client.call('threads.update', { threadId, effort: 'medium' });
        await waitFor(() => refusal !== undefined);
        setPiStopDeadlineForTests(null);
        expect(refusal).toMatchObject({ message: 'pi agent: request timed out' });
        expect(core.journal.getTurn(turn.id)?.execution?.effort).toBe('high');
      }
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => core.journal.getTurn(turn.id)?.execution?.effort === null);
      expect(fakeLog().match(/^(?:level|native effort|held effort|late effort reply|prompt effort).*$/gm)).toEqual([
        'level high', 'prompt effort high', ...(order === 'live-clear-split' ? ['held effort medium'] : []),
        'native effort xhigh', ...(order === 'live-clear-split' ? ['late effort reply'] : []), 'level off', 'level xhigh',
      ]);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test('a refused effort write leaves a subsequent Pi hook at that level as the default', async () => {
    process.env['PI_FAKE_REFUSE_EFFORT'] = 'high';
    process.env['PI_FAKE_SLOW_STATE'] = '100';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const { finished } = await startTurn(client, threadId, '[slow] [end-effort-high]', 10_000);
    await waitFor(() => fakeLog().includes('waiting for abort'));
    await client.call('threads.update', { threadId, effort: 'high' });
    await waitFor(() => fakeLog().includes('refused effort high'));
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await client.call('threads.update', { threadId, effort: null });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^(?:refused effort|end hook effort|level|prompt effort) .*$/gm)).toEqual([
      'refused effort high', 'end hook effort high', 'prompt effort high',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { change: 'updates', before: 'high', sent: 'medium', moved: false },
    { change: 'adds', before: 'low', sent: 'medium', moved: false },
    { change: 'clears', before: 'high', sent: 'low', moved: false },
    { change: 'keeps handover on', before: 'high', sent: null, moved: true },
  ])('the first Pi prompt $change its selection divider', async ({ before, sent, moved }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Original turn');
    const account = moved ? await client.call('accounts.add', { providerId: 'pi-fake', label: 'Other', useDefaultLocation: true }) : null;
    await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: before, ...(account ? { accountId: account.id } : {}) });
    const precedingReads = countLogLines(fakeLog(), 'state asked');
    const events: RpcEvents['turn.switched'][] = [];
    client.on('turn.switched', event => events.push(event));
    const starting = client.next('turn.started', turn => turn.threadId === threadId, 10_000);
    const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
    const started = await starting;
    expect(started.switched?.to.effort).toBe(before === 'low' && !moved ? undefined : before);
    await waitFor(() => countLogLines(fakeLog(), 'state asked') > precedingReads);
    await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: sent });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: sent } });
    expect(fakeLog()).toContain(`prompt effort ${sent ?? 'medium'}`);
    const stored = harness!.core.journal.getTurn(started.id)!;
    if (sent === 'low') expect(stored.switched).toBeUndefined();
    else expect(stored.switched).toMatchObject({ from: { effort: 'low' }, to: { effort: sent } });
    expect(events.at(-1)).toEqual({ threadId, turnId: started.id, switched: stored.switched ?? null, effort: sent });
    if (moved) {
      const handover = events[0]?.switched?.handover;
      expect(handover).toMatchObject({ session: 'fresh', full: 2 });
      expect(stored.switched?.handover).toEqual(handover);
    }
    expect((await client.call('threads.get', { threadId })).turns.find(turn => turn.id === started.id)?.switched).toEqual(stored.switched);
  }, 15_000);

  test.each([
    { bound: 'pi', deadline: 250, error: 'timed out', nextEffort: 'medium' },
    { bound: 'core', deadline: null, error: 'cancelled', nextEffort: 'low' },
  ])('an unanswered live effort change expires in $bound and the running turn can take the next change', async ({ deadline, error, nextEffort }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-live-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiStopDeadlineForTests(deadline);
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart', 'low');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] Stay running' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: 'high' });
      await waitFor(() => fakeLog().includes('set_thinking_level unanswered'));
      await waitFor(() => refusal !== undefined, 5_000);
      expect(refusal).toMatchObject({ message: `pi agent: request ${error}` });
      expect(core.journal.getTurn(started.id)).toMatchObject({ status: 'running', execution: { effort: 'low' } });

      rmSync(silent);
      await client.call('threads.update', { threadId, effort: nextEffort });
      await waitFor(() => fakeLog().includes(`level ${nextEffort}`));
      await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === nextEffort);
      await waitFor(() => fakeLog().includes('late effort reply'));
      expect(core.journal.getTurn(started.id)?.execution?.effort).toBe(nextEffort);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped' });
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 20_000);

  test.each([
    { scenario: 'on a new process', switchModel: false, explicit: false },
    { scenario: 'while switching models on a warm process', switchModel: true, explicit: false },
    { scenario: 'after switching a warm process to a model with an explicit effort', switchModel: true, explicit: true },
  ])('an unanswered live effort returns to the native default $scenario', async ({ switchModel, explicit }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-default-effort-${process.pid}-${Date.now()}`);
    const endOnState = silent + '-settle';
    process.env['PI_FAKE_SILENT'] = silent;
    process.env['PI_FAKE_END_ON_STATE'] = endOnState;
    process.env['PI_FAKE_SLOW_STATE'] = switchModel ? '400' : '80';
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', explicit ? 'low' : undefined);
      if (switchModel) {
        await runTurn(client, threadId, 'Warm up');
        await client.call('threads.update', { threadId, model: 'fake-a/quick', ...(explicit ? { effort: 'high' } : {}) });
      }
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      const { core } = harness!;
      if (switchModel && !explicit) {
        // Change the live effort once the new model is on, while Pi is still answering the default-level read.
        await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
        await client.call('threads.update', { threadId, effort: 'high' });
        await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === 'high');
      }
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const promptEffort = switchModel ? 'high' : 'medium';
      const unansweredEffort = switchModel ? 'low' : 'high';
      expect(fakeLog()).toContain(`prompt effort ${promptEffort}`);
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      writeFileSync(silent, 'set_thinking_level');
      // Only the unanswered write runs out: on a slow runner the writes pi answers can take longer than 250 ms.
      setPiStopDeadlineForTests(250);
      await client.call('threads.update', { threadId, effort: unansweredEffort });
      await waitFor(() => fakeLog().includes('set_thinking_level unanswered'));
      await waitFor(() => refusal !== undefined);
      setPiStopDeadlineForTests(null);
      expect(refusal).toMatchObject({ message: 'pi agent: request timed out' });
      expect(fakeLog()).toContain(`unanswered effort ${unansweredEffort}`);
      rmSync(silent);
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => fakeLog().includes('late effort reply'));
      await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === null);
      expect(fakeLog().match(/^level .*$/gm)?.at(-1)).toBe('level medium');
      writeFileSync(endOnState, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await handle.steer!('Use this', [image])).toBe(false);
      expect(await finished).toMatchObject({ status: 'done' });
      const turnProcesses = () => argvLines().filter(line => !line.includes('sessionId= '));
      expect(turnProcesses()).toHaveLength(1);
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${promptEffort}`, 'prompt effort medium']);
      // A launch with an explicit effort has a different warm-session key from one without it.
      expect(turnProcesses()).toHaveLength(explicit ? 2 : 1);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
      rmSync(endOnState, { force: true });
    }
  }, 20_000);

});
