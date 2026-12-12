import { afterEach, beforeEach, expect, test } from 'bun:test';
import { AGENT_RIGHTS_PROPOSED, DECISION_HOLD_MS, type AgentProfile } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { agentContext } from '../src/agents/context.ts';
import { makeAgent, scripted, settled } from './agent-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
let client: CoreClient;
let restore: (() => void) | undefined;
beforeEach(async () => { h = await startTestCore(); client = await h.connect(); });
afterEach(async () => { restore?.(); restore = undefined; await h.stop(); });

const profileOf = (agentId: string) => h.core.workforce.records.get('profile', agentId) as AgentProfile;
async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  // Bun 1.4.2 on Windows can free a closed socket's poll request twice when the next connection opens in the same tick.
  await Bun.sleep(5);
  return { code, out, err };
}

const DECISION = { lines: ['git push origin fix/login', 'one commit: fix the login redirect'], notDone: 'no pull request, no merge' };

test('only the owner answers a decision card: an agent, a delegate and a plugin are refused, a paired phone answers, and the mochi reads a Go good once', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  const { questionId } = await client.call('questions.ask', { threadId, text: 'Push the fix?', decision: DECISION });
  const params = { threadId, questionId, optionIds: ['go'] };
  // `boite answer` from a thread or a mochi, and a parent answering for its subagent, all reach the core under these names.
  for (const by of ['agent', 'the parent agent', 'the user, through the parent']) {
    expect(() => h.core.threads.answerQuestion(params, by)).toThrow(`only the owner answers a decision card; ${by} cannot`);
    expect(() => h.core.threads.skipQuestion({ threadId, questionId }, by)).toThrow('only the owner answers a decision card');
  }
  const plugin = await connect(h.url, h.core.plugins.tokens.tokenFor('relay', ['questions.write']), { client: { name: 'plugin', version: '0' } });
  try {
    expect(await thrown(plugin.call('questions.answer', params))).toThrow('only the owner answers a decision card; the plugin');
    expect(await thrown(plugin.call('questions.skip', { threadId, questionId }))).toThrow('only the owner answers a decision card; the plugin');
  } finally { plugin.close(); }
  // The mochi's own socket is not let near the answer.
  const own = await cli(['answer', threadId, questionId, 'go'], threadId);
  expect(own.code).not.toBe(0);
  expect(h.core.threads.listQuestions(threadId).map(question => question.id)).toEqual([questionId]);
  expect(h.core.workforce.decisions.records(agent.id)).toMatchObject([{ id: questionId, lines: DECISION.lines, notDone: DECISION.notDone, answer: null, answeredAt: null }]);

  const { grant } = await client.call('pairing.grant', {});
  const phone = await connect(h.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try { await phone.call('questions.answer', params); } finally { phone.close(); }
  await waitFor(() => (driver.prompts.get(threadId) ?? []).some(prompt => prompt.includes(`Go (${questionId}), once, for exactly the lines of this card.`)) && settled(h, threadId));
  expect(h.core.workforce.decisions.records(agent.id)).toMatchObject([{ id: questionId, answer: 'go', answeredAt: expect.any(Number) }]);
});

test('boite ask --decide draws the card with its lines, ask list shows them, and Not yet holds the same card back for a day', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  expect((await cli(['ask', 'Push the fix?', '--decide', '--not-done', 'no merge'], threadId)).err).toContain('ask --decide needs the title, then one argument per line');
  expect((await cli(['ask', 'Push the fix?', 'git push', '--decide'], threadId)).err).toContain('ask --decide needs --not-done');
  expect((await cli(['ask', 'Push the fix?', 'yes', '--not-done', 'no merge'], threadId)).err).toContain('--not-done and --review go with ask --decide');
  const asked = await cli(['ask', 'Push the fix?', ...DECISION.lines, '--decide', '--not-done', DECISION.notDone, '--review', 'diff'], threadId);
  expect(asked.code).toBe(0);
  const questionId = /asked: (\S+)/.exec(asked.out)![1]!;
  expect(h.core.threads.listQuestions(threadId)[0]).toMatchObject({ id: questionId, text: 'Push the fix?', decision: { ...DECISION, review: { kind: 'diff' } }, options: [{ id: 'go' }, { id: 'later' }], allowText: false });
  const listed = (await cli(['ask', 'list'], threadId)).out;
  expect(listed).toContain(`  goes: ${DECISION.lines[0]}\n  goes: ${DECISION.lines[1]}\n  not done: ${DECISION.notDone}\n  only the owner answers it`);
  expect((await cli(['ask', 'Push it?', ...DECISION.lines, '--decide', '--not-done', DECISION.notDone], threadId)).err).toContain(`this same card is still open (${questionId})`);

  await client.call('questions.answer', { threadId, questionId, optionIds: ['later'] });
  await waitFor(() => (driver.prompts.get(threadId) ?? []).some(prompt => prompt.includes(`Not yet (${questionId}): nothing goes.`)) && settled(h, threadId));
  const again = await cli(['ask', 'Push the fix?', ...DECISION.lines, '--decide', '--not-done', DECISION.notDone], threadId);
  expect(again.err).toContain(`the user answered Not yet to this same card (${questionId})`);
  // What changed is another card.
  const changed = await cli(['ask', 'Push the fix?', ...DECISION.lines, 'with its test', '--decide', '--not-done', DECISION.notDone], threadId);
  expect(changed.code).toBe(0);
  await client.call('questions.skip', { threadId, questionId: /asked: (\S+)/.exec(changed.out)![1]! });
  // A day later the same lines may come back.
  const key = `agents:decisions:${agent.id}`;
  const book = h.core.journal.getSetting(key) as { decisions: { id: string; answeredAt: number | null }[] };
  h.core.journal.setSetting(key, { ...book, decisions: book.decisions.map(entry => (entry.id === questionId ? { ...entry, answeredAt: entry.answeredAt! - DECISION_HOLD_MS } : entry)) });
  expect((await cli(['ask', 'Push the fix?', ...DECISION.lines, '--decide', '--not-done', DECISION.notDone], threadId)).code).toBe(0);
  expect(h.core.workforce.decisions.records(agent.id).map(entry => entry.answer)).toEqual(['later', 'skipped', null]);
});

