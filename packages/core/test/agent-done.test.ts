import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { AGENT_ENV, AGENT_METHODS, DEVICE_METHODS, RpcErrorCode, stateInbox, type ComposerValue } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect, type CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/types.ts';
import { newId } from '../src/ids.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

let h: TestCore;
let client: CoreClient;
let restore: (() => void) | undefined;
beforeEach(async () => {
  h = await startTestCore();
  client = await h.connect();
});
afterEach(async () => {
  restore?.();
  restore = undefined;
  await h.stop();
});

/** An echo agent answering `reply <prompt>`; a prompt with `[hold]` keeps its turn running until `release()`. */
function holdingEcho(): { release: () => void } {
  let release = (): void => {};
  restore = setDriver('echo', {
    protocol: 'echo',
    startTurn(ctx) {
      const id = ctx.emit.startMessage('assistant');
      ctx.emit.part(id, 0, { type: 'text', text: `reply ${ctx.prompt}` });
      ctx.emit.complete(id, 'complete');
      const result: TurnResult = { status: 'done', sessionId: null, usage: null };
      if (!ctx.prompt.includes('[hold]')) return { stop() {}, done: Promise.resolve(result) };
      const done = new Promise<TurnResult>(resolve => { release = () => resolve(result); });
      return { stop: () => release(), done };
    },
  });
  return { release: () => release() };
}

/** A turn held open until `release()`; answers its id. */
async function holdTurn(threadId: string): Promise<string> {
  const turn = await client.call('turns.start', { threadId, prompt: '[hold] answer the question' });
  await waitFor(() => h.core.threads.runner.handles.has(threadId));
  return turn.id;
}

/** The text of the thread's system lines, oldest first. */
function systemLines(threadId: string): string[] {
  return h.core.threads.get(threadId).messages.filter(message => message.role === 'system')
    .flatMap(message => message.parts.map(part => part.type === 'text' ? part.text : ''));
}

/** `boite <args>` as the agent of `threadId`, with the token the core put in its environment. */
async function boite(threadId: string, args: string[]): Promise<{ code: number; out: string; err: string }> {
  let out = '';
  let err = '';
  const code = await runCli(args, {
    out: text => { out += text; },
    err: text => { err += text; },
    env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: h.url, [AGENT_ENV.token]: h.core.agents.tokenFor(threadId) },
    cwd: h.core.threads.require(threadId).cwd,
  });
  return { code, out, err };
}

async function refusal(call: Promise<unknown>): Promise<{ code: number; message: string; data: Record<string, unknown> }> {
  try {
    await call;
  } catch (error) {
    const failure = (error as { rpc: { code: number; message: string; data: Record<string, unknown> } }).rpc;
    return { code: failure.code, message: failure.message, data: failure.data };
  }
  throw new Error('the call was expected to be refused');
}

