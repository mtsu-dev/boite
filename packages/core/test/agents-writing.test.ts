import { afterEach, beforeEach, expect, test } from 'bun:test';
import { AGENT_MORNING_NAME, AGENT_MORNING_PROMPT, agentMorningRoutine, spottedText, type AgentProfile, type AgentRoutine } from '@boite/contracts';
import { connect, type CoreClient } from '../src/client.ts';
import { runCli } from '../src/cli.ts';
import { agentContext, writingText } from '../src/agents/context.ts';
import { SPOTTED_HELD } from '../src/agents/routines.ts';
import { INTRO_PROMPT, MORNING_OFFER_NOTE } from '../src/agents/store.ts';
import type { AgentRuntime } from '../src/agents/runtime.ts';
import { agentValue, echoAccount, makeAgent, scripted, settled, turnsOf } from './agent-fixture.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let h: TestCore;
let client: CoreClient;
let restore: (() => void) | undefined;
beforeEach(async () => { h = await startTestCore(); client = await h.connect(); });
afterEach(async () => { restore?.(); restore = undefined; await h.stop(); });

const morningOf = (agentId: string) => agentMorningRoutine(h.core.workforce.records.list('routine'), agentId);
const profileOf = (agentId: string) => h.core.workforce.records.get('profile', agentId) as AgentProfile;
const valueOf = ({ id: _id, revision: _revision, createdAt: _created, updatedAt: _updated, ...value }: AgentProfile) => value;
async function cli(args: string[], threadId: string) {
  let out = '', err = '';
  const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  // Bun 1.4.2 on Windows can free a closed socket's poll request twice when the next connection opens in the same tick.
  await Bun.sleep(5);
  return { code, out, err };
}

test('a new mochi starts with its morning brief and proposes routines; only the owner marks, switches or removes the brief', async () => {
  h.core.workforce.setLimits({ paused: true });
  const agent = await client.call('agents.profile.save', { value: agentValue(echoAccount(h)) });
  const threadId = h.core.workforce.sessionOf(agent.id)!.threadId;
  const brief = morningOf(agent.id)!;
  expect(brief).toMatchObject({ name: AGENT_MORNING_NAME, prompt: AGENT_MORNING_PROMPT, enabled: true, builtin: 'morning', schedule: { kind: 'daily', time: '09:00' } });
  // The look around: it proposes routines and creates none of them on its own.
  expect(INTRO_PROMPT).toContain('`boite threads`');
  expect(INTRO_PROMPT).toContain('Propose one to three routines');
  expect(INTRO_PROMPT).toContain('create none of them until the user says which');

  // The mochi tunes its brief, but its mark, its switch and its removal are the user's.
  const bot = await connect(h.url, h.core.agents.tokenFor(threadId));
  try {
    const marked = { agentId: agent.id, name: 'Another brief', prompt: 'Brief me.', schedule: { kind: 'daily' as const, time: '08:00', timezone: 'UTC' }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null, builtin: 'morning' as const };
    expect(await thrown(bot.call('agents.routine.save', { threadId, value: marked }))).toThrow('only the owner adds the morning brief');
    expect(await thrown(client.call('agents.routine.save', { value: marked }))).toThrow('already has a morning brief');
  } finally { bot.close(); }
  expect((await cli(['mochi', 'schedule', JSON.stringify({ id: brief.id, prompt: 'Brief me in two lines.' })], threadId)).code).toBe(0);
  expect(morningOf(agent.id)).toMatchObject({ id: brief.id, prompt: 'Brief me in two lines.', builtin: 'morning', enabled: true });
  const off = await cli(['mochi', 'schedule', JSON.stringify({ id: brief.id, enabled: false })], threadId);
  expect(off.err).toContain('the user turns the morning brief off; ask with boite settings mochi request morningBrief off');
  expect((await cli(['mochi', 'unschedule', brief.id], threadId)).err).toContain('the morning brief is the user\'s');
  expect(morningOf(agent.id)!.enabled).toBe(true);

  // The owner turns it off, keeping it, then on at another time: the same routine.
  h.core.workforce.routines.morning(agent.id, null);
  expect(morningOf(agent.id)).toMatchObject({ id: brief.id, enabled: false, nextAt: null });
  h.core.workforce.routines.morning(agent.id, '07:30');
  expect(morningOf(agent.id)).toMatchObject({ id: brief.id, enabled: true, schedule: { kind: 'daily', time: '07:30' } });
  expect(h.core.workforce.records.list('routine').filter(r => r.agentId === agent.id)).toHaveLength(1);

  // A built-in mochi gets none.
  const contacts = await client.call('agents.builtin.ensure', { kind: 'contacts' });
  expect(morningOf(contacts.id)).toBeUndefined();
});