test('a new mochi reads the proposed rights in its block, one saved without them reads nothing new, and an Alone line comes only after a Go', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  expect(profileOf(agent.id).rights).toEqual(AGENT_RIGHTS_PROPOSED);
  const block = agentContext(h.core, profileOf(agent.id)).text;
  expect(block).toContain('\n\nThe user\'s rules for what you do; only they change them.');
  expect(block).toContain('Show on a decision card and wait for Go:\n- push\n- merge');
  expect(block).toContain('Never, even with the user\'s Go:\n- force-push\n- delete a thread\n- read a password');

  const old = await makeAgent(h, client, { name: 'Older', rights: null });
  expect(profileOf(old.agent.id)).not.toHaveProperty('rights');
  expect(agentContext(h.core, profileOf(old.agent.id)).text).not.toContain('rules for what you do');
  // A session that read its block before the section existed hears nothing of it while it is empty.
  const key = `agents:context:${old.threadId}`;
  const record = h.core.journal.getSetting(key) as { fingerprints: Record<string, string> };
  const { Rights: _rights, ...older } = record.fingerprints;
  h.core.journal.setSetting(key, { ...record, fingerprints: older });
  const count = (driver.prompts.get(old.threadId) ?? []).length;
  await client.call('turns.start', { threadId: old.threadId, prompt: 'Anything?' });
  await waitFor(() => (driver.prompts.get(old.threadId) ?? []).length === count + 1 && settled(h, old.threadId));
  expect(driver.prompts.get(old.threadId)!.at(-1)).not.toContain('rules for what you do');

  const propose = (line: string) => cli(['settings', 'mochi', 'request', 'alone', line, '--why', 'The push went fine.'], threadId);
  expect((await propose('push to my own branches')).err).toContain('propose a line for Alone only after the user answered Go on one of your decision cards');
  expect((await cli(['settings', 'mochi', 'request', 'alone', 'push', '--mochi', 'Older', '--why', 'x'], threadId)).err).toContain('only Older proposes a line for its own Alone list');
  const { questionId } = await client.call('questions.ask', { threadId, text: 'Push the fix?', decision: DECISION });
  await client.call('questions.answer', { threadId, questionId, optionIds: ['go'] });
  expect((await propose('force-push')).err).toContain('is on the Never list, which no card changes');
  expect((await propose('push to my own branches')).code).toBe(0);
  expect((await propose('push tags')).err).toContain('already open');
  const card = h.core.threads.listQuestions(threadId).find(question => question.agentSetting?.key === 'alone')!;
  await client.call('agents.settings.apply', { threadId, questionId: card.id });
  await waitFor(() => profileOf(agent.id).rights?.alone.at(-1) === 'push to my own branches');
  expect(profileOf(agent.id).rights?.never).toEqual(AGENT_RIGHTS_PROPOSED.never);
  expect((await propose('push tags')).err).toContain('once per Go');
});

test('Apply checks an Alone line again: one the owner put on Never since the card was drawn is refused, and Alone stays as it was', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  const { questionId } = await client.call('questions.ask', { threadId, text: 'Push the fix?', decision: DECISION });
  await client.call('questions.answer', { threadId, questionId, optionIds: ['go'] });
  const line = 'push to my own branches';
  const card = await client.call('agents.settings.request', { threadId, key: 'alone', value: line, reason: 'The push went fine.' });
  const { id, revision, createdAt: _created, updatedAt: _updated, ...value } = profileOf(agent.id);
  const never = [...AGENT_RIGHTS_PROPOSED.never, line];
  await client.call('agents.profile.save', { id, expectedRevision: revision, value: { ...value, rights: { ...AGENT_RIGHTS_PROPOSED, never } } });
  // Never is not what the card asked about: it stays open.
  expect(h.core.threads.listQuestions(threadId).map(question => question.id)).toContain(card.questionId);
  expect(await thrown(client.call('agents.settings.apply', { threadId, questionId: card.questionId }))).toThrow(`alone: "${line}" is on the Never list, which no card changes`);
  expect(profileOf(agent.id).rights).toEqual({ ...AGENT_RIGHTS_PROPOSED, never });
});
