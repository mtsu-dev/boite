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

/** A Douane answering each request as `answer` says, from the source `served` names on Auto. */
function sources(answer: (route: string) => Response, served: () => string = () => DSH_GATEWAY_ROUTE) {
  const asked: Record<string, unknown>[] = [];
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(req) {
    expect(new URL(req.url).pathname).toBe('/v1/chat/completions');
    const body = await req.json() as Record<string, unknown>;
    asked.push(body);
    const response = answer(String(body.model));
    if (body.model === DSH_AUTO_MODEL && response.ok) response.headers.set('x-douane-source', served());
    return response;
  } });
  const open = (model: string, routed: string[] = []) => {
    const local = relay({ BOITE_SUBSCRIPTION_PROXY_URL: server.url.origin + '/v1' }, 'dsh-test', model, { routed: route => { routed.push(route); } });
    return { close: local.close, routed, post: (body: object = {}) => fetch(local.baseURL + '/chat/completions', { method: 'POST',
      body: JSON.stringify({ model: DSH_GATEWAY_ROUTE, messages: [], stream: false, ...body }) }) };
  };
  return { asked, url: server.url.origin, routes: () => asked.splice(0).map(body => body.model), open, stop: () => server.stop(true) };
}
const answered = (route: string) => Response.json({ route, ...(route === DSH_GATEWAY_ROUTE ? { usage: { opencode: { billing_source: 'go' } } } : {}) });

test('Auto is one request to Douane, and the relay reports each source that answered', async () => {
  let source = 'opendesign/deepseek-v4.1-flash-1214';
  const douane = sources(() => Response.json({ usage: { opencode: { billing_source: 'go' } } }), () => source);
  const auto = douane.open(DSH_AUTO_MODEL);
  try {
    expect((await auto.post()).status).toBe(200);
    expect((await auto.post()).status).toBe(200);
    source = DSH_GATEWAY_ROUTE;
    expect((await auto.post()).status).toBe(200);
    expect(douane.routes()).toEqual([DSH_AUTO_MODEL, DSH_AUTO_MODEL, DSH_AUTO_MODEL]);
    expect(auto.routed).toEqual(['opendesign/deepseek-v4.1-flash-1214', DSH_GATEWAY_ROUTE]);
  } finally { await auto.close(); await douane.stop(); }
});

test('Auto keeps the Go billing guard when Go is the source that answered', async () => {
  const douane = sources(() => Response.json({ usage: { opencode: { billing_source: 'balance' } } }));
  const auto = douane.open(DSH_AUTO_MODEL);
  try {
    expect((await auto.post()).status).toBe(403);
    expect((await auto.post()).status).toBe(403);
    expect(douane.routes()).toEqual([DSH_AUTO_MODEL]);
  } finally { await auto.close(); await douane.stop(); }
});

test('a refusal reaches the agent with its status and source, and a Douane without Auto says what to do', async () => {
  const douane = sources(route => new Response('private detail', { status: route.startsWith('auto/') ? 503 : 429 }));
  const named = douane.open('mistral/deepseek-v4-1-flash-1017'), auto = douane.open(DSH_AUTO_MODEL), dated = douane.open('auto/deepseek-v4.1-flash-1214');
  try {
    const refused = await named.post();
    expect([refused.status, await refused.text()]).toEqual([429, 'Douane refused the DeepSeek request (Mistral 429)']);
    const missing = await auto.post();
    expect(missing.status).toBe(503);
    expect(await missing.text()).toContain('check deepseek-flash under [auto_models]');
    expect(await (await dated.post()).text()).toContain('check deepseek-v4.1-flash-1214 under [auto_models]');
    expect(douane.routes()).toEqual(['mistral/deepseek-v4-1-flash-1017', DSH_AUTO_MODEL, 'auto/deepseek-v4.1-flash-1214']);
  } finally { await named.close(); await auto.close(); await dated.close(); await douane.stop(); }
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
