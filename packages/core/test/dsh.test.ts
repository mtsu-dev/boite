import { afterAll, afterEach, expect, test } from 'bun:test';
import { oneShot } from '../src/drivers/dsh/one-shot.ts';
import type { SideQuestionContext, TitleContext } from '../src/drivers/types.ts';
import { DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE } from '@boite/contracts';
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
  const local = relay({ BOITE_SUBSCRIPTION_PROXY_URL: bad.url.origin + '/v1' }, 'dsh-test', DSH_GATEWAY_ROUTE);
  try {
    const post = () => fetch(local.baseURL + '/chat/completions', { method: 'POST',
      body: JSON.stringify({ model: DSH_GATEWAY_ROUTE, messages: [], stream }) });
    const first = await post().then(async r => r.ok && !!(await r.text()), () => false).catch(() => false);
    expect(first).toBe(false);
    expect((await post()).ok).toBe(false);
    expect(upstream).toBe(1);
  } finally { await local.close(); await bad.stop(true); }
});

/** A Douane with three subscriptions and a per-token source, each answering as `answer` says. */
function sources(answer: (route: string) => Response) {
  const asked: Record<string, unknown>[] = [];
  const listed = ['openrouter/deepseek/deepseek-v4.1-flash-1214', 'mistral/deepseek-v4-1-flash-1017', DSH_GATEWAY_ROUTE, 'opendesign/deepseek-v4.1-flash-1214'];
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(req) {
    if (new URL(req.url).pathname === '/v1/models') return Response.json({ data: listed.map(id => ({ id })) });
    const body = await req.json() as Record<string, unknown>;
    asked.push(body);
    return answer(String(body.model));
  } });
  const open = (model: string, routed: string[] = []) => {
    const local = relay({ BOITE_SUBSCRIPTION_PROXY_URL: server.url.origin + '/v1' }, 'dsh-test', model, { routed: route => { routed.push(route); } });
    return { close: local.close, routed, post: (body: object = {}) => fetch(local.baseURL + '/chat/completions', { method: 'POST',
      body: JSON.stringify({ model: DSH_GATEWAY_ROUTE, messages: [], stream: false, ...body }) }) };
  };
  return { asked, url: server.url.origin, routes: () => asked.splice(0).map(body => body.model), open, stop: () => server.stop(true) };
}
const answered = (route: string) => Response.json({ route, ...(route === DSH_GATEWAY_ROUTE ? { usage: { opencode: { billing_source: 'go' } } } : {}) });
const spent = () => new Response('spent', { status: 429, headers: { 'retry-after': '3600' } });

test('Auto moves to the next subscription with quota, stays on it, and never reaches a per-token source', async () => {
  const [design, mistral] = ['opendesign/deepseek-v4.1-flash-1214', 'mistral/deepseek-v4-1-flash-1017'];
  const out = new Set([design]);
  const douane = sources(route => out.has(route) ? spent() : answered(route));
  const first = douane.open(DSH_AUTO_MODEL), second = douane.open(DSH_AUTO_MODEL);
  try {
    expect(await (await first.post()).json()).toMatchObject({ route: DSH_GATEWAY_ROUTE });
    expect(douane.routes()).toEqual([design, DSH_GATEWAY_ROUTE]);
    // The refusal is known to every conversation, and the source that answers is kept.
    await second.post();
    await first.post();
    expect(douane.routes()).toEqual([DSH_GATEWAY_ROUTE, DSH_GATEWAY_ROUTE]);
    out.add(DSH_GATEWAY_ROUTE);
    expect(await (await first.post()).json()).toMatchObject({ route: mistral });
    expect(first.routed).toEqual([DSH_GATEWAY_ROUTE, mistral]);
    out.add(mistral);
    douane.routes();
    const refused = await first.post();
    expect(refused.status).toBe(429);
    expect(await refused.text()).toContain('Mistral 429');
    expect(douane.routes().sort()).toEqual([design, DSH_GATEWAY_ROUTE, mistral].sort());
  } finally { await first.close(); await second.close(); await douane.stop(); }
});

test('Auto passes over a signed-out source, and leaves Go once it billed outside the subscription', async () => {
  const [design, mistral] = ['opendesign/deepseek-v4.1-flash-1214', 'mistral/deepseek-v4-1-flash-1017'];
  const douane = sources(route => route === design ? new Response(null, { status: 401 })
    : route === DSH_GATEWAY_ROUTE ? Response.json({ usage: { opencode: { billing_source: 'balance' } } }) : answered(route));
  const first = douane.open(DSH_AUTO_MODEL), next = douane.open(DSH_AUTO_MODEL);
  try {
    expect((await first.post()).status).toBe(403);
    expect(await (await next.post()).json()).toMatchObject({ route: mistral });
    expect(douane.routes()).toEqual([design, DSH_GATEWAY_ROUTE, mistral]);
  } finally { await first.close(); await next.close(); await douane.stop(); }
});

test('a named source never moves to another, and a bad request stops Auto', async () => {
  const douane = sources(route => route === 'opendesign/deepseek-v4.1-flash-1214' ? new Response(null, { status: 400 }) : spent());
  const named = douane.open('mistral/deepseek-v4-1-flash-1017'), auto = douane.open(DSH_AUTO_MODEL);
  try {
    expect((await named.post()).status).toBe(429);
    expect((await auto.post()).status).toBe(400);
    expect(douane.routes()).toEqual(['mistral/deepseek-v4-1-flash-1017', 'opendesign/deepseek-v4.1-flash-1214']);
  } finally { await named.close(); await auto.close(); await douane.stop(); }
});

test('each source gets a body it accepts, whatever dialect the SDK writes', async () => {
  const douane = sources(answered);
  const [mistral, go] = [douane.open('mistral/deepseek-v4-1-flash-1017'), douane.open(DSH_GATEWAY_ROUTE)];
  const messages = [{ role: 'user', content: 'a' }, { role: 'assistant', content: 'b', reasoning_content: 'why' }];
  try {
    await mistral.post({ messages, thinking: { type: 'enabled' }, reasoning_effort: 'max', store: false });
    await go.post({ messages, thinking: { type: 'disabled' } });
    expect(douane.asked).toEqual([
      { model: 'mistral/deepseek-v4-1-flash-1017', stream: false, reasoning_effort: 'max', messages: [messages[0], { role: 'assistant', content: 'b' }] },
      { model: DSH_GATEWAY_ROUTE, stream: false, reasoning_effort: 'none', messages },
    ]);
  } finally { await mistral.close(); await go.close(); await douane.stop(); }
});

test('a title names no effort and a side question keeps its thread\'s, on a source that may list other levels', async () => {
  const douane = sources(route => Response.json({ route, choices: [{ message: { content: 'Named' } }] }));
  const model = 'mistral/deepseek-v4-1-flash-1017';
  const accountEnv = { BOITE_SUBSCRIPTION_PROXY_URL: douane.url + '/v1' };
  try {
    expect(await oneShot({ accountEnv, model, prompt: 'a', answer: 'b' } as unknown as TitleContext)).toBe('Named');
    await oneShot({ accountEnv, thread: { model, effort: 'low' }, prompt: 'a', signal: AbortSignal.timeout(5000) } as unknown as SideQuestionContext);
    expect(douane.asked.map(body => [body.model, body.reasoning_effort])).toEqual([[model, undefined], [model, 'low']]);
  } finally { await douane.stop(); }
});
