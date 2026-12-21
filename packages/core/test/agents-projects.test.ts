import { afterEach, expect, spyOn, test } from 'bun:test';
import { mkdirSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { AgentLetter, AgentProfile, AgentWatch, ProjectThreadRow } from '@boite/contracts';
import { thrown } from './settle.ts';
import { runCli } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { connect } from '../src/client.ts';
import { NOTICE_BATCH_MS } from '../src/agents/runtime.ts';
import { EVENT_HEADER } from '../src/agents/runtime.ts';
import { makeAgent, settled } from './agent-fixture.ts';
import { echoThread, removeDir, startTestCore, waitFor, type TestCore } from './harness.ts';

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

/**
 * An echo driver that records every prompt. It answers with its folder's name,
 * fails a prompt that says FAIL-ME, and keeps quiet on events.
 */
function answering(): Map<string, string[]> {
  const prompts = new Map<string, string[]>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const failing = ctx.prompt.includes('FAIL-ME') && !ctx.prompt.includes(EVENT_HEADER);
    const id = ctx.emit.startMessage('assistant');
    ctx.emit.part(id, 0, { type: 'text', text: ctx.prompt.includes(EVENT_HEADER) ? '[quiet] read the events' : `Done in ${basename(ctx.thread.cwd)}` });
    ctx.emit.complete(id, 'complete');
    const result: TurnResult = failing ? { status: 'error', error: 'Asked to fail', sessionId: null, usage: null } : { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    return { done: Promise.resolve(result), stop() {} };
  } }));
  return prompts;
}

async function setup(entrusted: ('test' | 'Other' | 'Notes')[] = ['test', 'Other']) {
  const h = await startTestCore(); cores.push(h);
  const owner = await h.connect();
  const { threadId: worker, accountId } = await echoThread(h, owner, 'Worker');
  const project = h.core.threads.require(worker).projectId!;
  const thread = (title: string, projectId: string) => owner.call('threads.create', { projectId, providerId: 'echo', accountId, title });
  const folder = (name: string) => { const path = join(h.dataDir, name); mkdirSync(path, { recursive: true }); return path; };
  const notes = await owner.call('projects.add', { path: folder('notes'), name: 'Notes' });
  const other = await owner.call('projects.add', { path: folder('other'), name: 'Other' });
  const outside = (await thread('Outside', notes.id)).id;
  const ids = { test: project, Other: other.id, Notes: notes.id };
  const made = await makeAgent(h, owner, { projectIds: entrusted.map(name => ids[name]), selection: { providerId: 'echo', accountId, model: 'echo', effort: null, permissionMode: 'default' } });
  let agent = made.agent;
  const self = made.threadId;
  const run = async (args: string[], env: Record<string, string>) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env, cwd: h.dataDir });
    // Bun 1.4.2 on Windows can free a closed socket's poll request twice when the next
    // connection opens in the same tick (uv__fast_poll_process_poll_req): let the close land first.
    await Bun.sleep(5);
    return { code, out, err };
  };
  /** The agent, from its own thread, or the agent of another thread. */
  const cli = (args: string[], as = self) => run(args, { BOITE_THREAD_ID: as, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(as) });
  /** The owner at a terminal, reaching the core by address with the token in the environment. */
  const terminal = (args: string[]) => run([...args, '--core', h.url], { BOITE_TOKEN: h.token });
  const off = async (threadId: string) => owner.call('collaboration.configure', { threadId, config: { ...h.core.coordination.config(threadId), mode: 'off' } });
  const entrust = async (names: ('test' | 'Other' | 'Notes')[]) => {
    const current = h.core.workforce.records.get('profile', agent.id);
    agent = await owner.call('agents.profile.save', { id: agent.id, expectedRevision: current.revision, value: { ...current, projectIds: names.map(name => ids[name]) } });
    return agent;
  };
  /** The facts waiting for the agent's next event turn. */
  const facts = () => h.core.agentRuntime.facts(agent.id);
  /** Makes the waiting facts due now, the way their delay running out would. */
  const hurry = () => {
    const pending = (h.core.agentRuntime as unknown as { pending: Map<string, { facts: { notBefore: number }[] }> }).pending.get(agent.id);
    for (const fact of pending?.facts ?? []) fact.notBefore = 0;
  };
  const events = () => h.core.journal.listTurns(self).filter(t => t.execution?.operation === 'event');
  return { h, owner, self, worker, outside, project, notes, other, cli, terminal, off, entrust, facts, hurry, events, thread, agent: () => agent as AgentProfile };
}

