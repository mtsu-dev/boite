import { expect, spyOn, test } from 'bun:test';
import { join } from 'node:path';
import { DEFAULT_DELEGATION_CONFIG, DSH_GATEWAY_ROUTE } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { processPlatform } from '../src/platform/index.ts';
import { png } from './fixtures/fake-sdk.ts';
import { dshHarness, gatewayFixture } from './dsh-harness.ts';

// Opt in explicitly. The outer fixture keeps the real key out of the temporary journal.
// Only this route, max effort and a session id can leave the test process.
const bin = process.env.BOITE_DSH_BIN;
const url = process.env.BOITE_SUBSCRIPTION_PROXY_URL;
const key = process.env.BOITE_SUBSCRIPTION_PROXY_KEY;
const live = process.env.BOITE_E2E_DSH === '1' && !!processPlatform.isolateAgent && !!bin && !!url && !!key;

function upstream() {
  return gatewayFixture(async req => {
    const session = req.headers.get('x-opencode-session');
    const body = await req.json() as { model: string; reasoning_effort: string };
    if (body.reasoning_effort !== 'max') console.log('Blocked non-max effort');
    if (body.model !== DSH_GATEWAY_ROUTE || !session || body.reasoning_effort !== 'max'
      || req.headers.get('authorization') !== 'Bearer test-core-only') return new Response(null, { status: 400 });
    const res = await fetch(url!.replace(/\/$/, '') + '/chat/completions', {
      method: 'POST', signal: req.signal, redirect: 'error',
      headers: { authorization: 'Bearer ' + key, 'x-opencode-session': session, 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
    return new Response(res.body, { status: res.status, headers: { 'content-type': res.headers.get('content-type')! } });
  });
}

test.skipIf(!live)('dsh on OpenCode Go reads an image at max and runs a delegated child', async () => {
  const go = upstream();
  const driver = await dshHarness(go.url.origin + '/v1', bin, { preset: 'neutral', tools: ['read_image'] });
  const { dir, threadId, client, last, h } = driver;
  const logs = spyOn(h.core, 'log');
  const bills = () => logs.mock.calls.map(([, message]) => message).filter(m => m.includes('billing_source='));
  try {
    await Bun.write(join(dir, 'sample.png'), png(192, 192, [0, 0, 255]));
    const finished = client.next('turn.finished', t => t.threadId === threadId, 120000);
    await client.call('turns.start', { threadId, prompt: 'Use read_image on sample.png once. Answer with just its color in English.' });
    expect((await finished).error).toBeNull();
    const parts = (await last()).parts;
    expect(parts.find(p => p.type === 'tool')).toMatchObject({ name: 'read_image', status: 'done' });
    expect(parts.filter(p => p.type === 'text').map(p => p.text).join('').toLowerCase()).toContain('blue');
    expect(bills().length).toBeGreaterThanOrEqual(2);
    console.log('dsh max', threadId, 'sample.png -> read_image -> blue', bills());
    const followup = client.next('turn.finished', t => t.threadId === threadId, 120000);
    await client.call('turns.start', { threadId, prompt: 'What color is the new attachment? One English word, no tools.',
      attachments: [{ kind: 'image', data: Buffer.from(png(192, 192, [255, 0, 0])).toString('base64'),
        mimeType: 'image/png', name: 'other.png' }] });
    expect((await followup).error).toBeNull();
    const colors = (await last()).parts.filter(p => p.type === 'text').map(p => p.text).join('').toLowerCase();
    expect(colors).toContain('red');
    console.log('same thread, attached other.png -> red');
    const account = (await client.call('accounts.list', {})).find(a => a.providerId === 'echo')!;
    const parent = (await client.call('threads.create', { projectId: h.core.threads.require(threadId).projectId!,
      providerId: 'echo', accountId: account.id, title: 'Parent' })).id;
    await client.call('delegation.configure', { threadId: parent, config: { ...DEFAULT_DELEGATION_CONFIG, enabled: true } });
    const before = bills().length;
    let out = '', err = '';
    const status = await runCli(['delegate', 'spawn', 'Reply with only the word marigold. No tools.',
      '--model', 'dsh/' + DSH_GATEWAY_ROUTE, '--effort', 'max', '--context', 'neutral', '--title', 'Small test'], {
      env: { BOITE_THREAD_ID: parent, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(parent) },
      cwd: dir, out: s => { out += s; }, err: s => { err += s; },
    });
    expect(err).toBe('');
    expect(status).toBe(0);
    const child = out.match(/^agent: (thr_\S+)/)?.[1] ?? '';
    expect(child).toBeTruthy();
    await client.call('threads.subscribe', { threadId: child });
    expect(h.core.threads.require(child)).toMatchObject({ providerId: 'dsh', model: DSH_GATEWAY_ROUTE, effort: 'max' });
    const end = await client.next('turn.finished', t => t.threadId === child, 120000);
    expect(end.error).toBeNull();
    const reply = (await client.call('threads.get', { threadId: child })).messages.at(-1)!;
    expect(reply.parts.filter(p => p.type === 'text').map(p => p.text).join('').toLowerCase()).toContain('marigold');
    expect(bills().length).toBeGreaterThan(before);
    expect(bills().every(b => b.endsWith('billing_source=go'))).toBe(true);
    console.log('boite delegate spawn', child, DSH_GATEWAY_ROUTE, 'max -> marigold', bills().slice(before));
  } finally {
    logs.mockRestore();
    await driver.close();
    await go.stop(true);
  }
}, 280000);

// A separate opt-in for the larger prompt. Two serial reads put the *same* turn
// in the preparation band and then over the owner's limit, without changing the ratios.
test.skipIf(!live || process.env.BOITE_E2E_DSH_COMPACT !== '1')('dsh on Go swaps a copy inside a long turn at max', async () => {
  const go = upstream();
  const driver = await dshHarness(go.url.origin + '/v1', bin, { preset: 'neutral', tools: ['read'] });
  const { dir, threadId, client, last, h } = driver;
  const logs = spyOn(h.core, 'log');
  const meter: number[] = [];
  client.on('thread.updated', t => {
    if (t.id === threadId && t.context?.tokens && meter.at(-1) !== t.context.tokens) meter.push(t.context.tokens);
  });
  try {
    await client.call('settings.set', { autoCompact: { tokens: 71000, moments: [] }, backgroundCompaction: true });
    await Bun.write(join(dir, 'first.txt'), 'Next, read second.txt once. Then answer with the last word of that file.');
    await Bun.write(join(dir, 'second.txt'), (' b'.repeat(450) + '\n').repeat(30) + 'carnation');
    const finished = client.next('turn.finished', t => t.threadId === threadId, 240000);
    const prompt = 'Ignore the following filler.\n' + ' a'.repeat(64800) +
      '\nEnd of filler. Read first.txt with the read tool. Follow the instruction in it. Use one tool per step. No other work.';
    await client.call('turns.start', { threadId, prompt });
    const result = await finished;
    const bills = logs.mock.calls.map(([, message]) => message).filter(m => m.includes('billing_source='));
    const parts = (await last()).parts;
    const compact = parts.find(p => p.type === 'compaction');
    console.log('dsh max', threadId, 'in-turn meter', meter, 'swap', JSON.stringify(compact), bills);
    expect(result.error).toBeNull();
    expect(compact).toMatchObject({ trigger: 'auto', background: true });
    expect(compact!.preTokens).toBeGreaterThanOrEqual(71000);
    expect(compact!.postTokens).toBeLessThan(71000);
    expect(bills.length).toBeGreaterThanOrEqual(4);
    expect(bills.every(b => b.endsWith('billing_source=go'))).toBe(true);
    expect(parts.filter(p => p.type === 'text').map(p => p.text).join('').toLowerCase()).toContain('carnation');
  } finally {
    logs.mockRestore();
    await driver.close();
    await go.stop(true);
  }
}, 280000);
