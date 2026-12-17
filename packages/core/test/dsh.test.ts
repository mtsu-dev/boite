import { afterAll, afterEach, expect, test } from 'bun:test';
import { DSH_GATEWAY_ROUTE } from '@boite/contracts';
import { currentImages, relay } from '../src/drivers/dsh/relay.ts';
import { dshHarness, gatewayFixture } from './dsh-harness.ts';
import { startTurn, waitFor } from './harness.ts';

let driver: Awaited<ReturnType<typeof dshHarness>> | undefined;
const calls: { auth: string | null; session: string | null; model: string }[] = [];
const go = gatewayFixture(async req => {
  const { model } = await req.json() as { model: string };
  calls.push({ auth: req.headers.get('authorization'), session: req.headers.get('x-opencode-session'), model });
  return new Response('data: {"usage":{"opencode":{"billing_source":"go"}}}\n\n');
});
afterAll(() => go.stop(true));
afterEach(async () => { await driver?.close(); driver = undefined; calls.length = 0; });

test('dsh isolates the gateway, streams reasoning and tools, asks permission and forks at a durable entry', async () => {
  const { client, threadId, last } = driver = await dshHarness(go.url.origin + '/v1');
  const requested = client.next('permission.requested', p => p.threadId === threadId, 12000);
  const finished = client.next('turn.finished', t => t.threadId === threadId, 15000);
  await client.call('turns.start', { threadId, prompt: '[image] [approve]', attachments: [
    { kind: 'image', data: 'YWJj', mimeType: 'image/png', name: 'sample.png' },
  ] });
  const permission = await requested;
  await client.call('permissions.answer', { requestId: permission.id, decision: 'allow' });
  const done = await finished;
  expect(done.error).toBeNull();
  expect(done.usage).toMatchObject({ inputTokens: 41, cacheReadTokens: 12, outputTokens: 7 });
  expect(calls.filter(c => !c.session?.startsWith('dsh-one-shot-'))).toEqual([{ auth: 'Bearer test-core-only', session: 'dsh-' + threadId, model: DSH_GATEWAY_ROUTE }]);
  const reply = await last();
  expect(reply.parts.map(p => p.type)).toEqual(['thinking', 'tool', 'text']);
  expect(reply.parts[1]).toMatchObject({ status: 'done', name: 'read_image', input: { file_path: 'sample.png' }, output: 'ok' });
  const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
  await client.call('threads.subscribe', { threadId: fork.id });
  expect((await (await startTurn(client, fork.id, 'continue')).finished).error).toBeNull();
  expect((await client.call('threads.get', { threadId: fork.id })).messages.at(-1)?.parts.at(-1)).toMatchObject({ text: 'resumed' });
}, 30000);

test('steering an active SDK turn leaves it stoppable', async () => {
  const { h, client, threadId } = driver = await dshHarness(go.url.origin + '/v1');
  const { finished } = await startTurn(client, threadId, '[slow]', 15000);
  const messages = () => h.core.journal.listMessages(threadId).filter(m => m.role === 'assistant');
  await waitFor(() => messages().length > 0);
  const turn = h.core.journal.listTurns(threadId)[0]!;
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'correction', clientRequestId: 'dsh_steer' })).toEqual({ accepted: true });
  await waitFor(() => messages().some(m => m.parts.some(p => p.type === 'text' && p.text.includes('correction'))));
  await client.call('turns.stop', { threadId });
  expect((await finished).status).toBe('stopped');
}, 20000);

test('Go sees the current pair of images in order, never a historical image', () => {
  const image = (url: string) => ({ type: 'image_url', image_url: { url } });
  const batch = [image('left'), image('right')];
  const messages = [{ role: 'user', content: [image('old')] }, { role: 'assistant', content: 'ok' },
    { role: 'user', content: [...batch] }];
  currentImages(messages);
  expect(messages[0]!.content[0]).toMatchObject({ type: 'text' });
  expect(messages[2]!.content).toEqual(batch);
});

test('queue drains after approval and rewinding it resumes from the first checkpoint', async () => {
  const { h, client, threadId, last } = driver = await dshHarness(go.url.origin + '/v1');
  const requested = client.next('permission.requested', p => p.threadId === threadId, 12000);
  const { finished } = await startTurn(client, threadId, '[approve]', 15000);
  const permission = await requested;
  const current = h.core.composer.storage.get('inputs', threadId);
  const queued = [{ id: 'dsh-queue', text: 'followup', attachments: [] }];
  const saved = await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: current.revision,
    value: { input: { text: '', attachments: [], paused: false, queued } } });
  expect(saved.accepted).toBe(true);
  await client.call('permissions.answer', { requestId: permission.id, decision: 'allow' });
  const first = await finished;
  expect(first.status).toBe('done');
  await waitFor(() => h.core.journal.listTurns(threadId).filter(t => t.status === 'done').length === 2 || h.core.composer.storage.get('inputs',threadId).value?.input.paused === true);
  expect(h.core.composer.storage.get('inputs', threadId).value?.input.queued[0]?.request?.failed).toBeUndefined();
  const second = (await client.call('threads.get', { threadId })).messages.filter(m => m.role === 'user')[1]!;
  expect(second.parts).toContainEqual({ type: 'text', text: 'followup' });
  const rewound = await client.call('threads.rewind', { threadId, messageId: second.id });
  expect(rewound.session).toBe('native');
  expect(rewound.thread.sessionId).not.toBe(first.checkpoint!.sessionId);
  expect((await (await startTurn(client, threadId, 'replace')).finished).status).toBe('done');
  expect((await last()).parts.at(-1)).toMatchObject({ text: 'resumed' });
}, 30000);

test.each([true, false])('the relay stops on non-Go billing, including the next request (stream=%s)', async stream => {
  let upstream = 0;
  const bad = gatewayFixture(async () => {
    upstream++;
    const data = { usage: { opencode: { billing_source: 'other' } } };
    return stream ? new Response('data: ' + JSON.stringify(data) + '\n\ndata: [DONE]\n\n') : Response.json(data);
  });
  const local = relay({ BOITE_SUBSCRIPTION_PROXY_URL: bad.url.origin + '/v1' }, 'dsh-test');
  try {
    const post = () => fetch(local.baseURL + '/chat/completions', { method: 'POST',
      body: JSON.stringify({ model: DSH_GATEWAY_ROUTE, messages: [], stream }) });
    const first = await post().then(async r => r.ok && !!(await r.text()), () => false).catch(() => false);
    expect(first).toBe(false);
    expect((await post()).ok).toBe(false);
    expect(upstream).toBe(1);
  } finally { await local.close(); await bad.stop(true); }
});