function lines(threadId: string, h: TestCore): string[] {
  return h.core.journal.listMessages(threadId).filter(m => m.role === 'system').flatMap(m => m.parts.flatMap(p => p.type === 'text' ? [p.text] : []));
}

test('a mochi cannot start a conversation in an inactive project or bring it back by starting there', async () => {
  const { h, owner, self, notes } = await setup([]);
  await owner.call('projects.archive', { projectId: notes.id, archived: true });
  const spawn = (project: string) => owner.call('agent.spawn', { threadId: self, project, prompt: 'Read this', requestId: project });
  expect(await thrown(spawn(notes.id))).toThrow('open project');
  expect(h.core.projects.require(notes.id).archived).toBe(true);
  expect(await thrown(spawn(h.core.projects.drafts().id))).toThrow('open project');
});

test('a thread the mochi started locally only reports from an active project', async () => {
  const { h, owner, agent, worker, project } = await setup([]);
  const projects = h.core.workforce.projects;
  projects.follow(agent().id, worker, 'started');
  expect(projects.urgent(agent().id, worker)).toBe(true);
  await owner.call('threads.move', { threadId: worker, projectId: h.core.projects.drafts().id });
  expect(projects.mayHear(agent(), worker)).toBe(false);
  await owner.call('threads.move', { threadId: worker, projectId: project });
  expect(projects.urgent(agent().id, worker)).toBe(true);
});

test('stale assignments do not block profile edits or direct thread access and never subscribe to unrelated failures', async () => {
  answering();
  const { h, owner, agent, outside, self, worker, facts } = await setup(['test']);
  const saved = await owner.call('agents.profile.save', { id: agent().id, expectedRevision: agent().revision,
    value: { ...agent(), projectIds: Array.from({ length: 54 }, (_, i) => 'missing-' + i) } });
  expect(saved.projectIds ?? []).toEqual([]);
  expect(h.core.workforce.projects.over(self, outside)?.id).toBe(saved.id);
  h.core.workforce.setLimits({ paused: true });
  await owner.call('turns.start', { threadId: worker, prompt: 'FAIL-ME' });
  await waitFor(() => h.core.journal.lastTurn(worker)?.status === 'error');
  expect(facts()).toEqual([]);
});

test('a mochi gets a thread whose folder is gone out of waiting with the choices the owner has', async () => {
  answering(); const { h, notes, other, cli, thread } = await setup(['Notes', 'Other']);
  const worker = (await thread('Worker', notes.id)).id;
  const gone = notes.path;
  await removeDir(gone);

  const still = await cli(['thread', 'recover', worker, 'check']);
  expect(still).toMatchObject({ code: 0, err: '' });
  expect(still.out).toContain(`folder-gone=${JSON.stringify(gone)}`);
  expect(still.out).toContain(`folder still gone: ${gone}`);
  expect((await cli(['thread', 'show', worker])).out).toContain(`folder-gone=${JSON.stringify(gone)}`);
  expect((await cli(['thread', 'recover', worker, 'folder', 'missing-project'])).code).not.toBe(0);

  const moved = await cli(['thread', 'recover', worker, 'folder', 'Other']);
  expect(moved).toMatchObject({ code: 0, err: '' });
  expect(moved.out).not.toContain('folder-gone=');
  expect(h.core.threads.require(worker)).toMatchObject({ projectId: other.id, cwd: other.path });
  expect(lines(worker, h)).toContain(`Moved to ${other.path} by Ada, a mochi: its folder was gone.`);
});

