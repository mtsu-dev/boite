import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { ATTACHMENTS_PER_TURN, type ImageAttachment, type MessagePart, type QuestionAnswer, type RpcEvents, type ToolDocument } from '@boite/contracts';
import { echoThread, openEchoThread, scriptedClaude, startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { connect } from '../src/client.ts';
import { thrown } from './settle.ts';
import { spawn } from 'node:child_process';
import { echoDriver } from '../src/drivers/echo.ts';
import { assertDriverRunnable, setDriver } from '../src/drivers/index.ts';
import { REQUEST_MARK, type TurnContext } from '../src/drivers/types.ts';

let harness: TestCore;

beforeEach(async () => {
  harness = await startTestCore();
});

afterEach(async () => {
  await harness.stop();
});

describe('echo driver', () => {
  test('stopping a running tool never publishes a successful result', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const opened = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running');
    const { finished } = await startTurn(client, threadId, 'Inspect this [tool:60000] then finish');
    const task = await opened;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    const { messages } = await client.call('threads.get', { threadId });
    expect(messages.find(message => message.id === task.messageId)?.parts[task.partIndex]).toMatchObject({
      type: 'tool', status: 'error', output: null,
    });
  });

  test('a turn streams the prompt back, then finishes with usage', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const prompt = 'the echo driver streams this prompt back in small chunks';
    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const started = client.next('message.started', (message) => message.role === 'assistant');
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);

    const turn = await client.call('turns.start', { threadId, prompt });
    expect(turn.status).toBe('queued');

    const assistant = await started;
    expect(assistant.threadId).toBe(threadId);

    const completed = await client.next(
      'message.completed',
      (event) => event.messageId === assistant.id,
      10000,
    );
    expect(completed.state).toBe('complete');
    expect(deltas.join('')).toBe(prompt);

    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.usage?.outputTokens).toBe(prompt.split(' ').length);
    expect(done.usage?.inputTokens).toBe(prompt.split(' ').length);
    expect(done.usage?.cacheReadTokens).toBe(0);
    expect(done.usage?.costUsdEquivalent).toBeNull();

    const thread = await client.call('threads.get', { threadId });
    expect(thread.status).toBe('idle');
    expect(thread.sessionId).toBe(`echo-${threadId}`);
    expect(thread.messages).toHaveLength(2);
    expect(thread.messages[0]?.role).toBe('user');
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);

    // The lifetime the driver named, stamped by the core and kept in the journal.
    await waitFor(() => harness.core.journal.getThread(threadId)?.promptCache != null);
    const cache = harness.core.journal.getThread(threadId)?.promptCache;
    expect(cache).toMatchObject({ ttlSeconds: 300, source: 'documented', readTokens: 0, model: thread.model, accountId: thread.accountId });
    expect(cache?.at).toBeGreaterThanOrEqual(done.finishedAt ?? 0);
  });

  test('what Boite writes before the request comes in large pieces, the words asked at typing pace', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const guide = `${'What Boite tells a new session. '.repeat(125)}${REQUEST_MARK}`, asked = 'the words asked, sixteen characters at a time';
    const pieces: string[] = [];
    const restore = setDriver('echo', { ...echoDriver, startTurn: ctx => echoDriver.startTurn({
      ...ctx, prompt: guide + asked, emit: { ...ctx.emit, delta(messageId, partIndex, text) { pieces.push(text); ctx.emit.delta(messageId, partIndex, text); } },
    }) });
    try {
      const { finished } = await startTurn(client, threadId, asked);
      expect((await finished).status).toBe('done');
    } finally { restore(); }
    expect(pieces.join('')).toBe(guide + asked);
    const typed = pieces.slice(-Math.ceil(asked.length / 16));
    expect(typed.join('')).toBe(asked);
    expect(typed.every(piece => piece.length <= 16)).toBe(true);
    // 4,000 characters of guide were 250 pieces, each a wait that a busy runner stretches.
    expect(pieces.length - typed.length).toBeLessThan(10);
  });

  test('a think directive streams a thinking part in two deltas before the text', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const deltas: { partIndex: number; text: string }[] = [];
    const thoughts: Extract<MessagePart, { type: 'thinking' }>[] = [];
    client.on('message.part', event => {
      if (event.threadId === threadId && event.part.type === 'thinking') thoughts.push(event.part);
    });
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push({ partIndex: event.partIndex, text: event.text });
    });

    const { finished } = await startTurn(client, threadId, '[think]what the echo says', 10000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about: what the echo says', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'what the echo says' },
    ]);
    // Two deltas on the thinking part, whatever the journal coalesced after them.
    expect(deltas.filter((delta) => delta.partIndex === 0).map((delta) => delta.text).join('')).toBe(
      'thinking about: what the echo says',
    );
    expect(thoughts).toHaveLength(2);
    expect(thoughts[0]?.finishedAt).toBeNull();
    expect(thoughts[1]?.startedAt).toBe(thoughts[0]?.startedAt);
    expect(thoughts[1]?.finishedAt).toBeGreaterThanOrEqual(thoughts[1]!.startedAt!);
    expect(harness.core.journal.getMessage(thread.messages[1]!.id)?.parts[0]).toEqual(thoughts[1]);
  });

  test('reasoning closes when the message finishes or the turn is stopped before another part', async () => {
    const { client, threadId } = await openEchoThread(harness);
    for (const stop of [false, true]) {
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
      const thought = client.next('message.part', event => event.threadId === threadId && event.part.type === 'thinking');
      await client.call('turns.start', { threadId, prompt: stop ? '[think][sleep:30000]' : '[think]' });
      const started = await thought;
      if (stop) await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe(stop ? 'stopped' : 'done');
      const message = harness.core.journal.getMessage(started.messageId)!;
      const part = message.parts[0];
      expect(part?.type).toBe('thinking');
      if (part?.type !== 'thinking') throw new Error('missing reasoning');
      expect(part.startedAt).toBe(started.part.type === 'thinking' ? started.part.startedAt : undefined);
      expect(part.finishedAt).toBeGreaterThanOrEqual(part.startedAt!);
      expect(message.state).toBe('complete');
    }
  });

  test('every turn writes the context meter on the thread, and a compact directive lowers it behind a divider', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const updates: RpcEvents['thread.updated'][] = [];
    client.on('thread.updated', (summary) => {
      if (summary.id === threadId) updates.push(summary);
    });

    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'twelve chars' });
    await finished;
    const plain = (await client.call('threads.get', { threadId })).context;
    expect(plain).toMatchObject({ tokens: 112, window: 2000 });
    // The meter reached the subscribers before the turn ended, on the thread itself.
    expect(updates.some((summary) => summary.context?.tokens === 112)).toBe(true);

    finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'before [compact] after' });
    await finished;
    const thread = await client.call('threads.get', { threadId });
    expect(thread.context).toMatchObject({ tokens: 300, window: 2000 });
    expect(thread.messages[3]?.parts).toEqual([
      { type: 'text', text: 'before ' },
      { type: 'compaction', trigger: 'auto', preTokens: 1800, postTokens: 300 },
      { type: 'text', text: ' after' },
    ]);
  });

  test('threads.compact draws a manual divider, an inline compact directive an automatic one', async () => {
    const { client, threadId } = await openEchoThread(harness);

    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'first' });
    await finished;

    finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    const turn = await client.call('threads.compact', { threadId });
    expect(turn.execution?.operation).toBe('compact');
    expect((await finished).status).toBe('done');
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap((message) => message.parts);
    expect(parts.filter((part) => part.type === 'compaction')).toEqual([
      { type: 'compaction', trigger: 'manual', preTokens: 1800, postTokens: 300 },
    ]);
  });

  test('a tool directive produces a running then a done tool part', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, 'run [tool] now', 10000);
    await finished;

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ name: 'fake_tool', status: 'running', output: null });
    expect(tools[1]).toMatchObject({ name: 'fake_tool', status: 'done', output: 'ok' });
  });

  test('a tool-stream directive types the input as deltas before the parsed one lands', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const parts: { partIndex: number; part: MessagePart }[] = [];
    const deltas: { partIndex: number; text: string }[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push({ partIndex: event.partIndex, part: event.part });
    });
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push({ partIndex: event.partIndex, text: event.text });
    });

    const { finished } = await startTurn(client, threadId, 'run [tool-stream] now', 10000);
    expect((await finished).status).toBe('done');

    const json = '{"command":"echo streamed","description":"a streamed input"}';
    const opened = parts.find((entry) => entry.part.type === 'tool');
    expect(opened?.part).toMatchObject({ type: 'tool', name: 'Bash', input: {}, inputText: '' });
    const at = opened?.partIndex ?? -1;

    const typed = deltas.filter((delta) => delta.partIndex === at);
    expect(typed.length).toBeGreaterThan(1);
    expect(typed.map((delta) => delta.text).join('')).toBe(json);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts[at]).toMatchObject({
      type: 'tool',
      name: 'Bash',
      input: JSON.parse(json) as Record<string, unknown>,
      inputText: null,
      output: 'streamed',
      status: 'done',
    });
  });

  test('the diff, doc and image directives each carry their document on the tool part', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const { finished } = await startTurn(client, threadId, '[diff][doc][image]', 10000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    const tools = (thread.messages[1]?.parts ?? []).filter((part) => part.type === 'tool');
    expect(tools.map((part) => (part.type === 'tool' ? part.name : ''))).toEqual(['Edit', 'Read', 'Screenshot']);

    const documentsOf = (at: number): ToolDocument[] => {
      const part = tools[at];
      return part?.type === 'tool' ? (part.documents ?? []) : [];
    };

    const diff = documentsOf(0)[0];
    expect(diff?.kind).toBe('diff');
    if (diff?.kind !== 'diff') throw new Error('the first document is not a diff');
    expect(diff.path).toBe('src/app.ts');
    expect(diff.oldText.split('\n')).toHaveLength(3);
    // The middle line changed and one line was added.
    expect(diff.newText.split('\n')).toHaveLength(4);
    expect(diff.newText).toContain('warm: true');

    const doc = documentsOf(1)[0];
    expect(doc).toMatchObject({ kind: 'markdown', title: 'README.md' });
    const text = doc?.kind === 'markdown' ? doc.text : '';
    expect(text.split('\n')).toHaveLength(6);
    expect(text).toContain('# README');
    expect(text).toContain('- the first item');
    expect(text).toContain('```ts');

    const image = documentsOf(2)[0];
    expect(image).toMatchObject({ kind: 'image', mimeType: 'image/png', alt: 'one pixel' });
    // Base64 with no `data:` prefix, and a real PNG behind it.
    const data = image?.kind === 'image' ? image.data : '';
    expect(data.startsWith('data:')).toBe(false);
    expect([...Buffer.from(data, 'base64').subarray(0, 4)]).toEqual([137, 80, 78, 71]);
  });

  test('an image sent with the prompt is journalled on the user message and named back by the agent', async () => {
    const { client, threadId } = await openEchoThread(harness);

    // A one-pixel PNG, 70 bytes, as the composer would send it.
    const png =
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: png, name: 'pixel.png' }],
    });
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[0]?.parts).toEqual([
      { type: 'text', text: 'what is this' },
      { type: 'image', mimeType: 'image/png', data: png, alt: 'pixel.png' },
    ]);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: '[image image/png, 70 bytes, pixel.png] what is this' }]);
  });

  test('an attachment is refused by name: the format, the body, the weight, the count', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const image = (over: Partial<{ mimeType: string; data: string; name: string | null }>): ImageAttachment =>
      ({ kind: 'image', mimeType: 'image/png', data: png, name: 'pixel.png', ...over }) as ImageAttachment;

    expect(await thrown(client.call('turns.start', { threadId, prompt: 'x', attachments: [image({ mimeType: 'image/bmp' })] }))).toThrow('pixel.png: image/bmp is not an image format an agent reads');
    expect(await thrown(client.call('turns.start', { threadId, prompt: 'x', attachments: [image({ data: 'data:image/png;base64,abcd' })] }))).toThrow('pixel.png: the attachment data is not base64');
    expect(await thrown(client.call('turns.start', { threadId, prompt: 'x', attachments: [image({ data: 'A'.repeat(7 * 1048576), name: null })] }))).toThrow('attachment 1: 5.3 MB is over the 5 MB a file may weigh');
    expect(await thrown(client.call('turns.start', { threadId, prompt: 'x', attachments: Array.from({ length: ATTACHMENTS_PER_TURN + 1 }, () => image({})) }))).toThrow(`a turn carries at most ${ATTACHMENTS_PER_TURN} attachments, this one has ${ATTACHMENTS_PER_TURN + 1}`);
    // Three phone photos under the per-file cap still make a frame the socket would not carry.
    const photo = 'A'.repeat(4_893_356);
    expect(await thrown(client.call('turns.start', { threadId, prompt: 'x', attachments: [1, 2, 3].map((at) => image({ data: photo, name: `photo-${at}.jpg` })) }))).toThrow('the attachments weigh 10.5 MB together, over the 10 MB one turn may carry');

    // Nothing above started a turn, so the thread is still idle and empty.
    const thread = await client.call('threads.get', { threadId });
    expect(thread.status).toBe('idle');
    expect(thread.messages).toHaveLength(0);
  });

  test('a permission directive waits for the answer, then continues', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);

    const request = await requested;
    expect(request.toolName).toBe('fake_tool');
    expect((await client.call('threads.get', { threadId })).status).toBe('waiting');

    const resolved = client.next('permission.resolved', (event) => event.requestId === request.id, 10000);
    await client.call('permissions.answer', { requestId: request.id, decision: 'allow' });
    expect((await resolved).decision).toBe('allow');

    const done = await finished;
    expect(done.status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    expect(assistant?.parts[0]).toMatchObject({ type: 'permission', requestId: request.id, decision: 'allow' });
    expect(assistant?.parts[1]).toEqual({ type: 'text', text: 'allowed' });
  });

  test('the time a card waits on the user is kept apart from the turn\'s work, live and once it ends', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;
    await Bun.sleep(300);
    const working = client.next('thread.updated', (thread) => thread.id === threadId && thread.status === 'running', 10000);
    await client.call('permissions.answer', { requestId: request.id, decision: 'allow' });
    // Answered, the turn works again: its row says how long it stood on the user.
    expect((await working).waited).toBeGreaterThanOrEqual(300);
    const done = await finished;
    expect(done.waited).toBeGreaterThanOrEqual(300);
    expect(done.waited).toBeLessThanOrEqual(done.finishedAt! - done.startedAt!);
    expect((await client.call('threads.get', { threadId })).turns.find(turn => turn.id === done.id)?.waited).toBe(done.waited);
  });

  test('a pending permission is listed to a client that never subscribed, and gone once answered', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const other = await echoThread(harness, client, 'the thread nobody asked about');
    await client.call('threads.subscribe', { threadId });

    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;

    // A second client, connected after the request and subscribed to nothing:
    // the event never reached it, the method has to.
    const latecomer = await harness.connect();
    const pending = await latecomer.call('permissions.list', {});
    expect(pending).toHaveLength(1);
    expect(pending[0]?.id).toBe(request.id);
    expect(pending[0]?.threadId).toBe(threadId);
    expect(pending[0]?.turnId).toBe(request.turnId);
    expect(pending[0]?.toolName).toBe('fake_tool');
    expect(pending[0]?.input).toEqual({ echo: true });

    expect(await latecomer.call('permissions.list', { threadId })).toHaveLength(1);
    expect(await latecomer.call('permissions.list', { threadId: other.threadId })).toEqual([]);

    await latecomer.call('permissions.answer', { requestId: request.id, decision: 'allow' });
    expect((await finished).status).toBe('done');
    expect(await latecomer.call('permissions.list', {})).toEqual([]);
  });

  test('a quoted "question", as a delegation letter\'s origin field carries it, is data and asks nothing', async () => {
    const { client, threadId } = await openEchoThread(harness);
    let asked = 0;
    client.on('question.asked', (request) => { if (request.threadId === threadId) asked += 1; });
    const prompt = 'Boite delegation messages.\n[{"id":"l1","origin":"question","from":"thr_child","text":"Child asks: pick one"}]';
    const { finished } = await startTurn(client, threadId, prompt, 10000);
    expect((await finished).status).toBe('done');
    expect(asked).toBe(0);
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a question draws a card, is listed while it waits, and the answer comes back', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    const other = await echoThread(harness, client, 'the thread nobody asked about');
    await client.call('threads.subscribe', { threadId });

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, 'question', 10000);

    const question = await asked;
    expect(question.text).toBe('Which shape should the echo take?');
    expect(question.options.map((option) => option.id)).toEqual(['short', 'long']);
    expect(question.allowText).toBe(true);
    expect(question.multiple).toBe(false);
    expect((await client.call('threads.get', { threadId })).status).toBe('waiting');

    // A client that connected after the question, subscribed to nothing: the
    // event never reached it, the method has to.
    const latecomer = await harness.connect();
    const pending = await latecomer.call('questions.list', {});
    expect(pending).toHaveLength(1);
    expect(pending[0]?.id).toBe(question.id);
    expect(pending[0]?.turnId).toBe(question.turnId);
    expect(await latecomer.call('questions.list', { threadId })).toHaveLength(1);
    expect(await latecomer.call('questions.list', { threadId: other.threadId })).toEqual([]);

    const answered = client.next('question.answered', (event) => event.questionId === question.id, 10000);
    await latecomer.call('questions.answer', {
      threadId,
      questionId: question.id,
      optionIds: ['short'],
      text: 'one line please',
    });
    expect((await answered).answer).toEqual({ optionIds: ['short'], text: 'one line please' });
    expect(await latecomer.call('questions.list', {})).toEqual([]);

    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    expect(assistant?.parts[0]).toMatchObject({
      type: 'question',
      questionId: question.id,
      answer: { optionIds: ['short'], text: 'one line please' },
    });
    expect(assistant?.parts[1]).toEqual({ type: 'text', text: 'answered short one line please' });
  });

  test('an answer carries files: the card lists them, the agent reads their paths', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const asked = client.next('question.asked', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, 'question', 10000);
    const question = await asked;
    const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const shot = { kind: 'image' as const, mimeType: 'image/png' as const, data: png, name: 'screen.png' };

    expect(await thrown(client.call('questions.answer', {
      threadId, questionId: question.id, optionIds: [], attachments: [{ ...shot, data: 'data:image/png;base64,abcd' }],
    }))).toThrow('screen.png: the attachment data is not base64');
    expect(await thrown(client.call('questions.answer', {
      threadId, questionId: question.id, optionIds: [], attachments: Array.from({ length: ATTACHMENTS_PER_TURN + 1 }, () => shot),
    }))).toThrow(`at most ${ATTACHMENTS_PER_TURN} attachments`);

    const answered = client.next('question.answered', (event) => event.questionId === question.id, 10000);
    // A file alone answers: the screenshot is the answer.
    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: [], attachments: [shot] });
    const expected: QuestionAnswer = { optionIds: [], attachments: [{ kind: 'image', mimeType: 'image/png', name: 'screen.png', bytes: 70 }] };
    expect((await answered).answer).toEqual(expected);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    // The card keeps the list, never the bytes nor the paths.
    expect(assistant?.parts[0]).toMatchObject({ type: 'question', answer: expected });
    const echoed = assistant?.parts[1];
    expect(echoed?.type === 'text' ? echoed.text : '').toContain('Attached files available on this machine');
    const reference = JSON.parse((echoed?.type === 'text' ? echoed.text : '').split('\n').at(-1)!) as { path: string; bytes: number };
    expect(reference.bytes).toBe(70);
    expect(reference.path.startsWith(harness.dataDir)).toBe(true);
    expect(Buffer.from(await Bun.file(reference.path).arrayBuffer()).toString('base64')).toBe(png);
  });

  test('skipping a blocking question resumes the turn without a user answer', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const asked = client.next('question.asked', request => request.threadId === threadId);
    const { finished } = await startTurn(client, threadId, 'question');
    const question = await asked;
    await client.call('questions.skip', { threadId, questionId: question.id });
    expect((await finished).status).toBe('done');
    expect(await client.call('questions.list', { threadId })).toEqual([]);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.filter(message => message.role === 'user')).toHaveLength(1);
    expect(thread.messages.flatMap(message => message.parts).find(part => part.type === 'question')).toMatchObject({ answer: null });
  });

  test('a question refuses an unknown id, an option nobody offered and an empty answer', async () => {
    const { client, threadId } = await openEchoThread(harness);

    expect(await thrown(client.call('questions.answer', { threadId, questionId: 'qst_nobody', optionIds: ['short'] }))).toThrow(/qst_nobody/);

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, 'question', 10000);
    const question = await asked;

    expect(await thrown(client.call('questions.answer', { threadId, questionId: question.id, optionIds: ['purple'] }))).toThrow(/options/);
    expect(await thrown(client.call('questions.answer', { threadId, questionId: question.id, optionIds: [] }))).toThrow(/option or some text/);
    // Refused and still pending: the card is answerable after a bad try.
    expect(await client.call('questions.list', { threadId })).toHaveLength(1);

    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: ['long'] });
    expect((await finished).status).toBe('done');
  });

  test('a turn stopped while a question waits cancels it', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, 'question', 10000);
    const question = await asked;

    const answered = client.next('question.answered', (event) => event.questionId === question.id, 10000);
    expect((await client.call('turns.stop', { threadId })).stopped).toBe(true);

    expect((await answered).answer).toBeNull();
    expect((await finished).status).toBe('stopped');
    expect(await client.call('questions.list', {})).toEqual([]);
    expect((await client.call('threads.get', { threadId })).status).toBe('idle');
  });

  test('a turn stopped while a permission card is open denies it and the turn really ends', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;
    expect((await client.call('threads.get', { threadId })).status).toBe('waiting');

    // Before the fix this stopped nothing: the driver stayed parked on the
    // card, no turn.finished ever fired and the thread stayed `waiting`.
    const resolved = client.next('permission.resolved', (event) => event.requestId === request.id, 10000);
    expect((await client.call('turns.stop', { threadId })).stopped).toBe(true);

    expect((await resolved).decision).toBe('deny');
    expect((await finished).status).toBe('stopped');
    expect(await client.call('permissions.list', {})).toEqual([]);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.status).toBe('idle');
    // The card's own part is what a reloaded timeline draws: a live one would
    // keep its buttons on a finished turn and answer nobody.
    const cards = thread.messages.flatMap(message => message.parts).filter(part => part.type === 'permission');
    expect(cards).toEqual([expect.objectContaining({ requestId: request.id, decision: 'deny' })]);
  });

  test('Boite closing with a permission card open leaves it unanswered, not denied by the user', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;
    const resolved = client.next('permission.resolved', (event) => event.requestId === request.id, 10000);
    const part = client.next('message.part', (event) => event.part.type === 'permission' && event.part.requestId === request.id && event.part.decision !== null, 10000);
    // Before, the card read "Denied", as if the user had pressed Deny.
    await harness.core.drain();
    expect(await resolved).toMatchObject({ decision: 'deny', unanswered: true });
    expect((await part).part).toMatchObject({ type: 'permission', decision: 'deny', unanswered: true });
    await finished;
    const cards = harness.core.journal.listMessages(threadId).flatMap(message => message.parts).filter(part => part.type === 'permission');
    expect(cards).toEqual([expect.objectContaining({ requestId: request.id, decision: 'deny', unanswered: true })]);
  });

  test('a stopped turn denies its card for the agent, and the card reads unanswered: nobody denied it', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;
    const resolved = client.next('permission.resolved', (event) => event.requestId === request.id, 10000);
    await client.call('turns.stop', { threadId });
    // Before, a stop read as a red Denied the user never chose.
    expect(await resolved).toMatchObject({ decision: 'deny', unanswered: true });
    await finished;
    const cards = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts).filter(part => part.type === 'permission');
    expect(cards).toEqual([{ type: 'permission', requestId: request.id, toolName: 'fake_tool', decision: 'deny', unanswered: true }]);
  });

  test('with two cards open, the one answered settles at once while the other still waits', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const asked: string[] = [];
    client.on('permission.requested', (request) => { if (request.threadId === threadId) asked.push(request.id); });
    const { finished } = await startTurn(client, threadId, '[permission:2]', 10000);
    await waitFor(() => asked.length === 2, 10000);
    const settled = client.next('message.part', (event) => event.part.type === 'permission' && event.part.requestId === asked[0] && event.part.decision !== null, 10000);
    await client.call('permissions.answer', { requestId: asked[0]!, decision: 'allow' });
    // Before, the first card's part stayed waiting until the second was answered too.
    expect((await settled).part).toMatchObject({ decision: 'allow' });
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts).filter(part => part.type === 'permission');
    expect(parts.map(part => part.type === 'permission' ? part.decision : null)).toEqual(['allow', null]);
    await client.call('permissions.answer', { requestId: asked[1]!, decision: 'deny' });
    expect((await finished).status).toBe('done');
  });

  test('Always allow on one card also settles an identical request already waiting', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const asked: string[] = [];
    client.on('permission.requested', (request) => { if (request.threadId === threadId) asked.push(request.id); });
    const { finished } = await startTurn(client, threadId, '[permission:2]', 10000);
    await waitFor(() => asked.length === 2, 10000);
    const other = client.next('permission.resolved', (event) => event.requestId === asked[1], 10000);
    await client.call('permissions.answer', { requestId: asked[0]!, decision: 'allow', always: true });
    // Before, the second card kept waiting for an answer the rule already gave.
    expect((await other).decision).toBe('allow');
    expect((await finished).status).toBe('done');
    expect(await client.call('permissions.list', { threadId })).toEqual([]);
  });

  test('Auto asks nothing, as No limits: the agent runs in its own permissive mode', async () => {
    const { client, threadId } = await openEchoThread(harness);
    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    const asked: string[] = [];
    client.on('permission.requested', (event) => { if (event.threadId === threadId) asked.push(event.id); });
    const { finished } = await startTurn(client, threadId, '[permission]', 10000);
    expect((await finished).status).toBe('done');
    expect(asked).toEqual([]);
  });

  test('Always allow lets the same call run without a card until the mode changes', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 10000);
    const first = await startTurn(client, threadId, '[permission]', 10000);
    const request = await requested;
    expect(await thrown(client.call('permissions.answer', { requestId: request.id, decision: 'deny', always: true }))).toThrow(/always goes with allow/);
    await client.call('permissions.answer', { requestId: request.id, decision: 'allow', always: true });
    expect((await first.finished).status).toBe('done');

    // The same call again: no card, and its part reads Allowed.
    const asked: string[] = [];
    client.on('permission.requested', (event) => { if (event.threadId === threadId) asked.push(event.id); });
    const second = await startTurn(client, threadId, '[permission]', 10000);
    expect((await second.finished).status).toBe('done');
    expect(asked).toEqual([]);
    const { messages } = await client.call('threads.get', { threadId });
    expect(messages.at(-1)?.parts).toEqual([expect.objectContaining({ type: 'permission', decision: 'allow' }), { type: 'text', text: 'allowed' }]);

    // Another mode is another answer: the card comes back.
    await client.call('threads.update', { threadId, permissionMode: 'acceptEdits' });
    await client.call('threads.update', { threadId, permissionMode: 'default' });
    const again = client.next('permission.requested', (event) => event.threadId === threadId, 10000);
    const third = await startTurn(client, threadId, '[permission]', 10000);
    const card = await again;
    await client.call('permissions.answer', { requestId: card.id, decision: 'deny' });
    expect((await third.finished).status).toBe('done');
  });

  test('with two cards open, answering one keeps the thread waiting on the other', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const raised: string[] = [];
    client.on('permission.requested', (request) => {
      if (request.threadId === threadId) raised.push(request.id);
    });
    const { finished } = await startTurn(client, threadId, '[permission:2]', 10000);
    await waitFor(() => raised.length === 2);
    const cards = await client.call('permissions.list', { threadId });
    expect(cards).toHaveLength(2);
    expect((await client.call('threads.get', { threadId })).status).toBe('waiting');

    // Answering the first used to put the thread back to `running` with a card
    // still on screen, so the header said the agent was working on nothing.
    await client.call('permissions.answer', { requestId: cards[0]?.id ?? '', decision: 'allow' });
    expect((await client.call('threads.get', { threadId })).status).toBe('waiting');
    expect(await client.call('permissions.list', { threadId })).toHaveLength(1);

    await client.call('permissions.answer', { requestId: cards[1]?.id ?? '', decision: 'allow' });
    expect((await finished).status).toBe('done');
    expect(await client.call('permissions.list', { threadId })).toEqual([]);
  });

  test('an unsubscribed connection gets thread.updated but no message.delta', async () => {
    const subscriber = await harness.connect();
    const watcher = await harness.connect();
    const { threadId } = await echoThread(harness, subscriber);
    await subscriber.call('threads.subscribe', { threadId });

    const seen: string[] = [];
    watcher.onAny((event) => seen.push(event));

    const { finished } = await startTurn(subscriber, threadId, 'nobody is watching this one closely', 10000);
    await finished;

    expect(seen).toContain('thread.updated');
    expect(seen).not.toContain('message.delta');
    expect(seen).not.toContain('message.started');
  });

  // The spawn directive goes through `cmd /c` on Windows, which a test here
  // does not start; Linux and macOS CI run this one.
  test.skipIf(process.platform === 'win32')('a stop ends a spawn turn without waiting for the child', async () => {
    const { client, threadId } = await openEchoThread(harness);
    const started = client.next('process.started', (record) => record.threadId === threadId, 10000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 10000);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);

    await client.call('turns.start', { threadId, prompt: '[spawn:exec sleep 30]' });
    await started;
    const stoppedAt = Date.now();
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    expect(Date.now() - stoppedAt).toBeLessThan(3000);
    await exited;
    await waitFor(() => harness.core.procs.liveCount(threadId) === 0);
  });

  test('process events reach the connections subscribed to that thread only', async () => {
    const subscriber = await harness.connect();
    const watcher = await harness.connect();
    const { threadId } = await echoThread(harness, subscriber);
    await subscriber.call('threads.subscribe', { threadId });

    const seen: string[] = [];
    watcher.onAny((event) => seen.push(event));

    const exited = subscriber.next('process.exited', (record) => record.threadId === threadId, 10000);
    const { finished } = await startTurn(subscriber, threadId, '[spawn:echo hello]', 15000);
    await exited;
    await finished;

    expect(seen).toContain('thread.updated');
    expect(seen.filter((event) => event.startsWith('process.'))).toEqual([]);
  });

  test('a spawn directive traces the child and appends its output', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const started: RpcEvents['process.started'][] = [];
    let rootPid: number | undefined;
    client.on('process.started', (record) => {
      if (record.threadId === threadId) {
        started.push(record);
        if (record.commandLine?.includes('echo hello')) rootPid = record.pid;
      }
    });
    const exited = client.next('process.exited', (record) => record.threadId === threadId && record.pid === rootPid, 10000);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 15000);

    await client.call('turns.start', { threadId, prompt: '[spawn:echo hello]' });
    const done = await finished;
    expect(done.status).toBe('done');

    // Windows also traces the console process; match the command we spawned by PID.
    const roots = started.filter(record => record.commandLine?.includes('echo hello'));
    expect(roots).toHaveLength(1);
    const root = roots[0]!;
    const exitEvent = await exited;
    expect(exitEvent.pid).toBe(root.pid);
    expect(exitEvent.exitCode).toBe(0);

    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    const text = assistant?.parts.map((part) => (part.type === 'text' ? part.text : '')).join('') ?? '';
    expect(text).toContain('hello');

    await waitFor(() => harness.core.procs.liveCount(threadId) === 0, 10000);
    const trace = await client.call('trace.get', { threadId });
    // Native tracing also reports real descendants. Every captured start must
    // have exactly one completed trace row, with the direct child identified separately.
    const startedPids = started.map(record => record.pid).sort((a, b) => a - b);
    expect(new Set(startedPids).size).toBe(startedPids.length);
    expect(trace.map(record => record.pid).sort((a, b) => a - b)).toEqual(startedPids);
    const rootTrace = trace.find(record => record.pid === root.pid)!;
    expect(trace.filter(record => record.pid === root.pid)).toHaveLength(1);
    for (const record of trace) {
      expect(record.exitedAt).not.toBeNull();
      if (record.pid === root.pid) {
        expect(record.exitCode).toBe(0);
      } else {
        // Native descendants can finish without an available exit status.
        expect(record.exitCode === null || record.exitCode === 0).toBe(true);
      }
      expect(record.parentPid === process.pid || startedPids.includes(record.parentPid ?? -1)).toBe(true);
    }
    // The child wrote `hello` into a pipe, so WriteTransferCount is above zero
    // wherever Job Objects read the counters. Elsewhere the poll path measures
    // nothing and the field stays null.
    if (process.platform === 'win32') {
      expect(rootTrace.ioBytes).toBeGreaterThan(0);
    } else {
      expect(rootTrace.ioBytes).toBeNull();
    }
    expect(exitEvent.ioBytes).toBe(rootTrace.ioBytes);
  });

  test('an error directive fails the turn loudly', async () => {
    const { client, threadId } = await openEchoThread(harness);

    const { finished } = await startTurn(client, threadId, 'this [error] ends it', 10000);
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('echo error requested');
    expect((await client.call('threads.get', { threadId })).status).toBe('error');
  });

  test('a claude account whose login may live outside its files reads unknown and still starts a turn', async () => {
    scriptedClaude(harness);
    // What the shipped macOS and Windows profiles say: the Keychain or Credential Manager may hold the login.
    const os = process.platform === 'win32' ? 'windows' : process.platform === 'darwin' ? 'macos' : 'linux';
    harness.core.providers.require('claude').profiles[os]!.session = [];
    const client = await harness.connect();
    const project = await client.call('projects.add', { path: harness.dataDir, name: 'claude project' });
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'system store' });
    expect(account.status).toBe('unknown');
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'claude', accountId: account.id });
    // Keep the real account check, then answer locally instead of launching the SDK against Bun.
    const restore = setDriver('claude-sdk', { protocol: 'claude-sdk', startTurn: echoDriver.startTurn });
    try {
      await client.call('threads.subscribe', { threadId: thread.id });
      const { finished } = await startTurn(client, thread.id, 'hello');
      expect((await finished).status).toBe('done');
    } finally { restore(); }
  });

  test.skipIf(process.platform === 'darwin' || process.platform === 'win32')('turns.start on a claude account with no login fails with Unavailable', async () => {
    scriptedClaude(harness);
    const client = await harness.connect();
    const project = await client.call('projects.add', { path: harness.dataDir, name: 'claude project' });
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'no login' });
    expect(account.status).toBe('unauthenticated');

    const thread = await client.call('threads.create', {
      projectId: project.id,
      providerId: 'claude',
      accountId: account.id,
    });
    expect(thread.model).toBe('claude-sonnet-5');

    let failure = 'none';
    try {
      await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    } catch (error) {
      failure = (error as Error).message;
    }
    expect(failure).toBe('the account no login is not logged in');
    // The refusal carries the agent's name: the screen says it in its own language rather than this account's.
    let data: unknown;
    try {
      assertDriverRunnable('claude-sdk', harness.core.providers.summary('claude'), harness.core.accounts.require(account.id));
    } catch (error) {
      data = (error as { data?: unknown }).data;
    }
    expect(data).toMatchObject({ providerId: 'claude', providerName: 'Claude' });
  });

  test('a model change resets the effort to the new model default, and an unknown level is refused', async () => {
    scriptedClaude(harness);
    const client = await harness.connect();
    const project = await client.call('projects.add', { path: harness.dataDir, name: 'claude project' });
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'effort seat' });
    const thread = await client.call('threads.create', {
      projectId: project.id,
      providerId: 'claude',
      accountId: account.id,
      effort: 'xhigh',
    });
    expect(thread.effort).toBe('xhigh');

    // Only the model moves: the effort goes back to null, the new model's own default.
    const moved = await client.call('threads.update', { threadId: thread.id, model: 'claude-opus-4-7' });
    expect(moved.model).toBe('claude-opus-4-7');
    expect(moved.effort).toBeNull();

    // The model and a level in the same call: the level is checked against the new model.
    const both = await client.call('threads.update', { threadId: thread.id, model: 'claude-opus-5', effort: 'max' });
    expect(both.effort).toBe('max');

    let failure = 'none';
    try {
      await client.call('threads.update', { threadId: thread.id, model: 'claude-opus-4-7', effort: 'max' });
    } catch (error) {
      failure = (error as Error).message;
    }
    expect(failure).toBe('the model does not offer this reasoning effort');
  });

  test('a finished turn on an unwatched thread marks it unread until markRead', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);

    const { finished } = await startTurn(client, threadId, 'unread please', 10000);
    await finished;

    expect((await client.call('threads.get', { threadId })).unread).toBe(true);
    await client.call('threads.markRead', { threadId });
    expect((await client.call('threads.get', { threadId })).unread).toBe(false);
  });

  test('a desktop-app plugin following a thread is not a reader: its finished turn still reads unread', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    // B.O.T.S subscribes to every thread at work to stream its steps; nobody reads them there.
    const plugin = await connect(harness.url, harness.token, { client: { name: 'plugin', version: 'test' } });
    try {
      await plugin.call('threads.subscribe', { threadId });
      const { finished } = await startTurn(client, threadId, 'followed by a plugin', 10000);
      await finished;
      expect((await client.call('threads.get', { threadId })).unread).toBe(true);

      // A window that has the thread open still reads it as it lands.
      await client.call('threads.markRead', { threadId });
      await client.call('threads.subscribe', { threadId });
      const { finished: again } = await startTurn(client, threadId, 'read in the window', 10000);
      await again;
      expect((await client.call('threads.get', { threadId })).unread).toBe(false);
    } finally {
      plugin.close();
    }
  });

  test('a pin is kept in the journal and survives a restart, and pinning twice is not an update', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    expect((await client.call('threads.get', { threadId })).pinned).toBe(false);

    const updates: boolean[] = [];
    client.on('thread.updated', (summary) => {
      if (summary.id === threadId) updates.push(summary.pinned);
    });
    expect((await client.call('threads.pin', { threadId })).pinned).toBe(true);
    expect((await client.call('threads.pin', { threadId })).pinned).toBe(true);
    expect(updates).toEqual([true]);

    const reopened = harness.core.journal.getThread(threadId);
    expect(reopened?.pinned).toBe(true);

    expect((await client.call('threads.pin', { threadId, pinned: false })).pinned).toBe(false);
    expect((await client.call('threads.list', {})).find((t) => t.id === threadId)?.pinned).toBe(false);
  });

  test('the agent lists its slash commands once, a /command reaches it, and archiving forgets them', async () => {
    const client = await harness.connect();
    const { threadId } = await echoThread(harness, client);
    expect((await client.call('threads.get', { threadId })).commands).toEqual([]);

    const listed: RpcEvents['thread.commands'][] = [];
    client.on('thread.commands', (event) => {
      if (event.threadId === threadId) listed.push(event);
    });

    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: '/shout the echo hears this' });
    expect((await finished).status).toBe('done');

    const shouted = await client.call('threads.get', { threadId });
    expect(shouted.messages[1]?.parts).toEqual([{ type: 'text', text: 'THE ECHO HEARS THIS' }]);
    expect(shouted.commands).toEqual([
      { name: 'shout', description: 'The prompt back in capitals', hint: '<text>' },
      { name: 'whisper', description: 'The prompt back as it came', hint: null },
    ]);

    // The same list on the second turn is no event: the clients only hear a change.
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'plain' });
    expect((await finished).status).toBe('done');
    expect(listed).toHaveLength(1);
    expect(listed[0]?.commands.map((command) => command.name)).toEqual(['shout', 'whisper']);

    await client.call('threads.archive', { threadId });
    expect((await client.call('threads.get', { threadId })).commands).toEqual([]);
  });
});

