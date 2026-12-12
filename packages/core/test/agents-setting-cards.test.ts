import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_PICTURE_MAX_BYTES, AGENT_PROJECTS_MAX, agentMorningRoutine, type AgentCreated, type AgentProfile, type AgentProjectAdded, type MessagePart, type ModelInfo } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { connect } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { makeAgent, settled } from './agent-fixture.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

test('the native mochi boolean cards eventWakes and nightlyTidy read, validate, apply and reverse without pausing the mochi', async () => {
  const { h, owner, agent, worker, run, profile, cards } = await setup();
  await owner.call('turns.start', { threadId: worker, prompt: 'Configure the mochi.' });
  await waitFor(() => settled(h, worker));
  expect((await run(['settings', 'bot', 'eventWakes', '--bot', 'Ada'], worker)).out).toContain('eventWakes false');
  expect((await run(['settings', 'bot', 'request', 'eventWakes', 'sometimes', '--bot', 'Ada', '--why', 'Batch project news.'], worker)).code).not.toBe(0);
  for (const enabled of [true, false]) {
    expect((await run(['settings', 'bot', 'request', 'eventWakes', String(enabled), '--bot', 'Ada', '--why', 'Batch project news.'], worker)).code).toBe(0);
    const card = cards(worker).find(q => q.agentSetting?.key === 'eventWakes')!;
    expect(card.agentSetting?.previous).toBe(!enabled);
    await owner.call('agents.settings.apply', { threadId: worker, questionId: card.id });
    expect(h.core.workforce.resident.config(agent.id).eventWakes).toBe(enabled);
    expect(profile().status).toBe('active');
  }
  // The nightly tidy, on by default, turns off on its own: the memory pass after each task stays on.
  await owner.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: profile().revision, config: { ...h.core.workforce.resident.config(agent.id), autoMemory: true } });
  expect((await run(['settings', 'bot', '--bot', 'Ada'], worker)).out).toContain('nightlyTidy true');
  for (const enabled of [false, true]) {
    expect((await run(['settings', 'bot', 'request', 'nightlyTidy', String(enabled), '--bot', 'Ada', '--why', 'The user tidies by hand.'], worker)).code).toBe(0);
    const card = cards(worker).find(q => q.agentSetting?.key === 'nightlyTidy')!;
    expect(card.agentSetting?.previous).toBe(!enabled);
    await owner.call('agents.settings.apply', { threadId: worker, questionId: card.id });
    expect(h.core.workforce.resident.config(agent.id)).toMatchObject({ nightlyTidy: enabled, autoMemory: true });
    expect(h.core.workforce.memory.tidy.enabled(agent.id)).toBe(enabled);
  }
});

