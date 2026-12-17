import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { HostAccessCard, MessagePart, RpcEvents } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { makeAgent, scripted } from './agent-fixture.ts';
import { fakeAgentsSocket, type FakeAgentsSocket } from './fake-agents-socket.ts';
import { echoThread, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

// Host access on approval against a fake agents socket: who may ask, the grant's stream into the journal, and every way it closes.
let h: TestCore;
let client: CoreClient;
let fake: FakeAgentsSocket;
let dataDir: string;
let restore: (() => void) | undefined;
let prompts: Map<string, string[]>;
const socketBefore = process.env.BOITEOS_AGENTS_SOCKET;
beforeEach(async () => {
  fake = await fakeAgentsSocket();
  // Never the machine's own socket: every test speaks to its fake.
  process.env.BOITEOS_AGENTS_SOCKET = fake.path;
  dataDir = mkdtempSync(join(tmpdir(), 'boite-host-'));
  h = await startTestCore({ dataDir });
  client = await h.connect();
  const driver = scripted(() => ({ text: 'Noted.' }));
  restore = driver.restore;
  prompts = driver.prompts;
});
afterEach(async () => {
  restore?.(); restore = undefined;
  await h.stop();
  await fake.close();
  await removeDir(dataDir);
  if (socketBefore === undefined) delete process.env.BOITEOS_AGENTS_SOCKET;
  else process.env.BOITEOS_AGENTS_SOCKET = socketBefore;
});

async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  await Bun.sleep(5);
  return { code, out, err };
}

const told = (threadId: string, text: string) => (prompts.get(threadId) ?? []).some(prompt => prompt.includes(text));
const hostEvents = () => (h.core.journal.db.query("SELECT type FROM events WHERE type LIKE 'host.%' ORDER BY id").all() as { type: string }[]).map(row => row.type);

async function cardPart(threadId: string): Promise<Extract<MessagePart, { type: 'host-access' }>> {
  const thread = await client.call('threads.get', { threadId });
  const parts = thread.messages.flatMap(message => message.parts).filter((part): part is Extract<MessagePart, { type: 'host-access' }> => part.type === 'host-access');
  return parts.at(-1)!;
}

/** A mochi allowed to ask, its request granted for 15 minutes from the owner's app. */
async function granted(): Promise<{ threadId: string; card: HostAccessCard }> {
  const { threadId } = await makeAgent(h, client, { hostAccess: true });
  const { requestId } = await client.call('host.request', { threadId, reason: 'The data disk is full' });
  const { access } = await client.call('host.answer', { threadId, requestId, decision: 'grant' });
  await waitFor(() => told(threadId, 'Host access granted (h1) for 15 min'));
  return { threadId, card: access };
}

test('a request is refused, one condition per line, without the flag, from a subagent, an entrusted or ordinary conversation, or with no agents socket', async () => {
  const { agent, threadId } = await makeAgent(h, client);
  expect(await thrown(h.core.host.request({ threadId, reason: 'The disk is full' }))).toThrow('Ada may not ask; the owner turns on "May ask for access to this machine" in its settings');
  const current = h.core.workforce.records.get('profile', agent.id);
  await client.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...current, hostAccess: true } });

  const thread = h.core.journal.getThread(threadId)!;
  h.core.journal.putThread({ ...thread, id: 'child', parentThreadId: threadId });
  expect(await thrown(h.core.host.request({ threadId: 'child', reason: 'The disk is full' }))).toThrow('a subagent never asks');

  const { threadId: ordinary } = await echoThread(h, client);
  expect(await thrown(h.core.host.request({ threadId: ordinary, reason: 'The disk is full' }))).toThrow('only a mochi asks, from its own conversation');
  await client.call('agents.entrust', { threadId: ordinary, agentId: agent.id });
  expect(await thrown(h.core.host.request({ threadId: ordinary, reason: 'The disk is full' }))).toThrow('only a mochi asks, from its own conversation');

  expect(await thrown(h.core.host.request({ threadId, reason: 'line one\nline two' }))).toThrow('reason: expected 1 to 500 printable characters');
  expect(await thrown(h.core.host.request({ threadId, reason: 'The disk is full', minutes: 45 as 15 }))).toThrow('minutes: expected one of 15, 30, 60');
  process.env.BOITEOS_AGENTS_SOCKET = join(dataDir, 'no-such.sock');
  expect(await thrown(h.core.host.request({ threadId, reason: 'The disk is full' }))).toThrow('this machine has no agents socket');
  process.env.BOITEOS_AGENTS_SOCKET = fake.path;
  expect(fake.received).toEqual([]);

  fake.refuse('open-request', 'a request was refused less than 10 minutes ago');
  expect(await thrown(h.core.host.request({ threadId, reason: 'The disk is full' }))).toThrow('the machine refused: a request was refused less than 10 minutes ago');
  await h.core.host.request({ threadId, reason: 'The disk is full' });
  expect(await thrown(h.core.host.request({ threadId, reason: 'Again' }))).toThrow('this conversation already has a request pending (h1)');
});

