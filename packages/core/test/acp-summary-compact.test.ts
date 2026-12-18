import { writeFileSync } from 'node:fs';
import { afterEach, beforeEach, expect, test } from 'bun:test';
import type { MessagePart } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { AUTO_COMPACT } from '../src/threads/auto-compact.ts';
import { NO_SUMMARY } from '../src/threads/summary-compact.ts';
import { startTurn, waitFor } from './harness.ts';
import { acpThread, closeAcpCore, fakeLog, harness, logFile, startCore } from './acp-fixture.ts';

// The fake ACP agent lists `fake-report` and `fake-ping`, no `compact`: Antigravity's case.
const saved = { ...AUTO_COMPACT };
beforeEach(() => { AUTO_COMPACT.settleMs = 20; });
afterEach(async () => {
  Object.assign(AUTO_COMPACT, saved);
  await closeAcpCore();
});

async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const { finished } = await startTurn(client, threadId, prompt, 20_000);
  expect((await finished).status).toBe('done');
}

function answerOf(thread: { messages: { parts: MessagePart[] }[] }): string {
  const part = thread.messages.at(-1)?.parts.find(p => p.type === 'text');
  return part?.type === 'text' ? part.text : '';
}

test('an ACP agent without /compact is compacted by a summary that looks native and seeds its next session', async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  const threadId = await acpThread(client);
  await runTurn(client, threadId, 'remember the word apricot');
  const before = await client.call('threads.get', { threadId });
  expect(before.commands.map(c => c.name)).not.toContain('compact');

  // A value the agent repeats in its summary is masked there as in any message.
  harness!.core.secrets.masks.add(`thread:${threadId}`, 'test:summary', 'FRUIT_KEY', new TextEncoder().encode('the word apricot'));
  const capabilities = await client.call('threads.capabilities', { threadId });
  expect(capabilities.compaction.available).toBe(true);
  const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact', 20_000);
  await client.call('threads.compact', { threadId });
  expect(await compacted).toMatchObject({ status: 'done' });
  expect(fakeLog()).toContain('summary requested');

  const thread = await client.call('threads.get', { threadId });
  const compactTurn = thread.turns.find(t => t.execution?.operation === 'compact')!;
  const shown = thread.messages.filter(m => m.turnId === compactTurn.id);
  // The user's command and the divider, as a native compaction leaves them: no answer, thought or tool card.
  expect(shown.flatMap(m => m.parts.map(p => p.type))).toEqual(['text', 'compaction']);
  const divider = shown.flatMap(m => m.parts).find(p => p.type === 'compaction');
  expect(divider).toMatchObject({ trigger: 'manual', postTokens: null, summary: 'Summary: remember •••• (FRUIT_KEY)' });
  // The summary rides on the divider, which draws only the counts.
  const visible = JSON.stringify(thread.messages.map(m => ({ ...m, parts: m.parts.filter(p => p.type !== 'compaction') })));
  for (const hidden of ['weighing what to keep', 'Let me look first.', 'summary-peek', 'Summary: ']) expect(visible).not.toContain(hidden);
  // The session the summary replaced is gone; the meter waits for the next one.
  expect(thread.sessionId).toBeNull();
  expect(thread.sessionGeneration).toBe((before.sessionGeneration ?? 0) + 1);
  expect(thread.context?.pending).toBe(true);
  await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);

  await runTurn(client, threadId, 'second message');
  const after = await client.call('threads.get', { threadId });
  expect(after.sessionId).toMatch(/^acp-fake-/);
  expect(after.sessionId).not.toBe(before.sessionId);
  // The fake answers with the prompt it got: the summary, and none of the messages it replaced.
  const text = answerOf(after);
  expect(text).toContain('<conversation-summary>\nSummary: remember •••• (FRUIT_KEY)\n</conversation-summary>');
  expect(text).not.toContain('<conversation-history>');
  expect(text).toContain('second message');

  // A fork taken at the divider carries the summary, not the messages it replaced.
  const fork = await client.call('threads.fork', { threadId, messageId: shown.at(-1)!.id });
  await runTurn(client, fork.id, 'in the fork');
  const forked = answerOf(await client.call('threads.get', { threadId: fork.id }));
  expect(forked).toContain('<conversation-summary>\nSummary: remember •••• (FRUIT_KEY)\n</conversation-summary>');
  expect(forked).not.toContain('[user, complete]\nremember the word');

  client.close();
});