test('a mochi adds a project only while the owner keeps addProjects on, holds what it adds, and gains no project that already existed', async () => {
  const { h, owner, agent, self, other, run, profile, cards } = await setup();
  await owner.call('turns.start', { threadId: self, prompt: 'Set the site up.' });
  await waitFor(() => settled(h, self));
  const site = join(h.dataDir, 'site');
  mkdirSync(site, { recursive: true });
  const lines = () => h.core.journal.listMessages(self).filter(m => m.role === 'system' && m.parts.some(p => p.type === 'text' && p.text.startsWith('The agent added the project')));

  // Off, as every bot starts: refused with how to ask, nothing added.
  expect((await run(['settings', 'bot', 'addProjects'], self)).out).toContain('addProjects false');
  const off = await run(['projects', 'add', site, '--name', 'Website'], self);
  expect(off.code).toBe(1);
  expect(off.err).toContain('the owner has not let Ada add projects; ask with boite settings mochi request addProjects true --why <reason>');
  expect(h.core.projects.registered(site)).toBeNull();

  // The bot cannot turn it on: its token writes no runtime setting and applies no card, its own included.
  const bot = await connect(h.url, h.core.agents.tokenFor(self));
  const config = h.core.workforce.resident.config(agent.id);
  expect(await thrown(bot.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: profile().revision, config: { ...config, addProjects: true } }))).toThrow();
  expect((await run(['settings', 'bot', 'request', 'addProjects', 'true', '--why', 'The user asked for a site.'], self)).code).toBe(0);
  const card = cards(self).find(q => q.agentSetting?.key === 'addProjects')!;
  expect(card.agentSetting).toMatchObject({ agentId: agent.id, previous: false, value: true });
  expect(await thrown(bot.call('agents.settings.apply', { threadId: self, questionId: card.id }))).toThrow();
  bot.close();
  expect(h.core.workforce.resident.config(agent.id).addProjects).toBe(false);
  expect((await run(['projects', 'add', site], self)).code).toBe(1);

  // The owner applies the card: the folder is added, entrusted at once, and the bot's conversation says so.
  await owner.call('agents.settings.apply', { threadId: self, questionId: card.id });
  expect(h.core.workforce.resident.config(agent.id).addProjects).toBe(true);
  const first = await run(['projects', 'add', site, '--name', 'Website', '--json'], self);
  expect(first.err).toBe('');
  const added = JSON.parse(first.out) as AgentProjectAdded;
  expect(added).toMatchObject({ name: 'Website', path: site, added: true, entrusted: true });
  expect(h.core.projects.registered(site)?.id).toBe(added.id);
  expect(profile().projectIds).toEqual([added.id]);
  expect(h.core.workforce.projects.residentOf(self)?.projectIds).toEqual([added.id]);
  expect(lines().map(m => m.parts[0])).toEqual([expect.objectContaining({ text: `The agent added the project Website (${site}).` })]);

  // A folder that was already a project is answered as it is and not entrusted: the owner's card decides.
  const known = await run(['projects', 'add', other.path, '--json'], self);
  expect(JSON.parse(known.out)).toMatchObject({ id: other.id, added: false, entrusted: false });
  expect((await run(['projects', 'add', other.path], self)).out).toContain('it is not entrusted to you. Ask with boite settings mochi request projects +"Other" --why <reason>');
  expect(JSON.parse((await run(['projects', 'add', site, '--json'], self)).out)).toMatchObject({ id: added.id, added: false, entrusted: true });
  expect(profile().projectIds).toEqual([added.id]);
  expect(lines()).toHaveLength(1);

  // Its own machine only, and the Communication settings still decide.
  const more = join(h.dataDir, 'more');
  mkdirSync(more, { recursive: true });
  expect((await run(['projects', 'add', more, '--machine', 'pc'], self)).err).toContain('a mochi adds projects on its own machine only');
  const coordination = h.core.coordination.config(self);
  await owner.call('collaboration.configure', { threadId: self, config: { ...coordination, paused: true } });
  expect((await run(['projects', 'add', more], self)).err).toContain('communication is paused');
  await owner.call('collaboration.configure', { threadId: self, config: { ...coordination, mode: 'off' } });
  expect((await run(['projects', 'add', more], self)).err).toContain('communication is off');
  await owner.call('collaboration.configure', { threadId: self, config: coordination });

  // A delegated child of the bot and an archived thread are refused as before, the setting on or not.
  const thread = h.core.journal.getThread(self)!;
  h.core.journal.putThread({ ...thread, id: 'bot-child', parentThreadId: self });
  expect(await thrown(h.core.threads.spawns.addProject({ threadId: 'bot-child', path: more }))).toThrow('a delegated agent or workflow step cannot add projects; ask its parent');
  h.core.journal.putThread({ ...thread, id: 'bot-archived', archived: true });
  expect(await thrown(h.core.threads.spawns.addProject({ threadId: 'bot-archived', path: more }))).toThrow('an archived thread cannot add projects');
  expect(h.core.projects.registered(more)).toBeNull();

  // A bot at the most projects an agent holds is refused before the folder is added: nothing is left added and not entrusted.
  const full = [added.id];
  for (let i = 1; i < AGENT_PROJECTS_MAX; i++) {
    const path = join(h.dataDir, `full-${i}`);
    mkdirSync(path, { recursive: true });
    full.push((await owner.call('projects.add', { path, name: `Full ${i}` })).id);
  }
  await owner.call('agents.profile.save', { id: agent.id, expectedRevision: profile().revision, value: { ...profile(), projectIds: full } });
  expect((await run(['projects', 'add', more], self)).err).toContain(`Ada holds ${AGENT_PROJECTS_MAX} projects already`);
  expect(h.core.projects.registered(more)).toBeNull();
  await owner.call('agents.profile.save', { id: agent.id, expectedRevision: profile().revision, value: { ...profile(), projectIds: [added.id] } });

  // Turned off again: refused again, and what it holds stays.
  const current = profile();
  await owner.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: current.revision, config: { ...h.core.workforce.resident.config(agent.id), addProjects: false } });
  expect((await run(['projects', 'add', more], self)).err).toContain('boite settings mochi request addProjects true');
  expect(profile().projectIds).toEqual([added.id]);
});

/** An echo driver that records every prompt per thread and answers in one line. */
function recording(): Map<string, string[]> {
  const prompts = new Map<string, string[]>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const id = ctx.emit.startMessage('assistant');
    ctx.emit.part(id, 0, { type: 'text', text: 'Noted.' });
    ctx.emit.complete(id, 'complete');
    const result: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    return { done: Promise.resolve(result), stop() {} };
  } }));
  return prompts;
}