test('a personal mochi drives active project threads; deleting and permissions stay the owner\'s', async () => {
  answering(); const { h, owner, self, worker, outside, notes, cli, entrust, agent } = await setup();
  const listed = JSON.parse((await cli(['threads', '--json'])).out) as { rows: ProjectThreadRow[]; desk: AgentWatch[] };
  expect(listed.rows.map(row => row.id).sort()).toEqual([worker, outside].sort());
  expect(listed.desk).toEqual([]);
  // An explicitly followed thread appears once, including when filtered by project.
  h.core.workforce.watch({ agentId: agent().id, watchThreadId: outside, watched: true });
  const rowsOut = (await cli(['threads', 'list'])).out.trim().split('\n');
  expect(rowsOut).toContain(`${worker} idle "Worker" project="test" machine=here`);
  expect(rowsOut).toHaveLength(2);
  expect((await cli(['threads', '--project', 'Notes'])).out.trim()).toBe(rowsOut.find(line => line.startsWith(outside))!);
  h.core.workforce.watch({ agentId: agent().id, watchThreadId: outside, watched: false });
  expect((await cli(['thread', 'show', outside])).err).toBe('');
  expect((await cli(['thread', 'show', self])).err).toContain('is not an accessible project conversation');

  expect((await cli(['thread', 'archive', worker])).code).toBe(0);
  expect(h.core.threads.require(worker).archived).toBe(true);
  expect((await cli(['threads', '--archived'])).out).toContain(worker);
  // Finished, a thread of its projects still reads by the address a mention gives it.
  expect((await cli(['threads', 'read', `@${worker}`])).code).toBe(0);
  await cli(['thread', 'unarchive', worker]);
  await cli(['thread', 'rename', worker, 'Ship the release']);
  expect(h.core.threads.require(worker).title).toBe('Ship the release');
  expect((await cli(['thread', 'move', 'Other', worker])).code).toBe(0);
  await waitFor(() => h.core.journal.getProject(h.core.threads.require(worker).projectId!)?.name === 'Other');
  expect((await cli(['thread', 'move', 'Notes', worker])).err).toBe('');
  expect(lines(worker, h).some(text => text === 'Archived by Ada, a mochi.')).toBe(true);
  expect(lines(worker, h).some(text => text.startsWith('Renamed "Ship the release" by Ada'))).toBe(true);

  expect((await cli(['thread', 'remove', worker])).err).toContain("deleting a thread is the owner's");
  expect((await cli(['allow', worker, 'perm_x'])).err).toContain("deciding a tool permission is the owner's");
  expect(h.core.journal.getThread(worker)).not.toBeNull();

  // Clearing legacy assignments has no effect. Archived projects stop being accessible.
  await entrust([]);
  expect((await cli(['threads'])).out).toContain(outside);
  await owner.call('projects.archive', { projectId: notes.id });
  expect((await cli(['thread', 'show', outside])).code).not.toBe(0);
  await owner.call('projects.archive', { projectId: notes.id, archived: false });
  // An ordinary thread lists what coordination lets it reach, the bot's own thread among them now that it starts on.
  const reached = await cli(['threads'], outside);
  expect([reached.code, reached.err]).toEqual([0, '']);
  expect(reached.out).toContain(`${self}  "Ada"`);
  expect((await cli(['threads', '--archived'], outside)).out).toBe('threads: none\n');
  expect(notes.name).toBe('Notes');
});