test('a request draws the card with osd\'s facts; the grant follows the stream, and each run and exit reaches the journal, the card and the event', async () => {
  const updates: RpcEvents['host.updated'][] = [];
  client.on('host.updated', event => updates.push(event));
  const { threadId } = await makeAgent(h, client, { hostAccess: true });
  const asked = await cli(['host', 'request', 'The data disk is full; clear old journals', '--for', '30'], threadId);
  expect(asked.out).toContain('the answer arrives as a message');
  const pending = await cardPart(threadId);
  expect(pending).toMatchObject({ status: 'pending', hostId: 'h1', suggestedMinutes: 30, reason: 'The data disk is full; clear old journals', facts: { project: 'ops', uid: 1000, diskUsedPercent: 97, diskFreeBytes: 1_048_576, alerts: ['disk almost full'], alertsMore: 3, session: 'a12' }, grant: null });
  expect(fake.received[0]).toEqual({ do: 'open-request', boite_thread: threadId, minutes: 30, reason: 'The data disk is full; clear old journals' });
  expect((await cli(['host', 'status'], threadId)).out).toContain('h1 pending until');

  await client.call('host.answer', { threadId, requestId: pending.requestId, decision: 'grant', minutes: 15 });
  await waitFor(() => told(threadId, 'Host access granted (h1) for 15 min, until ') && told(threadId, 'Run each command with: os host run -- <cmd>.'));
  expect(fake.followers()).toEqual(['h1']);
  fake.line('h1', { ev: 'run', n: 1, argv: ['journalctl', '--vacuum-size=200M'], cwd: '/', at_unix_ms: 1_000 });
  await waitFor(() => fake.acks('h1').includes(1));
  fake.line('h1', { ev: 'exit', n: 1, code: 0, ms: 412, out_bytes: 12, out_sha256: 'x', tail: `${'a'.repeat(3000)}done` });
  fake.line('h1', { ev: 'run', n: 2, argv: ['false'], cwd: '/var', at_unix_ms: 2_000 });
  await waitFor(() => fake.acks('h1').includes(2));
  fake.line('h1', { ev: 'exit', n: 2, code: 1, ms: 3, tail: '' });
  await waitFor(() => h.core.host.status(threadId)?.grant?.commands[1]?.code === 1);
  const open = await cardPart(threadId);
  expect(open.status).toBe('open');
  expect(open.grant!.commands).toEqual([
    { n: 1, argv: ['journalctl', '--vacuum-size=200M'], cwd: '/', atUnixMs: 1_000, code: 0, ms: 412, tail: `${'a'.repeat(1996)}done` },
    { n: 2, argv: ['false'], cwd: '/var', atUnixMs: 2_000, code: 1, ms: 3, tail: '' },
  ]);
  expect(hostEvents()).toEqual(['host.request', 'host.grant', 'host.run', 'host.exit', 'host.run', 'host.exit']);
  await waitFor(() => updates.at(-1)?.grant?.commands[1]?.code === 1);
  expect(updates.map(update => update.status)).toEqual(['pending', 'open', 'open', 'open', 'open', 'open']);

  // The owner closes it: revoke, and the stream's close line brings osd's report.
  const closed = await client.call('host.close', { threadId });
  expect(closed.closed).toBe(true);
  expect(fake.received.map(line => line.do)).toEqual(['open-request', 'grant', 'follow', 'revoke']);
  await waitFor(() => told(threadId, 'Host access closed (h1): revoked. 2 commands, 1 failed.'));
  expect((await cardPart(threadId)).grant!.closed).toEqual({ reason: 'revoked', report: { changed: ['modified /root/.ssh/authorized_keys'], commands: 1, failed: 0, freeBytesBefore: null, freeBytesAfter: null } });
  expect(h.core.host.status(threadId)).toBeNull();
  expect(hostEvents().at(-1)).toBe('host.close');
  expect(updates.at(-1)).toMatchObject({ status: 'closed' });
});