async function setup() {
  const prompts = recording();
  const h = await startTestCore(); cores.push(h);
  const owner = await h.connect();
  const { threadId: worker, accountId } = await echoThread(h, owner, 'Release work');
  const folder = (name: string) => { const path = join(h.dataDir, name); mkdirSync(path, { recursive: true }); return path; };
  const notes = await owner.call('projects.add', { path: folder('notes'), name: 'Notes' });
  const other = await owner.call('projects.add', { path: folder('other'), name: 'Other' });
  const { agent, threadId: self } = await makeAgent(h, owner, { instructions: '', selection: { providerId: 'echo', accountId, model: 'echo', effort: null, permissionMode: 'default' } });
  const run = async (args: string[], as: string) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: as, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(as) }, cwd: h.dataDir });
    // Bun 1.4.2 on Windows can free a closed socket's poll request twice when the next connection opens in the same tick.
    await Bun.sleep(5);
    return { code, out, err };
  };
  const profile = () => h.core.workforce.records.get('profile', agent.id) as AgentProfile;
  const cards = (threadId: string) => h.core.threads.listQuestions(threadId).filter(q => q.agentSetting);
  /** The card as drawn in the thread's timeline, with its answer once it settled. */
  const drawn = (threadId: string, questionId: string) => h.core.journal.listMessages(threadId).flatMap(m => m.parts)
    .find((p): p is Extract<MessagePart, { type: 'question' }> => p.type === 'question' && p.questionId === questionId);
  return { h, owner, prompts, worker, notes, other, agent, self, run, profile, cards, drawn };
}

test('cards on an agent thread reach owners without opening it and disappear when settled', async () => {
  const { h, owner, agent, self, worker, profile } = await setup();
  const viewer = await h.connect();
  const grant = h.core.sessions.grant();
  const phone = await connect(h.url, '', { grant: grant.grant, client: { name: 'pwa', version: '0' } });
  const unrelated = await connect(h.url, h.core.agents.tokenFor(worker));
  const asked: string[] = [], answered: string[] = [], messages: string[] = [];
  const phoneAsked: string[] = [], phoneAnswered: string[] = [], unrelatedAsked: string[] = [];
  phone.on('question.asked', question => { phoneAsked.push(question.id); });
  phone.on('question.answered', question => { phoneAnswered.push(question.questionId); });
  unrelated.on('question.asked', question => { unrelatedAsked.push(question.id); });
  viewer.on('question.asked', question => { asked.push(question.id); });
  viewer.on('question.answered', question => { answered.push(question.questionId); });
  viewer.on('message.started', message => { messages.push(message.threadId); });

  // The agents page draws the thread's cards without subscribing to its transcript.
  const card = await owner.call('agents.settings.request', { threadId: self, key: 'dailyBudget', value: 3, reason: 'Allow a busier day' });
  expect(await viewer.call('questions.list', { threadId: self })).toHaveLength(1);
  expect(asked).toEqual([card.questionId]);
  const config = h.core.workforce.resident.config(agent.id);
  await owner.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: profile().revision, config: { ...config, dailyBudgetUsd: 3 } });
  await waitFor(() => answered.includes(card.questionId));
  expect(await viewer.call('questions.list', { threadId: self })).toEqual([]);

  const next = await owner.call('agents.settings.request', { threadId: self, key: 'dailyBudget', value: 4, reason: 'A release day' });
  await viewer.call('agents.settings.apply', { threadId: self, questionId: next.questionId });
  await waitFor(() => answered.includes(next.questionId));
  expect(h.core.workforce.resident.config(agent.id).dailyBudgetUsd).toBe(4);
  const refused = await owner.call('agents.settings.request', { threadId: self, key: 'dailyBudget', value: 5, reason: 'Even more' });
  await viewer.call('questions.answer', { threadId: self, questionId: refused.questionId, optionIds: ['refuse'] });
  await waitFor(() => answered.includes(refused.questionId));
  expect(h.core.workforce.resident.config(agent.id).dailyBudgetUsd).toBe(4);
  await waitFor(() => settled(h, self));

  // Ordinary thread questions and the agent thread's transcript keep their subscription boundary.
  await owner.call('turns.start', { threadId: worker, prompt: 'Prepare a release' });
  await waitFor(() => h.core.journal.listTurns(worker).some(turn => turn.status === 'done'));
  const ordinary = await owner.call('agents.settings.request', { threadId: worker, agent: agent.id, key: 'dailyBudget', value: 6, reason: 'A long release' });
  await owner.call('questions.skip', { threadId: worker, questionId: ordinary.questionId });
  await owner.call('questions.list', {});
  expect(asked).toEqual([card.questionId, next.questionId, refused.questionId]);
  expect(answered).toEqual(asked);
  await phone.call('questions.list', {});
  await unrelated.call('agents.settings.read', { threadId: worker, agent: agent.id });
  expect(phoneAsked).toEqual(asked);
  expect(phoneAnswered).toEqual(answered);
  expect(unrelatedAsked).toEqual([]);
  expect(messages).toEqual([]);
  phone.close(); unrelated.close();
});