test('an ordinary agent sorts local Done and archived threads without starting work or changing unreachable threads', async () => {
  const { h, owner, worker, outside, notes, cli, thread, off } = await setup();
  const done = (await thread('Finished', notes.id)).id;
  const saved = (await thread('For later', notes.id)).id;
  const hidden = (await thread('Private', notes.id)).id;
  await off(hidden);
  await owner.call('settings.set', { coordinationReach: 'project' });
  for (const id of [worker, done, saved, hidden]) await owner.call('threads.archive', { threadId: id, onlyIfIdle: id === done });
  const list = () => cli(['threads', '--archived'], outside);
  const reopen = (id: string) => cli(['thread', 'unarchive', id], outside);
  const listed = await list();
  expect(listed.err).toBe('');
  expect(listed.out).toContain(`${done} idle,done "Finished"`);
  expect(listed.out).toContain(`${saved} idle,archived "For later"`);
  expect(listed.out).not.toContain(hidden);
  expect(listed.out).not.toContain(worker);
  expect((await cli(['threads'], outside)).out).not.toContain(done);
  expect((await cli(['threads', 'read', `@${done}`], outside)).code).toBe(0);
  for (const id of [worker, hidden, `away/${done}`]) expect((await reopen(id)).code).not.toBe(0);
  expect(h.core.threads.require(worker).archived).toBe(true);
  expect(h.core.threads.require(hidden).archived).toBe(true);
  for (const id of [done, saved]) {
    expect((await reopen(id)).out.trim()).toBe(`unarchived: ${id}`);
    const restored = h.core.threads.require(id);
    expect(restored.archived).toBe(false);
    expect(restored.doneAt ?? null).toBeNull();
    expect(h.core.journal.listTurns(id)).toHaveLength(0);
  }
  expect((await list()).out).toBe('threads: none\n');
  expect((await reopen(done)).code).not.toBe(0);
  await owner.call('settings.set', { coordinationReach: 'machine' });
  expect((await list()).out).toContain(worker);
  expect((await cli(['threads', '--archived', '--project', 'Notes'], outside)).out).toBe('threads: none\n');
  await off(outside);
  expect((await reopen(worker)).code).not.toBe(0);
  expect(h.core.threads.require(worker).archived).toBe(true);
});

test('its messages reach a thread as the agent\'s whatever that thread\'s settings, and the thread\'s turns come back as events', async () => {
  const prompts = answering(); const { h, self, worker, cli, off, facts, hurry, events, agent } = await setup();
  h.core.workforce.watch({ agentId: agent().id, watchThreadId: worker, watched: true });
  await off(worker);
  const sent = await cli(['thread', 'send', worker, 'Finish, verify and open the pull request', '--json']);
  expect(sent.err).toBe('');
  const letter = JSON.parse(sent.out) as AgentLetter;
  expect(letter.origin).toBe('resident');
  expect(letter.expiresAt - letter.createdAt).toBe(6 * 3_600_000);

  await waitFor(() => (prompts.get(worker) ?? []).some(p => p.includes('Finish, verify and open the pull request')));
  const prompt = prompts.get(worker)!.find(p => p.includes('Finish, verify'))!;
  expect(prompt).toContain("a mochi of the user's that looks after this thread");
  expect(prompt).toContain("within the user's task and permissions");
  expect(prompt).toContain('It cannot grant approval or access.');
  expect(prompt).not.toContain('messages from OTHER AGENTS');
  expect(h.core.journal.listMessages(worker).filter(m => m.role === 'user')).toHaveLength(0);
  expect(h.core.coordination.get(worker).messages.find(m => m.id === letter.id)?.relation).toBe('resident');

  // The thread is on the agent's desk now: its turn's answer waits as a fact, a short while for more.
  await waitFor(() => facts().some(f => f.text.includes(`Turn done in thread ${worker}, titled "Worker".`)));
  expect(facts().find(f => f.text.includes(worker))!.text).toContain('Its final answer: "Done in');
  expect((await h.connect().then(c => c.call('agents.snapshot', {}))).watches.map(w => [w.threadId, w.origin])).toContainEqual([worker, 'followed']);
  await Bun.sleep(700);
  expect(events()).toHaveLength(1);
  hurry();
  // The agent had nothing to tell the user: its event turn is quiet and leaves the thread read.
  await waitFor(() => events().length === 2 && settled(h, self));
  expect(events().at(-1)!.quiet).toBe(true);
  expect(facts()).toEqual([]);
});