describe('agent.done', () => {
  test('is the agent\'s own and nobody else\'s', () => {
    expect(AGENT_METHODS.has('agent.done')).toBe(true);
    expect(DEVICE_METHODS.has('agent.done')).toBe(false);
  });

  test('during a turn it answers turn-end; an answer nobody read holds Done, listed in Activity, until the user reads it', async () => {
    const { release } = holdingEcho();
    const { threadId } = await echoThread(h, client);
    const turnId = await holdTurn(threadId);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId })).toEqual({ threadId, when: 'turn-end' });
    } finally { agent.close(); }
    // Nothing is put away under the running turn.
    expect(h.core.threads.require(threadId)).toMatchObject({ archived: false });
    expect(h.core.threads.agentDone.pending(threadId)).toBe(true);

    release();
    await waitFor(() => h.core.journal.getTurn(turnId)?.finishedAt != null);
    // Nobody watched the answer land: the thread stays, held for the user's read, and Activity lists it.
    await waitFor(() => h.core.threads.require(threadId).agentDoneAt != null);
    expect(h.core.threads.require(threadId)).toMatchObject({ archived: false, unread: true });
    expect(stateInbox(h.core.threads.list({}), [], [], () => null).find(row => row.threadId === threadId)).toMatchObject({ kind: 'done', section: 'updates' });

    await client.call('threads.markRead', { threadId });
    await waitFor(() => h.core.threads.require(threadId).archived);
    const done = h.core.threads.require(threadId);
    expect(done.doneAt).toBeNumber();
    expect(done.doneAt!).toBeGreaterThanOrEqual(h.core.journal.getTurn(turnId)!.finishedAt!);
    expect(h.core.threads.agentDone.pending(threadId)).toBe(false);
    expect(systemLines(threadId).at(-1)).toBe('Put in Done by its agent.');
    // The agent's answer was written before the thread went.
    const answer = h.core.threads.get(threadId).messages.filter(message => message.role === 'assistant').at(-1)?.parts[0];
    expect(answer?.type === 'text' ? answer.text : '').toContain('answer the question');
  });

  test('a turn that starts before the user reads takes the held Done back', async () => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    await client.call('turns.start', { threadId, prompt: 'first answer' });
    await waitFor(() => h.core.threads.require(threadId).status === 'idle' && h.core.threads.require(threadId).unread);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId })).toEqual({ threadId, when: 'read' });
    } finally { agent.close(); }
    await waitFor(() => h.core.threads.require(threadId).agentDoneAt != null);

    await client.call('turns.start', { threadId, prompt: 'one more thing' });
    await waitFor(() => h.core.threads.require(threadId).status === 'idle' && h.core.threads.require(threadId).agentDoneAt == null);
    await client.call('threads.markRead', { threadId });
    expect(h.core.threads.require(threadId)).toMatchObject({ archived: false, unread: false });
    expect(stateInbox(h.core.threads.list({}), [], [], () => null).some(row => row.threadId === threadId)).toBe(false);
  });

  test('a restore asked on a thread still open drops the held Done, so the next read leaves it open', async () => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    await client.call('turns.start', { threadId, prompt: 'first answer' });
    await waitFor(() => h.core.threads.require(threadId).status === 'idle' && h.core.threads.require(threadId).unread);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId })).toEqual({ threadId, when: 'read' });
    } finally { agent.close(); }
    await waitFor(() => h.core.threads.require(threadId).agentDoneAt != null);
    await client.call('threads.archive', { threadId, archived: false });
    expect(h.core.threads.require(threadId).agentDoneAt ?? null).toBeNull();
    await client.call('threads.markRead', { threadId });
    await new Promise(resolve => setImmediate(resolve));
    expect(h.core.threads.require(threadId)).toMatchObject({ archived: false, unread: false });
  });

  test('a held Done whose answer is already read, as after a crash between the read and the archive, lands on the next read', async () => {
    const { threadId } = await echoThread(h, client);
    h.core.journal.putThread({ ...h.core.journal.getThread(threadId)!, unread: false, agentDoneAt: Date.now() });
    await client.call('threads.markRead', { threadId });
    await waitFor(() => h.core.threads.require(threadId).archived);
  });

  test('with now, an answer nobody read does not hold Done: the thread goes at the turn\'s end', async () => {
    const { release } = holdingEcho();
    const { threadId } = await echoThread(h, client);
    const turnId = await holdTurn(threadId);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId, now: true })).toEqual({ threadId, when: 'turn-end' });
      // A plain request later in the same turn does not take the `now` back.
      expect(await agent.call('agent.done', { threadId })).toEqual({ threadId, when: 'turn-end' });
    } finally { agent.close(); }
    expect(h.core.threads.require(threadId).archived).toBe(false);
    release();
    await waitFor(() => h.core.journal.getTurn(turnId)?.finishedAt != null);
    await waitFor(() => h.core.threads.require(threadId).archived);
    const done = h.core.threads.require(threadId);
    const finishedAt = h.core.journal.getTurn(turnId)!.finishedAt!;
    // Nobody read the answer, and Done did not wait for that read.
    expect(done.unread).toBe(true);
    expect(done.agentDoneAt ?? null).toBeNull();
    expect(done.doneAt).toBeNumber();
    expect(done.doneAt!).toBeGreaterThanOrEqual(finishedAt);
    expect(systemLines(threadId).at(-1)).toBe('Put in Done by its agent.');
    expect(stateInbox(h.core.threads.list({}), [], [], () => null).some(row => row.threadId === threadId)).toBe(false);
  });

  test('with now, an idle unread thread goes to Done at once instead of waiting for the read', async () => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    await client.call('turns.start', { threadId, prompt: 'first answer' });
    await waitFor(() => h.core.threads.require(threadId).status === 'idle' && h.core.threads.require(threadId).unread);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId, now: true })).toEqual({ threadId, when: 'done' });
    } finally { agent.close(); }
    await waitFor(() => h.core.threads.require(threadId).archived);
    expect(h.core.threads.require(threadId).doneAt).toBeNumber();
  });

  test('on an idle thread it puts the thread in Done at once', async () => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId })).toEqual({ threadId, when: 'done' });
    } finally { agent.close(); }
    expect(h.core.threads.require(threadId)).toMatchObject({ archived: true, doneAt: expect.any(Number) });
    expect(systemLines(threadId).at(-1)).toBe('Put in Done by its agent.');
  });

  test.each(['queued', 'unsent'] as const)('an idle thread with %s input refuses Done before reporting success', async input => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    if (input === 'queued') {
      const value: ComposerValue = { input: { text: '', attachments: [], paused: true, queued: [{ id: 'before-done', text: 'One more thing', attachments: [] }] } };
      await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0, value });
    } else h.core.threads.focus.set('typing-device', null, [threadId]);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      const failure = await refusal(agent.call('agent.done', { threadId }));
      expect(failure.code).toBe(RpcErrorCode.Refused);
      expect(failure.message).toContain(input === 'queued' ? 'waits to be sent' : 'unsent input');
    } finally { agent.close(); }
    expect(h.core.threads.require(threadId).archived).toBe(false);
    expect(h.core.threads.agentDone.pending(threadId)).toBe(false);
    expect(systemLines(threadId)).not.toContain('Put in Done by its agent.');
  });

  test('is refused for a sub-thread, which stays open', async () => {
    holdingEcho();
    const { threadId } = await echoThread(h, client);
    const parent = h.core.threads.require(threadId);
    const child = h.core.threads.create({ projectId: parent.projectId!, providerId: 'echo', accountId: parent.accountId, title: 'child', cwd: parent.cwd }, { id: newId('thr_'), branch: null, parentThreadId: threadId });
    const agent = await connect(h.url, h.core.agents.tokenFor(child.id));
    try {
      const refused = await refusal(agent.call('agent.done', { threadId: child.id }));
      expect(refused.code).toBe(RpcErrorCode.Refused);
      expect(refused.data).toMatchObject({ field: 'threadId', expected: 'a top-level thread' });
    } finally { agent.close(); }
    expect(h.core.threads.require(child.id).archived).toBe(false);
    expect(h.core.threads.agentDone.pending(child.id)).toBe(false);
  });

  test('a user message queued during the turn keeps the thread open, with a line saying why', async () => {
    const { release } = holdingEcho();
    const { threadId } = await echoThread(h, client);
    const turnId = await holdTurn(threadId);
    const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
    try {
      expect(await agent.call('agent.done', { threadId })).toMatchObject({ when: 'turn-end' });
    } finally { agent.close(); }
    // The user writes again before the agent's turn ends.
    const value: ComposerValue = { input: { text: '', attachments: [], paused: false, queued: [{ id: 'after-done', text: 'One more thing', attachments: [] }] } };
    await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0, value });
    release();
    await waitFor(() => h.core.journal.getTurn(turnId)?.finishedAt != null);
    await waitFor(() => systemLines(threadId).includes('The agent asked to put this thread in Done; it stays open: the user wrote a message that waits to be sent'));
    await waitFor(() => h.core.journal.listMessages(threadId).some(message => message.role === 'user' && message.parts.some(part => part.type === 'text' && part.text === 'One more thing')));
    await waitFor(() => h.core.threads.require(threadId).status === 'idle');
    expect(h.core.threads.require(threadId).archived).toBe(false);
    expect(h.core.threads.require(threadId).doneAt ?? null).toBeNull();
    expect(h.core.threads.agentDone.pending(threadId)).toBe(false);
  });
});