test('a discussion asks to entrust projects to an agent; the owner unticks one and applies; the discussion hears what changed', async () => {
  const { h, owner, prompts, worker, notes, other, run, profile, cards, drawn } = await setup();
  // A card is drawn in the thread's last turn.
  await owner.call('turns.start', { threadId: worker, prompt: 'Prepare the release' });
  await waitFor(() => h.core.journal.listTurns(worker).some(t => t.status === 'done'));

  const listed = await run(['settings', 'bot', 'projects', '--bot', 'ada'], worker);
  expect(listed.out).toContain('mochi: Ada');
  expect(listed.out).toContain('projects []');
  expect(listed.out).toContain('Notes');
  // A discussion is no agent's conversation: it names the agent.
  expect((await run(['settings', 'bot'], worker)).err).toContain("this thread is no mochi's conversation; name one: Ada");

  const asked = await run(['settings', 'bot', 'request', 'projects', '+Notes', '+Other', '--bot', 'Ada', '--why', 'Ada should watch the release projects.'], worker);
  expect(asked.code).toBe(0);
  expect(asked.out).toContain("change: Ada's projects [] ->");
  const [card] = cards(worker);
  expect(card!.text).toBe('Ada should watch the release projects.');
  expect(card!.agentSetting).toMatchObject({ agentId: profile().id, agentName: 'Ada', key: 'projects', previous: [], value: [notes.id, other.id].sort() });
  expect((await run(['settings', 'agent', 'request', 'projects', '+Notes', '--agent', 'Ada', '--why', 'Again'], worker)).err).toContain("a card asking about Ada's projects is already open");
  expect((await run(['settings', 'agent', 'request', 'projects', '+Nowhere', '--agent', 'Ada', '--why', 'Nope'], worker)).err).toContain('no project "Nowhere"');

  // The agent of a thread cannot apply its own card: Apply is the owner's.
  const agentClient = await connect(h.url, h.core.agents.tokenFor(worker));
  expect(await thrown(agentClient.call('agents.settings.apply', { threadId: worker, questionId: card!.id }))).toThrow("not one of the agent's methods");
  agentClient.close();

  await owner.call('agents.settings.apply', { threadId: worker, questionId: card!.id, value: ['Notes'] });
  expect(profile().projectIds).toEqual([notes.id]);
  expect(cards(worker)).toHaveLength(0);
  expect(drawn(worker, card!.id)!.answer).toEqual({ optionIds: ['changed'], value: [notes.id] });
  await waitFor(() => (prompts.get(worker) ?? []).some(p => p.includes('changed: the user set Ada\'s projects to ["Notes"]')));
  expect(prompts.get(worker)!.at(-1)).toContain('> Ada should watch the release projects.');
});

test("an agent asks about its own settings from its thread; a change from its settings page settles the card and the agent hears it there", async () => {
  const { h, owner, agent, self, prompts, run, profile, cards, drawn } = await setup();
  const heard = (text: string) => (prompts.get(self) ?? []).some(p => p.includes(text));

  // Its own thread names no agent; its context block says how to ask.
  expect(prompts.get(self)![0]).toContain('boite settings mochi request <key> <value> --why <reason>');
  expect((await run(['settings', 'bot', 'request', 'dailyBudget', '2', '--why', 'Releases cost me two dollars.'], self)).code).toBe(0);
  expect((await run(['settings', 'bot', 'request', 'effort', 'high', '--why', 'Reviews need more thought.'], self)).code).toBe(0);
  expect((await run(['settings', 'agent', 'request', 'model', 'gpt-nothing', '--why', 'Try it.'], self)).err).toContain('the provider does not offer this model');
  const [budget, effort] = cards(self);
  expect(budget!.agentSetting).toMatchObject({ key: 'dailyBudget', previous: null, value: 2 });

  // The owner sets it on the agent's settings page, not on the card.
  const runtime = h.core.workforce.resident.config(agent.id);
  await owner.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: profile().revision, config: { ...runtime, dailyBudgetUsd: 2 } });
  await waitFor(() => cards(self).length === 1);
  expect(drawn(self, budget!.id)!.answer).toEqual({ optionIds: ['applied'], value: 2 });
  await waitFor(() => heard("applied: Ada's dailyBudget is now 2"));

  await owner.call('questions.answer', { threadId: self, questionId: effort!.id, optionIds: ['refuse'] });
  await waitFor(() => heard("refused: Ada's effort stays null"));
  expect(profile().selection.effort).toBeNull();

  // A card about an agent that is archived closes unanswered.
  await waitFor(() => settled(h, self));
  expect((await run(['settings', 'agent', 'request', 'subagents', 'true', '--why', 'I need helpers.'], self)).code).toBe(0);
  const [helpers] = cards(self);
  await owner.call('agents.profile.save', { id: agent.id, expectedRevision: profile().revision, value: { ...profile(), status: 'archived' } });
  await waitFor(() => cards(self).length === 0);
  expect(drawn(self, helpers!.id)!.answer).toBeNull();
});