test('a run line is acked only once its command is in the journal, and never when storing it failed', async () => {
  const { threadId } = await granted();
  const runStored = (n: number) => (h.core.journal.db.query("SELECT payload FROM events WHERE type = 'host.run'").all() as { payload: string }[])
    .some(row => (JSON.parse(row.payload) as { n?: number }).n === n);
  const storedAtAck: Array<[number, boolean]> = [];
  fake.onAck = (_id, n) => storedAtAck.push([n, runStored(n)]);
  fake.line('h1', { ev: 'run', n: 1, argv: ['df', '-h', '/'], cwd: '/', at_unix_ms: 1_000 });
  await waitFor(() => fake.acks('h1').includes(1));
  expect(storedAtAck).toEqual([[1, true]]);
  fake.line('h1', { ev: 'exit', n: 1, code: 0, ms: 5, tail: 'ok' });
  await waitFor(() => h.core.host.status(threadId)?.grant?.commands[0]?.code === 0);

  // The journal refuses the next run line: no ack, so osd never starts it, and the card does not show it.
  const journal = h.core.journal;
  const append = journal.append.bind(journal);
  journal.append = ((event, apply) => {
    if (event.type === 'host.run') throw new Error('database or disk is full');
    return append(event, apply);
  }) as typeof journal.append;
  try {
    fake.line('h1', { ev: 'run', n: 2, argv: ['rm', '-rf', '/var/log/journal'], cwd: '/', at_unix_ms: 2_000 });
    await Bun.sleep(300);
  } finally { journal.append = append; }
  expect(fake.acks('h1')).toEqual([1]);
  expect(runStored(2)).toBe(false);
  expect(() => fake.line('h1', { ev: 'exit', n: 2, code: 0, ms: 1, tail: '' })).toThrow('its run line was not acked');
  expect(h.core.host.status(threadId)?.grant?.commands.map(command => command.n)).toEqual([1]);
  expect(fake.followers()).toEqual(['h1']);

  // The next run stores and is acked again.
  fake.line('h1', { ev: 'run', n: 3, argv: ['df', '-h', '/'], cwd: '/', at_unix_ms: 3_000 });
  await waitFor(() => fake.acks('h1').includes(3));
  expect(storedAtAck).toEqual([[1, true], [3, true]]);
});

