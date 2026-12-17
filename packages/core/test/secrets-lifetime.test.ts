import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { SECRET_HOUR_TTL_MS, type SecretHeld } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { cardPart, holdTurn, leaks, openCard, saveSecret, secretValue, stopTurn } from './secret-fixture.ts';
import { thrown } from './settle.ts';

let h: TestCore;
afterEach(async () => { await h?.stop(); });

const bun = process.execPath;
/** Prints how many bytes of the value it got, so a use proves the value arrived. */
const counted = { action: 'run' as const, as: 'API_KEY', command: bun, args: ['-e', 'console.log(String(process.env.API_KEY?.length ?? 0))'] };

async function thread() {
  h = await startTestCore();
  const owner = await h.connect();
  const { threadId, accountId } = await echoThread(h, owner);
  await holdTurn(h, owner, threadId);
  return { owner, threadId, accountId, cwd: h.core.threads.require(threadId).cwd };
}

test('a protected paste stays private until its own prompt and grants the turn only the keys it names', async () => {
  const { owner, threadId, cwd, accountId } = await thread();
  const projectId = h.core.threads.require(threadId).projectId!;
  const value = secretValue();
  const { refs } = await owner.call('secrets.protect', { threadId, values: [value, secretValue()], lifetime: 'turn' });
  const ref = refs[0]!;
  expect(h.core.secrets.held()).toEqual([]);
  await stopTurn(h, owner, threadId);
  expect(() => h.core.threads.startTurn(threadId, ref, { kind: 'user' }, {
    persistAdmission() { throw new Error('admission rolled back'); }
  })).toThrow('admission rolled back');
  expect(h.core.secrets.held()).toEqual([]);
  const draft = await owner.call('secrets.protect', { projectId, values: [secretValue()], lifetime: 'hour' });
  const other = await owner.call('threads.create', { projectId, providerId: 'echo', accountId });
  expect(await thrown(owner.call('turns.start', { threadId: other.id, prompt: `Use ${ref} ${draft.refs[0]}` }))).toThrow('Paste it again');
  expect(h.core.secrets.held()).toEqual([]);
  await owner.call('turns.start', { threadId: other.id, prompt: `Use ${draft.refs[0]}` });
  expect(h.core.secrets.held().map(row => row.ref)).toEqual(draft.refs);
  await owner.call('turns.start', { threadId, prompt: `[sleep:600000] Use ${ref}` });
  await waitFor(() => h.core.journal.runningTurn(threadId) !== null);
  expect(h.core.secrets.held(threadId).map(row => row.ref)).toEqual([ref]);
  expect(await owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } })).toMatchObject({ exitCode: 0, stdout: `${value.length}\n` });
  await stopTurn(h, owner, threadId);
  expect(h.core.secrets.held(threadId)).toEqual([]);
  expect(await leaks(h, value)).toEqual([]);
});

test('a queued key outlives the draft timeout without granting access to the running turn', async () => {
  const { owner, threadId } = await thread();
  const since = Date.now();
  h.core.secrets.now = () => since;
  const { refs } = await owner.call('secrets.protect', { threadId, values: [secretValue()], lifetime: 'hour' });
  const queued = [{ id: 'pasted-key-queued', text: refs[0]!, attachments: [] }];
  const put = (expectedRevision: number, paused: boolean) => owner.call('composer.put', {
    section: 'inputs', id: threadId, expectedRevision, value: { input: { text: '', attachments: [], paused, queued } }
  });
  const first = await put(0, true);
  expect(first.accepted).toBe(true);
  h.core.secrets.now = () => since + 11 * 60_000;
  await h.core.secrets.sweep(false);
  expect(h.core.secrets.held()).toEqual([]);
  await stopTurn(h, owner, threadId);
  expect((await put(first.record.revision, false)).accepted).toBe(true);
  await waitFor(() => h.core.composer.storage.get('inputs', threadId).value?.input.queued.length === 0);
  expect(h.core.secrets.held(threadId)).toEqual([expect.objectContaining({ ref: refs[0], expiresAt: since + 11 * 60_000 + SECRET_HOUR_TTL_MS })]);
});

test('an expired protected draft blocks delivery instead of sending a dead reference', async () => {
  const { owner, threadId } = await thread();
  await stopTurn(h, owner, threadId);
  const { refs } = await owner.call('secrets.protect', { threadId, values: [secretValue()], lifetime: 'hour' });
  h.core.secrets.now = () => Date.now() + 11 * 60_000;
  await h.core.secrets.sweep(false);
  expect(await thrown(owner.call('turns.start', { threadId, prompt: refs[0]! }))).toThrow('Paste it again');
});