test('a mochi asks to rename itself and to pause, then archive, another mochi; the owner applies each card', async () => {
  const { h, owner, self, worker, prompts, run, profile, cards, drawn } = await setup();
  const heard = (text: string) => (prompts.get(self) ?? []).some(p => p.includes(text));
  const { agent: herald } = await owner.call('agents.create', { threadId: worker, name: 'Herald' }) as AgentCreated;
  const heraldNow = () => h.core.workforce.records.get('profile', herald.id) as AgentProfile;
  const apply = async (questionId: string) => { await owner.call('agents.settings.apply', { threadId: self, questionId }); await waitFor(() => !cards(self).some(c => c.id === questionId)); };

  // The words are the name as typed, accents and parentheses included; a name another bot holds is refused.
  expect((await run(['settings', 'bot', 'request', 'name', 'herald', '--why', 'Take its name.'], self)).err).toContain('another mochi is named "Herald"');
  expect((await run(['settings', 'bot', 'request', 'avatar', 'a robot', '--why', 'A new face.'], self)).err).toContain('avatar: expected one or two characters');
  const renamed = await run(['settings', 'bot', 'request', 'name', 'Gargouille', '(Sécurité)', '--why', 'The user renamed me.'], self);
  expect(renamed.out).toContain(`change: Ada's name "Ada" -> "Gargouille (Sécurité)"`);
  const [card] = cards(self);
  await apply(card!.id);
  expect(profile().name).toBe('Gargouille (Sécurité)');
  expect(h.core.journal.getThread(self)!.title).toBe('Gargouille (Sécurité)');
  await waitFor(() => heard(`applied: Ada's name is now "Gargouille (Sécurité)"`));

  // Two cards may ask for one free name; once one gives it away, the other cannot apply.
  await owner.call('turns.start', { threadId: worker, prompt: 'Prepare the release' });
  await waitFor(() => h.core.journal.listTurns(worker).some(t => t.status === 'done'));
  expect((await run(['settings', 'bot', 'request', 'name', 'Sentinel', '--bot', 'Herald', '--why', 'A watch name.'], worker)).code).toBe(0);
  expect((await run(['settings', 'bot', 'request', 'name', 'Sentinel', '--why', 'A watch name.'], self)).code).toBe(0);
  await owner.call('agents.settings.apply', { threadId: worker, questionId: cards(worker)[0]!.id });
  expect(heraldNow().name).toBe('Sentinel');
  const second = cards(self)[0]!;
  expect(await thrown(owner.call('agents.settings.apply', { threadId: self, questionId: second.id }))).toThrow('another mochi is named "Sentinel"');
  expect(profile().name).toBe('Gargouille (Sécurité)');
  await owner.call('questions.answer', { threadId: self, questionId: second.id, optionIds: ['refuse'] });
  await waitFor(() => cards(self).length === 0 && cards(worker).length === 0);

  // Long instructions come from a file; the change line and the listing show their start.
  const manual = join(h.dataDir, 'manual.md');
  await Bun.write(manual, `Guard the release.\n${'Check every gate. '.repeat(40)}`);
  expect((await run(['settings', 'bot', 'request', 'instructions', '--instructions-file', manual, '--why', 'My new rules.'], self)).out).toContain('characters)');
  await apply(cards(self)[0]!.id);
  expect(profile().instructions).toStartWith('Guard the release.\nCheck every gate.');
  expect((await run(['settings', 'bot'], self)).out).toMatch(/instructions "Guard the release\.\\nCheck.*… \(\d+ characters\)/);

  // Another bot, by name: paused, then archived. An archive card settles as applied, not closed;
  // a card to wake it, drawn from another thread, closes unanswered with it.
  expect((await run(['settings', 'bot', 'request', 'status', 'paused', '--bot', 'Sentinel', '--why', 'The user is away.'], self)).code).toBe(0);
  await apply(cards(self)[0]!.id);
  expect(heraldNow().status).toBe('paused');
  expect((await run(['settings', 'bot', 'status', '--bot', 'Sentinel'], self)).out).toContain('choices: active, paused, archived');
  expect((await run(['settings', 'bot', 'request', 'status', 'active', '--bot', 'Sentinel', '--why', 'The user is back.'], worker)).code).toBe(0);
  const [wake] = cards(worker);
  expect((await run(['settings', 'bot', 'request', 'status', 'archived', '--bot', 'Sentinel', '--why', 'Sentinel is no longer needed.'], self)).code).toBe(0);
  const archive = cards(self)[0]!;
  await apply(archive.id);
  expect(heraldNow().status).toBe('archived');
  expect(drawn(self, archive.id)!.answer).toEqual({ optionIds: ['applied'], value: 'archived' });
  await waitFor(() => cards(worker).length === 0);
  expect(drawn(worker, wake!.id)!.answer).toBeNull();
  expect(profile().status).toBe('active');
});

test('a mochi puts on a picture file at once, dresses another mochi by name, and a card proposes one; unknown pictures and bad files are refused', async () => {
  const { h, owner, self, worker, run, profile, cards } = await setup();
  const { agent: herald } = await owner.call('agents.create', { threadId: worker, name: 'Herald' }) as AgentCreated;
  const heraldNow = () => h.core.workforce.records.get('profile', herald.id) as AgentProfile;
  const png = join(h.dataDir, 'cat.png');
  writeFileSync(png, Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=', 'base64'));

  // Its own face, from a path relative to its folder, with no card.
  const own = await run(['settings', 'bot', 'picture', 'cat.png'], self);
  expect(own.err).toBe('');
  expect(own.code).toBe(0);
  expect(profile().avatar).toMatch(/^img:[0-9a-f]{16}$/);
  expect(own.out).toContain(`now wears ${profile().avatar}`);
  expect(cards(self)).toHaveLength(0);
  expect((await owner.call('agents.picture.get', { avatar: profile().avatar })).dataUrl).toStartWith('data:image/png;base64,');

  // Another bot, by name, and back to its robot.
  expect((await run(['settings', 'bot', 'picture', png, '--bot', 'Herald'], self)).code).toBe(0);
  expect(heraldNow().avatar).toBe(profile().avatar);
  expect((await run(['settings', 'bot', 'picture', '', '--bot', 'Herald'], self)).code).toBe(0);
  expect(heraldNow().avatar).toBe('');

  // A picture this machine never stored, a missing file, a file that is no image and one past the bound change nothing.
  expect((await run(['settings', 'bot', 'picture', 'img:0123456789abcdef', '--bot', 'Herald'], self)).err).toContain('no picture this machine holds');
  expect((await run(['settings', 'bot', 'picture', 'dog.png'], self)).err).toContain('no file at');
  const text = join(h.dataDir, 'notes.txt');
  writeFileSync(text, 'not an image');
  expect((await run(['settings', 'bot', 'picture', text], self)).err).toContain('is not a PNG, JPEG, WebP or GIF image');
  expect((await run(['settings', 'bot', 'picture', h.dataDir], self)).err).toContain('is not a file');
  const big = join(h.dataDir, 'big.png');
  writeFileSync(big, Buffer.alloc(AGENT_PICTURE_MAX_BYTES + 1, 0x89));
  expect((await run(['settings', 'bot', 'picture', big], self)).err).toContain('shrink it');
  expect(heraldNow().avatar).toBe('');

  // The same file proposed on a card instead; an unknown picture draws none.
  expect((await run(['settings', 'bot', 'request', 'avatar', 'img:0123456789abcdef', '--bot', 'Herald', '--why', 'A face.'], self)).err).toContain('no picture this machine holds');
  expect((await run(['settings', 'bot', 'request', 'avatar', '--picture', png, '--bot', 'Herald', '--why', 'A cat suits it.'], self)).code).toBe(0);
  const [card] = cards(self);
  expect(card?.agentSetting).toMatchObject({ key: 'avatar', value: profile().avatar });
  await owner.call('agents.settings.apply', { threadId: self, questionId: card!.id });
  expect(heraldNow().avatar).toBe(profile().avatar);
});

test('an agent whose stored model its provider no longer lists still takes a projects card; a new unlisted model is refused', async () => {
  const { h, owner, worker, notes, agent, run, profile, cards } = await setup();
  // A gateway once listed `echo/echo`; the provider lists only `echo` now.
  const { id: _id, revision, createdAt: _c, updatedAt: _u, ...draft } = profile();
  h.core.workforce.records.update('profile', agent.id, revision, { ...draft, selection: { ...draft.selection, model: 'echo/echo', effort: 'medium' } });

  await owner.call('turns.start', { threadId: worker, prompt: 'Prepare the release' });
  await waitFor(() => h.core.journal.listTurns(worker).some(t => t.status === 'done'));
  const asked = await run(['settings', 'agent', 'request', 'projects', '+Notes', '--agent', 'Ada', '--why', 'Watch the notes.'], worker);
  expect(asked.err).toBe('');
  const [card] = cards(worker);
  await owner.call('agents.settings.apply', { threadId: worker, questionId: card!.id });
  expect(profile().projectIds).toEqual([notes.id]);
  expect(profile().selection).toMatchObject({ model: 'echo/echo', effort: 'medium' });

  // Choosing a model is still checked.
  expect(await thrown(owner.call('agents.profile.save', { id: agent.id, expectedRevision: profile().revision, value: { ...profile(), selection: { ...profile().selection, model: 'echo/other' } } })))
    .toThrow('the provider does not offer this model');
});

test('a mochi asks to run on another provider; applying the card moves it there on its signed-in login and allows the route', async () => {
  const { h, owner, agent, self, run, profile, cards, drawn } = await setup();
  // A second provider on the echo driver, with its own models and a signed-in default account.
  const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8')) as Record<string, unknown>;
  // Its second model's id reads like a reference to the echo provider's model.
  const models: ModelInfo[] = [{ id: 'twin-large', name: 'Twin Large', effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'xhigh', label: 'Extra high' }], default: 'xhigh' } }, { id: 'echo/echo', name: 'Twin Echo' }];
  mkdirSync(join(h.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(h.dataDir, 'providers', 'twin.json'), JSON.stringify({ ...shipped, id: 'twin', name: 'Twin', shortName: 'Twin', models }));
  expect((await owner.call('providers.reload', {})).rejected).toEqual([]);
  h.core.accounts.ensureDefaults();
  const twinAccount = h.core.accounts.list().find(account => account.providerId === 'twin')!.id;
  await owner.call('agents.profile.save', { id: agent.id, expectedRevision: profile().revision, value: { ...profile(), selection: { ...profile().selection, effort: 'low' } } });

  // The reading names every model by its provider, its own first, beyond the one route its settings allow.
  expect(h.core.workforce.resident.config(agent.id).allowedRoutes.map(route => route.model)).toEqual(['echo']);
  const read = await run(['settings', 'bot', 'model'], self);
  expect(read.out).toContain('model "echo/echo"');
  expect(read.out).toContain('choices: Echo (echo/echo), Twin Large (twin/twin-large), Twin Echo (twin/echo/echo)');
  expect((await run(['settings', 'bot', 'request', 'model', 'twin/nothing', '--why', 'Try it.'], self)).err).toContain('the provider does not offer this model');
  expect((await run(['settings', 'bot', 'request', 'model', 'echo', '--why', 'Stay.'], self)).err).toContain('model is already "echo/echo"');

  expect((await run(['settings', 'bot', 'request', 'model', 'twin/twin-large', '--why', 'Reviews need a larger model.'], self)).code).toBe(0);
  const [card] = cards(self);
  expect(card!.agentSetting).toMatchObject({ key: 'model', previous: 'echo/echo', value: 'twin/twin-large' });
  // Turned off since the card was drawn, the provider cannot take the bot: Apply refuses and the card stays open.
  await owner.call('providers.setEnabled', { providerId: 'twin', enabled: false });
  expect(await thrown(owner.call('agents.settings.apply', { threadId: self, questionId: card!.id }))).toThrow('twin is not installed or is turned off');
  expect(profile().selection.providerId).toBe('echo');
  expect(cards(self).map(open => open.id)).toEqual([card!.id]);
  await owner.call('providers.setEnabled', { providerId: 'twin', enabled: true });
  await owner.call('agents.settings.apply', { threadId: self, questionId: card!.id });
  // Its effort carries over where the new model has the level.
  expect(profile().selection).toMatchObject({ providerId: 'twin', accountId: twinAccount, model: 'twin-large', effort: 'low' });
  // The owner's Apply allowed it: the bot's settings list the route, and it is the default one.
  const config = h.core.workforce.resident.config(agent.id);
  expect(config.allowedRoutes.map(route => [route.id, route.name, route.providerId, route.model])).toEqual([['default', 'Default', 'echo', 'echo'], ['twin/twin-large', 'Twin Large', 'twin', 'twin-large']]);
  expect(config.defaultRoute).toMatchObject({ providerId: 'twin', model: 'twin-large' });
  expect(drawn(self, card!.id)!.answer).toEqual({ optionIds: ['applied'], value: 'twin/twin-large' });

  // A model id of the provider it now runs on needs no prefix.
  await waitFor(() => settled(h, self));
  expect((await run(['settings', 'bot', 'request', 'model', 'twin-large', '--why', 'Stay.'], self)).err).toContain('model is already "twin/twin-large"');

  // A card drawn before cards named the provider holds a model id of the bot's provider, slash included.
  const legacy = { agentId: agent.id, agentName: agent.name, key: 'model' as const, previous: 'twin-large', value: 'echo/echo' };
  const { questionId } = h.core.threads.cards.drawAsync(h.core.threads.require(self), { text: 'Older card.', options: [{ id: 'refuse', label: 'Refuse' }], allowText: false, multiple: false, async: true, agentSetting: legacy });
  await owner.call('agents.settings.apply', { threadId: self, questionId });
  expect(profile().selection).toMatchObject({ providerId: 'twin', model: 'echo/echo' });
  expect(drawn(self, questionId)!.answer).toEqual({ optionIds: ['applied'], value: 'twin/echo/echo' });
  await waitFor(() => settled(h, self));

  // Back to echo, then to the twin model whose id reads like the echo reference the card moves from.
  const move = async (to: string, previous: string, off?: string) => {
    expect((await run(['settings', 'bot', 'request', 'model', to, '--why', 'Move.'], self)).code).toBe(0);
    const [open] = cards(self);
    expect(open!.agentSetting).toMatchObject({ previous, value: to });
    if (off !== undefined) {
      // The card names its provider: turned off, Apply refuses rather than read the bot's own model of that id.
      await owner.call('providers.setEnabled', { providerId: off, enabled: false });
      expect(await thrown(owner.call('agents.settings.apply', { threadId: self, questionId: open!.id }))).toThrow(`${off} is not installed or is turned off`);
      expect(cards(self).map(card => card.id)).toEqual([open!.id]);
      await owner.call('providers.setEnabled', { providerId: off, enabled: true });
    }
    await owner.call('agents.settings.apply', { threadId: self, questionId: open!.id });
    expect(drawn(self, open!.id)!.answer).toEqual({ optionIds: ['applied'], value: to });
    await waitFor(() => settled(h, self));
  };
  await move('echo/echo', 'twin/echo/echo', 'echo');
  expect(profile().selection).toMatchObject({ providerId: 'echo', model: 'echo' });
  await move('twin/echo/echo', 'echo/echo');
  expect(profile().selection).toMatchObject({ providerId: 'twin', model: 'echo/echo' });
  expect(h.core.workforce.resident.config(agent.id).allowedRoutes.map(route => `${route.providerId}/${route.model}`)).toEqual(['echo/echo', 'twin/twin-large', 'twin/echo/echo']);
});