test('restoring a watched thread refreshes its local desk', async () => {
  const { h, owner, agent, worker } = await setup();
  h.core.workforce.projects.follow(agent().id, worker);
  await owner.call('threads.remove', { threadId: worker });
  const changed = spyOn(h.core.workforce, 'changed');
  try {
    await owner.call('threads.restore', { threadId: worker });
    expect(changed).toHaveBeenCalled();
    expect(h.core.workforce.projects.follows(agent().id, worker)).toBe(true);
  } finally { changed.mockRestore(); }
});

test('a local turn queued just before an unwatch produces no fact', async () => {
  answering();
  const { h, owner, agent, worker, facts } = await setup();
  h.core.workforce.setLimits({ paused: true });
  await owner.call('turns.start', { threadId: worker, prompt: 'Check the totals' });
  await waitFor(() => h.core.journal.lastTurn(worker)?.status === 'done');
  const projects = h.core.workforce.projects;
  projects.follow(agent().id, worker);
  const turn = h.core.journal.lastTurn(worker)!;
  h.core.bus.emit('turn.finished', turn);
  projects.unfollow(agent().id, worker);
  await Promise.resolve();
  expect(facts().some(fact => fact.key === `turn:${turn.id}`)).toBe(false);
});

test('a local mochi receipt and follow commit together and a retry respects an unwatch', async () => {
  const { h, self, worker, agent } = await setup();
  const to = h.core.coordination.get(worker).self;
  const send = (requestId: string) => h.core.coordination.send({ threadId: self, to, text: 'Review', requestId });
  const db = h.core.journal.db;
  db.exec("CREATE TRIGGER fail_follow BEFORE INSERT ON settings WHEN NEW.key LIKE 'resident-follow:%' BEGIN SELECT RAISE(ABORT, 'no room'); END");
  const failed = await send('failed');
  expect(failed.status).toBe('rejected');
  expect(db.query("SELECT 1 FROM coordination_letters WHERE direction = 'in' AND id = ?").get(failed.id)).toBeNull();
  db.exec('DROP TRIGGER fail_follow');
  const sent = await send('retry');
  const projects = h.core.workforce.projects;
  expect(projects.unfollow(agent().id, worker)).toBe(true);
  expect((await send('retry')).id).toBe(sent.id);
  expect(projects.follows(agent().id, worker)).toBe(false);
});

test('a local letter rejected during delivery leaves no follow after the project reopens', async () => {
  const { h, self, worker, project, agent } = await setup();
  const to = h.core.coordination.get(worker).self;
  const sending = h.core.coordination.send({ threadId: self, to, text: 'Review', requestId: 'race' });
  h.core.projects.archive(project, true);
  expect((await sending).status).toBe('rejected');
  h.core.projects.archive(project, false);
  expect(h.core.workforce.projects.follows(agent().id, worker)).toBe(false);
});

test('a held backlog never hides the mochi\'s letter behind it, and archiving the project keeps that letter away', async () => {
  const prompts = answering(); const { h, owner, self, worker, project, thread } = await setup();
  const peer = (await thread('Peer', project)).id;
  await owner.call('collaboration.configure', { threadId: worker, config: { ...h.core.coordination.config(worker), paused: true } });
  const to = h.core.coordination.get(worker).self;
  const status = (id: string) => h.core.coordination.get(worker).messages.find(letter => letter.id === id)?.status;
  // More ordinary letters than one delivery batch, all held by the pause.
  const held = [];
  for (let n = 0; n < 5; n++) held.push(await h.core.coordination.send({ threadId: peer, to, text: `Ordinary letter ${n}`, requestId: `ordinary-${n}` }));
  const resident = await h.core.coordination.send({ threadId: self, to, text: 'Entrusted mochi instruction', requestId: 'resident' });
  expect(resident.origin).toBe('resident');
  await waitFor(() => (prompts.get(worker) ?? []).some(prompt => prompt.includes('Entrusted mochi instruction')));
  await waitFor(() => status(resident.id) === 'delivered');
  expect(held.map(letter => status(letter.id))).toEqual(held.map(() => 'received'));
  expect(prompts.get(worker)!.some(prompt => prompt.includes('Ordinary letter'))).toBe(false);
  await waitFor(() => settled(h, worker));

  // Received while nothing delivers, then the project leaves the bot's care: it never reaches the thread.
  const deliver = spyOn(h.core.coordination as unknown as { deliver(threadId: string): Promise<void> }, 'deliver').mockResolvedValue(undefined);
  const late = await h.core.coordination.send({ threadId: self, to, text: 'Instruction after revocation', requestId: 'late' }).finally(() => undefined);
  await owner.call('projects.archive', { projectId: project });
  deliver.mockRestore();
  await h.core.coordination.wait(worker, undefined, 0);
  await Bun.sleep(100);
  expect(status(late.id)).not.toBe('delivered');
  expect(prompts.get(worker)!.some(prompt => prompt.includes('Instruction after revocation'))).toBe(false);
  expect(held.map(letter => status(letter.id))).toEqual(held.map(() => 'received'));
});