describe('boite thread done', () => {
  test('with no id, an agent puts its own thread in Done through agent.done', async () => {
    const { release } = holdingEcho();
    const { threadId } = await echoThread(h, client);
    const turnId = await holdTurn(threadId);
    const busy = await boite(threadId, ['thread', 'done']);
    expect(busy.err).toBe('');
    expect(busy.code).toBe(0);
    expect(busy.out.trim()).toBe('This thread goes to Done when this turn ends, or once the user has read your answer if they have not yet; the user can restore it.');
    expect(h.core.threads.agentDone.pending(threadId)).toBe(true);
    release();
    await waitFor(() => h.core.journal.getTurn(turnId)?.finishedAt != null);
    await waitFor(() => h.core.threads.require(threadId).agentDoneAt != null);
    await client.call('threads.markRead', { threadId });
    await waitFor(() => h.core.threads.require(threadId).archived);
    expect(systemLines(threadId).at(-1)).toBe('Put in Done by its agent.');

    const closing = (await echoThread(h, client, 'closing thread')).threadId;
    // --now names no other thread: the user's read guards every thread but the agent's own.
    const elsewhere = await boite(closing, ['thread', 'done', threadId, '--now']);
    expect(elsewhere.code).not.toBe(0);
    expect(elsewhere.err).toContain('--now is for an agent\'s own thread');
    const closingTurn = await holdTurn(closing);
    const asked = await boite(closing, ['thread', 'done', '--now']);
    expect(asked.code).toBe(0);
    expect(asked.out.trim()).toBe('This thread goes to Done when this turn ends, read or not; the user can restore it.');
    release();
    await waitFor(() => h.core.journal.getTurn(closingTurn)?.finishedAt != null);
    await waitFor(() => h.core.threads.require(closing).archived);
    expect(h.core.threads.require(closing).unread).toBe(true);

    const other = (await echoThread(h, client, 'idle thread')).threadId;
    const idle = await boite(other, ['thread', 'done', '--json']);
    expect(idle.code).toBe(0);
    expect(JSON.parse(idle.out)).toEqual({ threadId: other, when: 'done' });
    expect(h.core.threads.require(other)).toMatchObject({ archived: true, doneAt: expect.any(Number) });
  });
});