test('a stopped [process] turn emits no text after the stop', async () => {
  const pids: number[] = [];
  let stopped = false;
  let afterStop = 0;
  let first!: () => void;
  const firstDelta = new Promise<void>((resolve) => { first = resolve; });
  const ctx = {
    thread: { id: 'stop-process', cwd: process.cwd() },
    prompt: '[process][flood:400000000]',
    attachments: [],
    sessionId: null,
    commands: () => {},
    context: () => {},
    spawnChild: (cmd: string, args: string[], options: { cwd: string; env: NodeJS.ProcessEnv }) => {
      const child = spawn(cmd, args, { ...options, stdio: ['pipe', 'pipe', 'pipe'] });
      if (child.pid !== undefined) pids.push(child.pid);
      return child;
    },
    emit: {
      startMessage: () => 'm1',
      part: () => {},
      complete: () => {},
      delta: () => { if (stopped) afterStop += 1; first(); },
    },
  } as unknown as TurnContext;
  const handle = echoDriver.startTurn(ctx);
  await firstDelta;
  stopped = true;
  handle.stop();
  expect((await handle.done).status).toBe('stopped');
  // What the pipe still held when the child was killed has had time to arrive.
  await new Promise((resolve) => setTimeout(resolve, 300));
  for (const pid of pids) { try { process.kill(pid, 0); throw new Error(`echo child ${pid} still runs`); } catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ESRCH') throw error; } }
  expect(afterStop).toBe(0);
});