test('failures, questions and results arrive only for followed threads, and unwatch drops pending facts', async () => {
  answering(); const { h, owner, worker, outside, project, thread, facts, agent } = await setup(['test']);
  // Held, so the facts stay waiting where the test can read them.
  h.core.workforce.setLimits({ paused: true });
  const quiet = (await thread('Quiet', project)).id;
  await owner.call('turns.start', { threadId: quiet, prompt: 'Build it' });
  await owner.call('turns.start', { threadId: outside, prompt: 'FAIL-ME elsewhere' });
  await waitFor(() => h.core.journal.lastCompletedAt(quiet) !== null && h.core.threads.require(outside).status !== 'running');
  expect(facts()).toHaveLength(0);

  const watch = (watched: boolean) => {
    for (const watchThreadId of [worker, quiet]) h.core.workforce.watch({ agentId: agent().id, watchThreadId, watched });
  };
  watch(true);
  await owner.call('turns.start', { threadId: worker, prompt: 'FAIL-ME please' });
  await waitFor(() => facts().length === 1);
  const asker = await connect(h.url, h.core.agents.tokenFor(quiet));
  try {
    const { questionId } = await asker.call('questions.ask', { threadId: quiet, text: 'Merge now?', options: ['Yes', 'No'] });
    await waitFor(() => facts().some(f => f.text.includes(questionId)));
    expect(facts().map(f => f.key)).toEqual([expect.stringMatching(/^turn:/), `ask:${questionId}`]);
    expect(facts()[0]!.text).toContain(`Turn error in thread ${worker}, titled "Worker"`);
    expect(facts()[1]!.text).toContain('Question: "Merge now?"');
    // The ask follows the batch delay on a watched thread.
    const pending = (h.core.agentRuntime as unknown as { pending: Map<string, { facts: { key: string; at: number; notBefore: number }[] }> }).pending.get(agent().id)!;
    const ask = pending.facts.find(f => f.key === `ask:${questionId}`)!;
    expect(ask.notBefore - ask.at).toBe(NOTICE_BATCH_MS);
    watch(false);
    expect(facts()).toEqual([]);
  } finally { asker.close(); }
});