test('an hour ref is reused across turns, counted, listed for the conversation and erased at its deadline', async () => {
  const { owner, threadId, cwd } = await thread();
  const held: { threadId: string; held: SecretHeld[] }[] = [];
  owner.on('secret.held', event => held.push(event));
  const since = Date.now();
  h.core.secrets.now = () => since;
  const { requestId, asked } = await openCard(h, owner, threadId, 'API_KEY');
  const value = secretValue();
  await owner.call('secrets.answer', { threadId, requestId, value, lifetime: 'hour' });
  const result = await asked;
  expect(result).toMatchObject({ outcome: 'saved', lifetime: 'hour', expiresAt: since + SECRET_HOUR_TTL_MS });
  expect(cardPart(h, threadId, requestId)).toMatchObject({ status: 'saved', lifetime: 'hour' });
  const ref = result.ref!;

  const use = { ...counted, cwd };
  expect(await owner.call('secrets.use', { threadId, ref, use })).toMatchObject({ exitCode: 0, stdout: `${value.length}\n` });
  await stopTurn(h, owner, threadId);
  await holdTurn(h, owner, threadId);
  expect(await owner.call('secrets.use', { threadId, ref, use })).toMatchObject({ exitCode: 0 });
  // Two uses at once of a reusable ref both get the value.
  const both = await Promise.all([0, 1].map(() => owner.call('secrets.use', { threadId, ref, use })));
  expect(both.map(item => item.action === 'run' ? item.stdout : '')).toEqual([`${value.length}\n`, `${value.length}\n`]);

  const listed = await owner.call('secrets.held', { threadId });
  expect(listed.held).toEqual([expect.objectContaining({ ref, requestId, threadId, name: 'API_KEY', lifetime: 'hour', uses: 4, expiresAt: since + SECRET_HOUR_TTL_MS })]);
  expect((await owner.call('secrets.held', {})).held.map(item => item.ref)).toEqual([ref]);
  await waitFor(() => held.at(-1)?.held[0]?.uses === 4);

  h.core.secrets.now = () => since + SECRET_HOUR_TTL_MS;
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use }))).toThrow('expired');
  expect((await owner.call('secrets.held', { threadId })).held).toEqual([]);
  await waitFor(() => held.at(-1)?.held.length === 0);
  expect(await leaks(h, value)).toEqual([]);
});

test('a conversation ref outlives its turn until the user or the agent revokes it, or the conversation is archived', async () => {
  const { owner, threadId, accountId, cwd } = await thread();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue(), 'conversation');
  expect((await owner.call('secrets.held', { threadId })).held).toEqual([expect.objectContaining({ ref, lifetime: 'conversation', expiresAt: null })]);
  await stopTurn(h, owner, threadId);
  h.core.secrets.now = () => Date.now() + 30 * 24 * SECRET_HOUR_TTL_MS;
  expect(await owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } })).toMatchObject({ exitCode: 0 });
  expect(await owner.call('secrets.revoke', { threadId, ref })).toEqual({ revoked: true });
  expect(await owner.call('secrets.revoke', { threadId, ref })).toEqual({ revoked: false });
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } }))).toThrow('erased');

  // The agent lists and revokes only its own conversation's keys.
  await holdTurn(h, owner, threadId);
  const second = await saveSecret(h, owner, threadId, 'OTHER_KEY', secretValue(), 'conversation');
  const other = await owner.call('threads.create', { projectId: h.core.threads.require(threadId).projectId!, providerId: 'echo', accountId, title: 'other' });
  const agent = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    expect((await agent.call('secrets.held', { threadId })).held.map(item => item.ref)).toEqual([second]);
    expect(await thrown(agent.call('secrets.held', {}))).toThrow();
    expect(await thrown(agent.call('secrets.revoke', { threadId: other.id, ref: second }))).toThrow();
    expect(await agent.call('secrets.revoke', { threadId, ref: second })).toEqual({ revoked: true });
  } finally { agent.close(); }

  const third = await saveSecret(h, owner, threadId, 'THIRD_KEY', secretValue(), 'conversation');
  await owner.call('threads.archive', { threadId });
  expect((await owner.call('secrets.held', {})).held).toEqual([]);
  expect(third).toStartWith('secret:');
});

test('a turn ref works any number of times in its turn and is erased when the turn ends', async () => {
  const { owner, threadId, cwd } = await thread();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue(), 'turn');
  for (let use = 0; use < 2; use++) expect(await owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } })).toMatchObject({ exitCode: 0 });
  await stopTurn(h, owner, threadId);
  expect((await owner.call('secrets.held', { threadId })).held).toEqual([]);
  await holdTurn(h, owner, threadId);
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } }))).toThrow('erased');
});

test('a once ref is spent only when the value reaches its recipient: refusals before that leave it usable', async () => {
  const { owner, threadId, cwd } = await thread();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue());
  expect((await owner.call('secrets.held', { threadId })).held).toEqual([expect.objectContaining({ ref, lifetime: 'once' })]);
  // A program that does not exist never received the value.
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use: { ...counted, command: join(cwd, 'no-such-program'), cwd } }))).toThrow();
  // A file outside the folder is refused before anything is written.
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use: { action: 'write', path: '/nonexistent-folder/.env', key: 'API_KEY' } }))).toThrow('does not exist');
  expect(await owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } })).toMatchObject({ exitCode: 0 });
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use: { ...counted, cwd } }))).toThrow('erased');
});

test('a cwd outside the conversation says where to run from, and leaves the ref usable', async () => {
  const { owner, threadId, cwd } = await thread();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue());
  const scratch = mkdtempSync(join(tmpdir(), 'boite-secret-scratch-'));
  try {
  writeFileSync(join(scratch, 'script.js'), 'console.log(String(process.env.API_KEY?.length ?? 0))\n');
  const error = await thrown(owner.call('secrets.use', { threadId, ref, use: { ...counted, args: [join(scratch, 'script.js')], cwd: scratch } }));
  expect(error).toThrow('outside the conversation\'s folder');
  expect(error).toThrow('run it from');
  expect(error).toThrow('by absolute path');
  expect(await owner.call('secrets.use', { threadId, ref, use: { ...counted, args: [join(scratch, 'script.js')], cwd } })).toMatchObject({ exitCode: 0 });
  } finally { rmSync(scratch, { recursive: true, force: true }); }
});

test('an answer from an older client is once, and an unknown lifetime is refused naming the field', async () => {
  const { owner, threadId } = await thread();
  const card = await openCard(h, owner, threadId, 'API_KEY');
  expect(await thrown(owner.call('secrets.answer', { threadId, requestId: card.requestId, value: secretValue(), lifetime: 'forever' } as never))).toThrow('lifetime');
  await owner.call('secrets.answer', { threadId, requestId: card.requestId, value: secretValue() });
  expect(await card.asked).toMatchObject({ outcome: 'saved', lifetime: 'once' });
});