test('a mochi made before the morning brief is told of it once, a failed turn giving the note back, and gets no routine', async () => {
  let fail = false;
  const driver = scripted(() => ({ text: 'Noted.', status: fail ? 'error' : 'done' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  const prompts = () => driver.prompts.get(threadId) ?? [];
  // A new mochi is never told, even once its brief is gone (`quietAgent` removed it).
  expect(prompts()[0]).toContain(INTRO_PROMPT);
  expect(prompts()[0]).not.toContain(MORNING_OFFER_NOTE);
  expect(morningOf(agent.id)).toBeUndefined();
  // As an install before the brief left it: no routine and no record of the offer.
  h.core.journal.deleteSetting(`agents:morning-offer:${agent.id}`);
  const ask = async (prompt: string) => {
    const count = prompts().length;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => prompts().length === count + 1 && settled(h, threadId));
    return prompts().at(-1)!;
  };
  fail = true;
  expect(await ask('First.')).toContain(MORNING_OFFER_NOTE);
  fail = false;
  expect(await ask('Again.')).toContain(MORNING_OFFER_NOTE);
  expect(await ask('And again.')).not.toContain(MORNING_OFFER_NOTE);
  expect(morningOf(agent.id)).toBeUndefined();
  expect(MORNING_OFFER_NOTE).toContain('boite settings mochi request morningBrief 09:00 --why <reason>');
});

test('when a mochi writes goes in its block only off the defaults, a save that leaves it out keeps it, and a warm session hears only the change', async () => {
  const driver = scripted(() => ({ text: 'Noted.' })); restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  const prompts = () => driver.prompts.get(threadId) ?? [];
  const ask = async (prompt: string) => {
    const count = prompts().length;
    await client.call('turns.start', { threadId, prompt });
    await waitFor(() => prompts().length === count + 1 && settled(h, threadId));
    return prompts().at(-1)!;
  };
  expect(writingText(profileOf(agent.id))).toBe('');
  // A session that read a block from a core before this section hears nothing of it while it is empty.
  const key = `agents:context:${threadId}`;
  const record = h.core.journal.getSetting(key) as { fingerprints: Record<string, string> };
  const { ['Writing to the user']: _writing, ...older } = record.fingerprints;
  h.core.journal.setSetting(key, { ...record, fingerprints: older });
  expect(await ask('Anything?')).not.toContain('Boite: the named mochi sections below replace');

  const save = (over: Partial<AgentProfile>) => {
    const current = profileOf(agent.id);
    return client.call('agents.profile.save', { id: current.id, expectedRevision: current.revision, value: { ...valueOf(current), ...over } });
  };
  expect(await thrown(save({ notify: 'often' as AgentProfile['notify'] }))).toThrow('notify: expected when-needed, each-step, morning-only');
  expect(await thrown(save({ watchMinutes: 2 }))).toThrow('watchMinutes: expected an integer from 5 to 1440');
  await save({ notify: 'each-step', watchMinutes: 30 });
  expect(profileOf(agent.id)).toMatchObject({ notify: 'each-step', watchMinutes: 30 });
  const warm = await ask('What changed?');
  expect(warm).toContain('Writing to the user:\nThe user wants news at each step');
  expect(warm).toContain('Watch every 30 min: keep your routines that have a check at {"kind":"interval","everyMinutes":30}');
  expect(warm).not.toContain('Your routines:');
  // The settings form's save names neither field: both stay.
  const { notify: _notify, watchMinutes: _watch, ...form } = valueOf(profileOf(agent.id));
  await client.call('agents.profile.save', { id: agent.id, expectedRevision: profileOf(agent.id).revision, value: { ...form, name: 'Ada Lovelace' } });
  expect(profileOf(agent.id)).toMatchObject({ name: 'Ada Lovelace', notify: 'each-step', watchMinutes: 30 });
  await save({ notify: 'morning-only', watchMinutes: 120 });
  expect(agentContext(h.core, profileOf(agent.id)).text).toContain('The user wants news only in your morning brief');
  expect(agentContext(h.core, profileOf(agent.id)).text).toContain('Watch every 2 h');
  // Back to the defaults: the record drops both fields and the section empties.
  await save({ notify: 'when-needed', watchMinutes: null });
  expect(profileOf(agent.id)).not.toHaveProperty('notify');
  expect(profileOf(agent.id)).not.toHaveProperty('watchMinutes');
  expect(await ask('And now?')).toContain('Writing to the user:\n(none)');
});

test('a [spotted] finding on a wake holds the next one until the user answers', async () => {
  const driver = scripted(ctx => ({ text: ctx.prompt.includes('Watch the CI') ? '[spotted] CI on main fails since 08:00 (run 42). Not checked: the flaky test list. Next: rerun it?' : 'Noted.' }));
  restore = driver.restore;
  const { agent, threadId } = await makeAgent(h, client);
  expect(spottedText('Done.\n  [Spotted] a leak')).toBe(true);
  expect(spottedText('I [spotted] it')).toBe(false);
  const runtime = () => h.core.agentRuntime as unknown as Omit<AgentRuntime, 'tick'> & { tick(): void };
  const saved = await client.call('agents.routine.save', { value: {
    agentId: agent.id, name: 'CI', prompt: 'Watch the CI.', schedule: { kind: 'interval', everyMinutes: 60 }, enabled: true, nextAt: null, lastTurnId: null, lastScheduledAt: null,
  } });
  const wake = async () => {
    const current = h.core.workforce.records.get('routine', saved.id) as AgentRoutine;
    h.core.workforce.records.update('routine', current.id, current.revision, { ...current, nextAt: Date.now() - 1000 });
    const count = turnsOf(h, threadId).length;
    runtime().tick();
    await waitFor(() => turnsOf(h, threadId).length === count + 1 && settled(h, threadId));
    return (driver.prompts.get(threadId) ?? []).at(-1)!;
  };
  expect(await wake()).not.toContain(SPOTTED_HELD);
  expect(h.core.journal.getSetting(`agents:spotted:${agent.id}`)).toMatchObject({ turnId: turnsOf(h, threadId).at(-1)!.id });
  expect(await wake()).toContain(SPOTTED_HELD);
  // The user answers: the next finding may go.
  await client.call('turns.start', { threadId, prompt: 'Thanks, rerun it.' });
  await waitFor(() => settled(h, threadId));
  expect(await wake()).not.toContain(SPOTTED_HELD);
});