test('a mochi with default settings wakes for a thread it started or watches, and holds the turns of a thread it only wrote to', async () => {
  const prompts = answering(); const { h, owner, self, worker, cli, facts, hurry, events } = await setup(['test']);
  // B: the bot answers a question of a thread of its project, which puts it on its desk.
  await owner.call('turns.start', { threadId: worker, prompt: 'Start B' });
  await waitFor(() => settled(h, worker));
  const asker = await connect(h.url, h.core.agents.tokenFor(worker));
  try {
    const { questionId } = await asker.call('questions.ask', { threadId: worker, text: 'Merge now?', options: ['Yes', 'No'] });
    expect(facts().some(f => f.key === `ask:${questionId}`)).toBe(false);
    expect((await cli(['answer', worker, questionId, 'Yes'])).err).toBe('');
  } finally { asker.close(); }
  expect((await owner.call('agents.snapshot', {})).watches.find(w => w.threadId === worker)?.origin).toBe('touched');
  await owner.call('turns.start', { threadId: worker, prompt: 'Build B' });
  await waitFor(() => facts().some(f => f.key.startsWith('turn:') && f.text.includes(worker)) && settled(h, worker));
  // A: a thread the bot started.
  const before = events().length;
  const started = await cli(['thread', 'new', 'test', 'Build A']);
  const a = /thread: (\S+)/.exec(started.out)![1]!;
  await waitFor(() => facts().some(f => f.text.includes(a)));
  hurry();
  await waitFor(() => events().length === before + 1 && settled(h, self));
  await Bun.sleep(700);
  expect(events()).toHaveLength(before + 1);
  const prompt = prompts.get(self)!.at(-1)!;
  expect(prompt).toContain(`Turn done in thread ${a}`);
  expect(prompt).not.toContain(worker);
  // B's turns wait for the bot's next routine.
  expect(facts().some(f => f.key.startsWith('turn:') && f.text.includes(worker))).toBe(true);
  // Watching B makes it its business: B's next turn wakes it.
  expect((await cli(['bot', 'watch', worker])).err).toBe('');
  expect((await owner.call('agents.snapshot', {})).watches.find(w => w.threadId === worker)?.origin).toBe('followed');
  const held = facts().length;
  const waiting = facts().find(f => f.key.startsWith('turn:') && f.text.includes(worker))!.key;
  await owner.call('turns.start', { threadId: worker, prompt: 'Again B' });
  // The thread's new turn takes the place of the one that waited for the routine.
  await waitFor(() => facts().length === held && !facts().some(f => f.key === waiting) && settled(h, worker));
  hurry();
  await waitFor(() => events().length === before + 2 && settled(h, self));
  expect(prompts.get(self)!.at(-1)!).toContain(`Turn done in thread ${worker}`);
});

test('it starts threads in its projects, and the thread\'s first answer comes back as an event', async () => {
  const prompts = answering(); const { h, owner, other, cli, facts, agent } = await setup(['Other']);
  const started = await cli(['thread', 'new', 'Other', 'Write the release notes']);
  expect(started.err).toBe('');
  expect(started.out).toContain('It is on your desk; each turn it ends wakes you with an event');
  const id = /thread: (\S+)/.exec(started.out)![1]!;
  expect(h.core.threads.require(id).projectId).toBe(other.id);
  await waitFor(() => (prompts.get(id) ?? []).length > 0);
  expect(prompts.get(id)![0]).toContain('started by Ada, a mochi of the user\'s');
  expect(h.core.workforce.projects.follows(agent().id, id)).toBe(true);
  expect((await owner.call('agents.snapshot', {})).watches.find(w => w.threadId === id)).toMatchObject({ origin: 'started', projectId: other.id });
  await waitFor(() => facts().some(f => f.text.includes(id)));
});

test('a mochi starts and drives threads without subscribing to their neighbors', async () => {
  const prompts = answering(); const { h, owner, notes, outside, cli, entrust, agent } = await setup(['Other']);
  const started = await cli(['thread', 'new', 'Notes', 'Write the notes']);
  expect(started.err).toBe('');
  const id = /thread: (\S+)/.exec(started.out)![1]!;
  expect(h.core.threads.require(id).projectId).toBe(notes.id);
  await waitFor(() => (prompts.get(id) ?? []).length > 0);
  expect(prompts.get(id)![0]).toContain('started by Ada, a mochi of the user\'s');
  expect((await owner.call('agents.snapshot', {})).watches.find(w => w.threadId === id)).toMatchObject({ origin: 'started', projectId: notes.id });
  await waitFor(() => h.core.threads.require(id).status === 'idle');
  // Full control follows the thread it started, outside its projects.
  expect((await cli(['thread', 'show', id])).err).toBe('');
  const sent = await cli(['thread', 'send', id, 'Add the changelog', '--json']);
  expect(sent.err).toBe('');
  expect((JSON.parse(sent.out) as AgentLetter).origin).toBe('resident');
  await waitFor(() => (prompts.get(id) ?? []).some(p => p.includes('Add the changelog')));
  await waitFor(() => h.core.threads.require(id).status === 'idle');
  expect((await cli(['thread', 'rename', id, 'Notes, written'])).err).toBe('');
  expect((await cli(['threads'])).out).toContain(`${id} idle "Notes, written" project="Notes" machine=here`);
  expect(h.core.workforce.projects.follows(agent().id, outside)).toBe(false);
  expect((await cli(['thread', 'show', outside])).err).toBe('');
  // Legacy saves do not change the watch.
  await entrust([]);
  const again = await cli(['thread', 'new', 'Notes', 'Write more notes']);
  expect(again.err).toBe('');
  expect((await cli(['thread', 'done', id])).out).toContain(`${id} idle,done`);
  expect(h.core.workforce.projects.follows(agent().id, id)).toBe(true);
});