test('a discussion creates the mochi the user asked for, without a card, and reads its conversation', async () => {
  const { h, owner, prompts, worker, notes, run } = await setup();
  const bots = () => h.core.workforce.records.list('profile').map(p => p.name);
  const manual = join(h.dataDir, 'manual.md');
  await Bun.write(manual, 'Write the release notes.');

  // A taken name, an unknown project or model is refused and creates nothing.
  expect((await run(['settings', 'bot', 'create', 'ada'], worker)).err).toContain('a mochi named "Ada" already exists');
  expect((await run(['settings', 'bot', 'create', 'Herald', '--project', 'Nowhere'], worker)).err).toContain('no project "Nowhere"');
  expect((await run(['settings', 'bot', 'create', 'Herald', '--model', 'gpt-nothing'], worker)).err).toContain('no installed model matches "gpt-nothing"');
  expect(bots()).not.toContain('Herald');

  const created = await run(['settings', 'bot', 'create', 'Herald', '--project', 'Notes', '--domain', 'release communication', '--instructions-file', manual], worker);
  expect(created.err).toBe('');
  const bot = h.core.workforce.records.list('profile').find(p => p.name === 'Herald')!;
  // The thread's own route, with full access as the Bots page creates a bot; no card asked the user.
  expect(bot).toMatchObject({ status: 'active', domain: 'release communication', instructions: 'Write the release notes.', projectIds: [notes.id], selection: { providerId: 'echo', effort: null, permissionMode: 'bypassPermissions' } });
  expect(h.core.threads.listQuestions(worker)).toHaveLength(0);
  const botThread = h.core.workforce.sessionOf(bot.id)!.threadId;
  expect(created.out).toContain(`created: Herald (${bot.id})`);
  expect(created.out).toContain(`boite threads send ${botThread} <text>`);
  // Its first turn introduces it, as a bot made on the Bots page.
  await waitFor(() => (prompts.get(botThread) ?? []).length > 0);
  expect((await run(['settings', 'bot', 'create', 'herald'], worker)).err).toContain('a mochi named "Herald" already exists');

  // The owner may call it too.
  expect((await owner.call('agents.create', { threadId: worker, name: 'Scout' }) as AgentCreated).agent.name).toBe('Scout');
});