test('the token limit compacts an ACP agent without /compact by itself', async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  await client.call('settings.set', { autoCompact: { tokens: null, moments: ['turn-end'] } });
  const threadId = await acpThread(client);
  const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact', 20_000);
  await runTurn(client, threadId, 'first message');
  expect(await compacted).toMatchObject({ status: 'done', execution: { automatic: true } });
  const thread = await client.call('threads.get', { threadId });
  expect(thread.messages.flatMap(m => m.parts).find(p => p.type === 'compaction')).toMatchObject({ trigger: 'auto' });
  expect(thread.sessionId).toBeNull();
  client.close();
});

test('an answer without a summary compacts nothing and says so', async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  const threadId = await acpThread(client);
  await runTurn(client, threadId, 'remember the word apricot');
  const before = await client.call('threads.get', { threadId });
  writeFileSync(`${logFile}.no-summary`, '');
  const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact', 20_000);
  await client.call('threads.compact', { threadId });
  expect(await compacted).toMatchObject({ status: 'error', error: NO_SUMMARY });
  const thread = await client.call('threads.get', { threadId });
  expect(thread.sessionId).toBe(before.sessionId);
  expect(thread.sessionGeneration ?? 0).toBe(before.sessionGeneration ?? 0);
  expect(thread.messages.flatMap(m => m.parts).some(p => p.type === 'compaction')).toBe(false);
  client.close();
});

for (const switched of [false, true]) test(`a summary whose settlement failed and was stopped${switched ? ' after an account switch' : ''} cleans up nothing`, async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  const threadId = await acpThread(client);
  const second = await client.call('accounts.add', { providerId: 'acp-fake', label: 'Second fake', useDefaultLocation: true });
  await runTurn(client, threadId, 'remember the word apricot');
  const { core } = harness!;
  const before = core.threads.require(threadId);
  // The switch writes the generation the failed write would have: only the commit tells them apart.
  const cleanups: string[] = [];
  const release = core.threads.releaseAgent.bind(core.threads);
  core.threads.releaseAgent = id => { if (id === threadId && new Error().stack?.includes('summary-compact')) cleanups.push(id); release(id); };
  const admit = core.journal.admitThread.bind(core.journal);
  const failed = Promise.withResolvers<void>();
  const retried = Promise.withResolvers<void>();
  let injected = false;
  let compactId: string | undefined;
  // Roll back the staged summary, then keep rejecting completion until Stop wins.
  // An account switch can change the session while persistence retries.
  core.journal.admitThread = thread => {
    if (thread.id !== threadId || thread.status !== 'idle') return admit(thread);
    if (!injected && thread.sessionId !== null) return admit(thread);
    if (compactId && core.journal.getTurn(compactId)?.status !== 'done') return admit(thread);
    if (injected) retried.resolve();
    else failed.resolve();
    injected = true;
    throw new Error('injected settlement failure');
  };
  try {
    const compacted = client.next('turn.finished', t => t.threadId === threadId && t.execution?.operation === 'compact', 20_000);
    compactId = (await client.call('threads.compact', { threadId })).id;
    await failed.promise;
    if (switched) expect((await client.call('threads.update', { threadId, accountId: second.id })).sessionGeneration).toBe((before.sessionGeneration ?? 0) + 1);
    await retried.promise;
    expect((await client.call('turns.stop', { threadId })).stopped).toBe(true);
    expect((await compacted).status).toBe('stopped');
  } finally {
    core.journal.admitThread = admit;
    core.threads.releaseAgent = release;
  }
  expect(cleanups).toEqual([]);
  const thread = await client.call('threads.get', { threadId });
  if (!switched) expect(thread.sessionId).toBe(before.sessionId);
  expect(thread.messages.flatMap(m => m.parts).some(p => p.type === 'compaction')).toBe(false);
  client.close();
});