test('a revoke the machine refuses keeps the grant open with the reason, answers closed false and tells the agent nothing', async () => {
  const { threadId, card } = await granted();
  fake.refuse('revoke', 'the grant table is locked');
  const result = await client.call('host.close', { threadId, requestId: card.requestId });
  expect(result.closed).toBe(false);
  expect(result.reason).toContain('the machine refused: the grant table is locked');
  expect(h.core.host.status(threadId)).toMatchObject({ status: 'open', grant: { closeError: result.reason } });
  expect(await cardPart(threadId)).toMatchObject({ status: 'open', grant: { closeError: result.reason } });
  expect(hostEvents().at(-1)).toBe('host.close_failed');

  // The agent's own close says the same, not that the grant is gone.
  fake.refuse('revoke', 'the grant table is locked');
  const byAgent = await cli(['host', 'close'], threadId);
  expect(byAgent.out).toContain('not closed: host access: the machine refused: the grant table is locked');
  expect(byAgent.out).not.toContain('nothing to close');
  await Bun.sleep(50);
  expect(told(threadId, 'Host access closed')).toBe(false);

  // osd's close line ends it, and the error goes with the open state.
  fake.line('h1', { ev: 'close', reason: 'expired', report: null });
  await waitFor(() => told(threadId, 'Host access closed (h1): expired. 0 commands, 0 failed.'));
  const closed = await cardPart(threadId);
  expect(closed.status).toBe('closed');
  expect(closed.grant!.closed).toEqual({ reason: 'expired', report: null });
  expect(closed.grant!.closeError).toBeUndefined();
});

test('the agent closes its own grant from the CLI, and a stream that ends with no close line closes the grant on both sides', async () => {
  const first = await granted();
  expect((await cli(['host', 'close'], first.threadId)).out).toContain('closed: h1 closed');
  await waitFor(() => told(first.threadId, 'Host access closed (h1): revoked. 0 commands, 0 failed.'));
  // The agent closes only its own conversation's.
  expect((await cli(['host', 'close', 'thr_other'], first.threadId)).err).toContain('boite host close takes no arguments');

  const { requestId } = await client.call('host.request', { threadId: first.threadId, reason: 'Still full' });
  await client.call('host.answer', { threadId: first.threadId, requestId, decision: 'grant', minutes: 30 });
  await waitFor(() => fake.followers().includes('h2'));
  fake.drop('h2');
  await waitFor(() => told(first.threadId, 'Host access closed (h2): stream_ended. 0 commands, 0 failed.'));
  expect((await cardPart(first.threadId)).grant!.closed).toEqual({ reason: 'stream_ended', report: null });
  await waitFor(() => fake.received.filter(line => line.do === 'revoke' && line.id === 'h2').length === 1);
});

test('a refusal folds the card and tells the agent; a request nobody answers expires', async () => {
  const { threadId } = await makeAgent(h, client, { hostAccess: true });
  const { requestId } = await client.call('host.request', { threadId, reason: 'The disk is full' });
  await client.call('host.answer', { threadId, requestId, decision: 'deny' });
  await waitFor(() => told(threadId, 'Host access refused (h1). Do not ask again for the same reason.'));
  expect((await cardPart(threadId)).status).toBe('denied');
  expect(await thrown(client.call('host.answer', { threadId, requestId, decision: 'grant' }))).toThrow(`no pending request ${requestId}`);

  h.core.host.pendingMs = 50;
  await client.call('host.request', { threadId, reason: 'The disk is full again' });
  await waitFor(() => told(threadId, 'Host access request expired (h2)'));
  expect((await cardPart(threadId)).status).toBe('expired');
  expect(fake.received.map(line => line.do)).toEqual(['open-request', 'deny', 'open-request']);
});

test('a core that restarts with a grant still open revokes it and closes the card; a pending one waits again', async () => {
  const { threadId } = await granted();
  await h.stop();
  h = await startTestCore({ dataDir });
  client = await h.connect();
  await waitFor(() => told(threadId, 'Host access closed (h1): core_restart. 0 commands, 0 failed.'));
  expect((await cardPart(threadId)).grant!.closed).toEqual({ reason: 'core_restart', report: null });
  await waitFor(() => fake.received.some(line => line.do === 'revoke' && line.id === 'h1'));

  const { requestId } = await client.call('host.request', { threadId, reason: 'Again' });
  await h.stop();
  h = await startTestCore({ dataDir });
  client = await h.connect();
  expect(h.core.host.status(threadId)).toMatchObject({ requestId, status: 'pending' });
  expect((await client.call('host.list', {})).access.map(card => card.requestId)).toEqual([requestId]);
});