test('notify, watch and morningBrief cards are checked when drawn and applied to the profile and to the brief\'s routine; a change from the settings settles one', async () => {
  const { h, owner, agent, self, run, profile, cards } = await setup();
  await owner.call('turns.start', { threadId: self, prompt: 'You write too much.' });
  await waitFor(() => settled(h, self));
  // `makeAgent` leaves the mochi without its brief, as one made before it.
  const listed = (await run(['settings', 'bot'], self)).out;
  for (const line of ['notify "when-needed"', 'watch null', 'morningBrief null']) expect(listed).toContain(line);
  for (const [key, value] of [['notify', 'hourly'], ['watch', '3'], ['morningBrief', '25:00']] as const) {
    expect((await run(['settings', 'bot', 'request', key, value, '--why', 'Try.'], self)).code).not.toBe(0);
  }
  const apply = async (key: string, value: string, why: string) => {
    expect((await run(['settings', 'bot', 'request', key, value, '--why', why], self)).code).toBe(0);
    const card = cards(self).find(q => q.agentSetting?.key === key)!;
    await owner.call('agents.settings.apply', { threadId: self, questionId: card.id });
    await waitFor(() => settled(h, self));
    return card.agentSetting!;
  };
  expect(await apply('notify', 'morning-only', 'The user said: only in the morning.')).toMatchObject({ previous: 'when-needed', value: 'morning-only' });
  expect(profile().notify).toBe('morning-only');
  expect(await apply('watch', '30', 'CI flips within the half hour.')).toMatchObject({ previous: null, value: 30 });
  expect(profile().watchMinutes).toBe(30);
  const brief = () => agentMorningRoutine(h.core.workforce.records.list('routine'), agent.id);
  expect(await apply('morningBrief', '7:45', 'The user starts at eight.')).toMatchObject({ previous: null, value: '07:45' });
  const made = brief()!;
  expect(made).toMatchObject({ builtin: 'morning', enabled: true, schedule: { kind: 'daily', time: '07:45' } });
  expect(await apply('morningBrief', 'off', 'The user reads none of them.')).toMatchObject({ previous: '07:45', value: null });
  expect(brief()).toMatchObject({ id: made.id, enabled: false });
  // The owner turns it back on from its settings: the open card asking for that time settles.
  expect((await run(['settings', 'bot', 'request', 'morningBrief', '08:00', '--why', 'Back to work.'], self)).code).toBe(0);
  const open = cards(self).find(q => q.agentSetting?.key === 'morningBrief')!;
  h.core.workforce.routines.morning(agent.id, '08:00');
  await waitFor(() => !cards(self).some(q => q.id === open.id));
  expect(brief()).toMatchObject({ id: made.id, enabled: true, schedule: { kind: 'daily', time: '08:00' } });
});