test('the agent wakes a thread whose turn failed and puts it in Done once it is', async () => {
  const prompts = answering(); const { h, worker, cli, terminal } = await setup();
  h.core.threads.startTurn(worker, 'FAIL-ME');
  await waitFor(() => h.core.threads.require(worker).status === 'error');
  expect((await cli(['thread', 'send', worker, 'Resume the recovery batch'])).err).toBe('');
  await waitFor(() => (prompts.get(worker) ?? []).some(p => p.includes('Resume the recovery batch')));
  await waitFor(() => h.core.threads.require(worker).status === 'idle');

  const done = await cli(['thread', 'done', worker]);
  expect(done.err).toBe('');
  expect(done.out).toContain(`${worker} idle,done`);
  expect(h.core.threads.require(worker).doneAt).toBeNumber();
  expect(lines(worker, h)).toContain('Marked done by Ada, a mochi.');
  // The owner's terminal marks done too; a plain archive stays out of the Done list.
  await terminal(['thread', 'unarchive', worker]);
  await terminal(['thread', 'archive', worker]);
  expect((await terminal(['threads', '--archived'])).out).toContain(`${worker} idle,archived`);
  expect((await terminal(['thread', 'done', worker])).out).toContain(`done: ${worker}`);
  expect(h.core.threads.require(worker).doneAt).toBeNumber();
});

test('the owner drives every thread from a terminal, and what it sends is its own prompt', async () => {
  answering(); const { h, worker, outside, project, terminal } = await setup();
  const listed = await terminal(['threads']);
  expect(listed.err).toBe('');
  expect(listed.out).toContain(worker);
  expect(listed.out).toContain(outside);
  expect((await terminal(['projects'])).out).toContain('"Notes"');

  expect((await terminal(['thread', 'send', worker, 'Please rebase'])).err).toBe('');
  await waitFor(() => h.core.journal.listMessages(worker).some(m => m.role === 'user' && m.parts.some(p => p.type === 'text' && p.text === 'Please rebase')));

  const created = await terminal(['thread', 'new', 'test', 'Plan the nightly']);
  expect(created.err).toBe('');
  const id = /thread: (\S+)/.exec(created.out)![1]!;
  expect(h.core.threads.require(id).projectId).toBe(project);
  await waitFor(() => h.core.journal.listMessages(id).some(m => m.role === 'user'));

  await terminal(['thread', 'archive', outside]);
  expect(h.core.threads.require(outside).archived).toBe(true);
  const shown = await terminal(['thread', 'show', worker]);
  expect(shown.err).toBe('');
  expect(shown.out).toContain('last answer: Done in');
  // Without a token in the environment the address alone opens nothing.
  let err = '';
  expect(await runCli(['threads', '--core', h.url], { out: () => undefined, err: s => { err += s; }, env: {}, cwd: h.dataDir })).toBe(1);
  expect(err).toContain('--core needs the token in BOITE_TOKEN');
  // The token never crosses a network in cleartext.
  err = '';
  expect(await runCli(['threads', '--core', 'http://192.0.2.10:3773'], { out: () => undefined, err: s => { err += s; }, env: { BOITE_TOKEN: h.token }, cwd: h.dataDir })).toBe(1);
  expect(err).toContain('expected https://, or http:// on loopback or a Tailscale address');
});
