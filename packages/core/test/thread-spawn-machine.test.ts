import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import type { AgentProjectAdded, AgentSpawn, ModelInfo } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import type { CoreClient } from '../src/client.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnContext, TurnResult } from '../src/drivers/types.ts';
import { invalidParams } from '../src/errors.ts';
import { agentHere } from '../src/threads/group-spawn.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

/* `boite thread new --machine`: a thread's agent starts a thread on another machine of its group. */

const cores: TestCore[] = [];
const restores: (() => void)[] = [];
afterEach(async () => { for (const h of cores.splice(0)) await h.stop(); for (const restore of restores.splice(0)) restore(); });

/** An echo driver that records every prompt and answers at once with its folder's name. */
function answering(): Map<string, string[]> {
  const prompts = new Map<string, string[]>();
  restores.push(setDriver('echo', { protocol: 'echo', startTurn(ctx: TurnContext) {
    prompts.set(ctx.thread.id, [...(prompts.get(ctx.thread.id) ?? []), ctx.prompt]);
    const id = ctx.emit.startMessage('assistant');
    ctx.emit.part(id, 0, { type: 'text', text: `Done in ${basename(ctx.thread.cwd)}` });
    ctx.emit.complete(id, 'complete');
    const result: TurnResult = { status: 'done', sessionId: `session:${ctx.thread.id}`, usage: null };
    return { done: Promise.resolve(result), stop() {} };
  } }));
  return prompts;
}

/** Two machines of one group: a thread on `desk`, a project Notes on `pc`. */
async function setup() {
  const desk = await startTestCore();
  const pc = await startTestCore();
  cores.push(desk, pc);
  const owner = await desk.connect();
  const pcOwner = await pc.connect();
  await desk.core.group.create('Home');
  await pc.core.group.join((await desk.core.group.invite()).invite);
  const pcId = pc.core.coordination.card().coreId;
  await waitFor(() => desk.core.group.peers().some(peer => peer.coreId === pcId));
  const { threadId } = await echoThread(desk, owner, 'Family helper');
  const notesPath = join(pc.dataDir, 'notes');
  mkdirSync(notesPath, { recursive: true });
  const notes = await pcOwner.call('projects.add', { path: notesPath, name: 'Notes' });
  const cli = async (args: string[], on: TestCore = desk, as = threadId) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_THREAD_ID: as, BOITE_CORE_URL: on.url, BOITE_AGENT_TOKEN: on.core.agents.tokenFor(as) }, cwd: on.dataDir });
    return { code, out, err };
  };
  return { desk, pc, owner, pcOwner, threadId, notes, notesPath, pcId, machine: pcId.slice(0, 8), cli };
}

test('a thread starts one on another machine of its group once that machine allows it, and hears its answer', async () => {
  const prompts = answering();
  const { desk, pc, owner, pcOwner, threadId, notes, notesPath, pcId, machine, cli } = await setup();
  // The user asked something: the cards land under that turn.
  await owner.call('turns.start', { threadId, prompt: 'Print my letter', clientRequestId: 'user-turn-1' });
  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');

  // Off by default, on the machine that would hold the thread: the agent is told how to ask for it.
  const refused = await cli(['thread', 'new', 'notes', 'Print the letter on the USB printer', '--machine', machine, '--request-id', 'print-1']);
  expect(refused.code).not.toBe(0);
  // Both test cores go by this computer's host name: the command names the other by a core id prefix.
  expect(refused.err).toContain(`boite settings request groupThreads true --machine ${machine} --why`);
  expect(pc.core.journal.listThreads().filter(t => t.projectId === notes.id)).toHaveLength(0);

  // The card asks about that machine's setting, and settles when its owner turns it on there.
  const asked = await cli(['settings', 'request', 'groupThreads', 'true', '--machine', machine, '--why', 'Print from the PC', '--json']);
  expect(asked.err).toBe('');
  const card = JSON.parse(asked.out) as { setting: { machine?: { coreId: string }; previous: unknown } };
  expect(card.setting).toMatchObject({ key: 'groupThreads', value: true, previous: false, page: 'machines', machine: { coreId: pcId } });
  expect(await owner.call('questions.list', { threadId })).toHaveLength(1);
  expect(desk.core.settings.get().groupThreads ?? false).toBe(false);
  await pcOwner.call('settings.set', { groupThreads: true });
  await waitFor(() => (prompts.get(threadId) ?? []).some(p => p.includes('applied: groupThreads is now true on')));
  expect(await owner.call('questions.list', { threadId })).toHaveLength(0);

  const started = await cli(['thread', 'new', 'notes', 'Print the letter on the USB printer', '--machine', machine, '--title', 'Print the letter', '--request-id', 'print-2', '--json']);
  expect(started.err).toBe('');
  const spawned = JSON.parse(started.out) as AgentSpawn;
  expect(spawned.address).toEqual({ coreId: pcId, threadId: spawned.thread.id });
  const there = pc.core.threads.require(spawned.thread.id);
  expect(there).toMatchObject({ projectId: notes.id, cwd: notesPath, title: 'Print the letter', providerId: 'echo' });
  expect(desk.core.journal.getThread(spawned.thread.id)).toBeNull();
  const first = pc.core.journal.listMessages(spawned.thread.id).find(m => m.role === 'user')!;
  expect(first.parts[0]).toMatchObject({ displayText: 'Print the letter on the USB printer', startedBy: { threadId, title: 'Family helper', project: 'test', machine: desk.core.coordination.identity().name } });
  const line = desk.core.journal.listMessages(threadId).find(m => m.role === 'system' && m.parts.some(p => p.type === 'text' && p.started));
  expect(line?.parts[0]).toMatchObject({ started: { threadId: spawned.thread.id, project: 'Notes', machine: pc.core.coordination.identity().name } });

  // Its first answer crosses back as a letter from the thread it started.
  await waitFor(() => desk.core.coordination.get(threadId).messages.some(m => m.from.threadId === spawned.thread.id));
  const letter = desk.core.coordination.get(threadId).messages.find(m => m.from.threadId === spawned.thread.id)!;
  expect(letter.text).toBe('Print the letter: done\nDone in notes');
  expect(letter.relation).toBe('started');

  // A retry answers the same thread; the started thread cannot start another until the user writes in it.
  const again = JSON.parse((await cli(['thread', 'new', 'notes', 'Print the letter on the USB printer', '--machine', machine, '--title', 'Print the letter', '--request-id', 'print-2', '--json'])).out) as AgentSpawn;
  expect(again.thread.id).toBe(spawned.thread.id);
  await desk.core.settings.set({ groupThreads: true });
  const chained = await cli(['thread', 'new', 'test', 'Another one', '--machine', desk.core.coordination.card().coreId.slice(0, 8)], pc, spawned.thread.id);
  expect(chained.err).toContain('a thread an agent started cannot start another until the user writes in it');
});

test('the answer of a thread started on another machine crosses back when both machines keep agents in their project', async () => {
  answering();
  const { desk, pc, owner, pcOwner, threadId, machine, cli } = await setup();
  await owner.call('settings.set', { coordinationReach: 'project' });
  await pcOwner.call('settings.set', { groupThreads: true, coordinationReach: 'project' });
  const started = await cli(['thread', 'new', 'notes', 'Print the letter on the USB printer', '--machine', machine, '--title', 'Print the letter', '--json']);
  expect(started.err).toBe('');
  const spawned = JSON.parse(started.out) as AgentSpawn;
  await waitFor(() => desk.core.coordination.get(threadId).messages.some(m => m.from.threadId === spawned.thread.id));
  expect(desk.core.coordination.get(threadId).messages.find(m => m.from.threadId === spawned.thread.id)).toMatchObject({ text: 'Print the letter: done\nDone in notes', relation: 'started' });
  // Nothing else of that thread leaves its machine.
  const more = await pc.core.coordination.send({ threadId: spawned.thread.id, to: { coreId: desk.core.coordination.identity().coreId, threadId }, text: 'One more thing.', requestId: 'more' }).catch((error: Error) => error);
  expect((more as Error).message).toContain('coordinationReach is "project"');
});

test('another machine stays within the caller\'s communication settings and the group', async () => {
  answering();
  const { desk, pc, owner, threadId, machine, cli } = await setup();
  await pc.core.settings.set({ groupThreads: true });
  const config = await owner.call('collaboration.get', { threadId }).then(view => view.config);

  await owner.call('collaboration.configure', { threadId, config: { ...config, remote: false } });
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine])).err).toContain('may only reach its own project');
  await owner.call('collaboration.configure', { threadId, config: { ...config, mode: 'off' } });
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine])).err).toContain('communication is off');
  await owner.call('collaboration.configure', { threadId, config: { ...config, paused: true } });
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine])).err).toContain('communication is paused');
  await owner.call('collaboration.configure', { threadId, config });

  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', 'nowhere'])).err).toContain('no machine nowhere in this group');
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', desk.core.coordination.card().coreId])).err).toContain('is this machine; leave --machine out');
  expect((await cli(['thread', 'new', 'nothing', 'Brief', '--machine', machine])).err).toContain('no project nothing');
  // A card about another machine asks only about what that machine lets the others do.
  expect((await cli(['settings', 'request', 'muteAgents', 'false', '--machine', machine, '--why', 'x'])).err).toContain('is this machine\'s own');
  expect((await cli(['settings', 'request', 'groupThreads', 'true', '--machine', machine, '--why', 'x'])).err).toContain('already true on');

  // A member's thread.start, project.add and setting operations arrive sealed or not at all, as the roster does.
  for (const operation of ['thread.start', 'project.add', 'setting.read', 'setting.changed']) {
    const body = JSON.stringify({ from: desk.core.coordination.card().coreId, to: pc.core.coordination.card().coreId, at: Date.now(), nonce: crypto.randomUUID(), operation, payload: {} });
    const clear = await fetch(`${pc.url}/agent-messages`, { method: 'POST', body, headers: { 'x-boite-peer': desk.core.coordination.card().coreId, 'x-boite-signature': desk.core.coordination.signature(Buffer.from(body)).toString('base64') } });
    expect(clear.status).toBe(400);
    expect(await clear.json()).toMatchObject({ error: 'machines of a group exchange sealed requests only' });
  }
  // A signed envelope with no operation is turned away like any malformed one.
  const blank = JSON.stringify({ from: desk.core.coordination.card().coreId, to: pc.core.coordination.card().coreId, at: Date.now(), nonce: crypto.randomUUID(), payload: {} });
  const answer = await fetch(`${pc.url}/agent-messages`, { method: 'POST', body: blank, headers: { 'x-boite-peer': desk.core.coordination.card().coreId, 'x-boite-signature': desk.core.coordination.signature(Buffer.from(blank)).toString('base64') } });
  expect([answer.status, await answer.text()]).toEqual([403, 'invalid signed message']);
});

test('a machine outside any group has no other machine to start a thread on', async () => {
  const h = await startTestCore(); cores.push(h);
  const owner = await h.connect();
  const { threadId } = await echoThread(h, owner, 'Alone');
  let err = '';
  await runCli(['thread', 'new', 'test', 'Brief', '--machine', 'pc'], { out: () => {}, err: s => { err += s; }, env: { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) }, cwd: h.dataDir });
  expect(err).toContain('this machine is in no group');
});

test('projects add --machine adds a folder of another machine there once it allows it, and a thread can then start in it', async () => {
  answering();
  const { desk, pc, owner, pcOwner, threadId, machine, cli } = await setup();
  const sitePath = join(pc.dataDir, 'site');
  mkdirSync(sitePath, { recursive: true });
  const added: string[] = [];
  pcOwner.on('project.added', (project) => { added.push(project.path); });

  // Off by default on the machine that would hold it: the agent is told how to ask, nothing is added.
  const refused = await cli(['projects', 'add', sitePath, '--machine', machine, '--name', 'Website']);
  expect(refused.code).toBe(1);
  expect(refused.err).toContain('does not let the other machines of its group add projects there');
  expect(refused.err).toContain(`boite settings request groupThreads true --machine ${machine} --why "<what the project is for>"`);
  expect(pc.core.projects.registered(sitePath)).toBeNull();

  // On there: the folder is added on that machine, and the line says where.
  await pcOwner.call('settings.set', { groupThreads: true });
  const first = await cli(['projects', 'add', sitePath, '--machine', machine, '--name', 'Website', '--json']);
  expect(first.err).toBe('');
  const site = JSON.parse(first.out) as AgentProjectAdded;
  expect(site).toMatchObject({ name: 'Website', path: sitePath, added: true, current: false, machine });
  expect(pc.core.projects.registered(sitePath)?.id).toBe(site.id);
  expect(desk.core.projects.registered(sitePath)).toBeNull();
  expect(added).toEqual([sitePath]);
  const lines = () => desk.core.journal.listMessages(threadId).filter(m => m.role === 'system' && m.parts.some(p => p.type === 'text' && p.text.startsWith('The agent added the project')));
  expect(lines().map(m => m.parts[0])).toEqual([expect.objectContaining({ text: `The agent added the project Website (${sitePath}) on ${pc.core.coordination.identity().name}.` })]);

  // Again: answered as it is there, nothing added, no new line.
  const again = await cli(['projects', 'add', sitePath, '--machine', machine]);
  expect(again.out).toContain(`machine: ${machine}`);
  expect(again.out).toContain(`Already a project on ${machine}; nothing changed.`);
  expect(added).toHaveLength(1);
  expect(lines()).toHaveLength(1);

  const spawned = JSON.parse((await cli(['thread', 'new', 'Website', 'Draft the landing page', '--machine', machine, '--json'])).out) as AgentSpawn;
  expect(pc.core.threads.require(spawned.thread.id)).toMatchObject({ projectId: site.id, cwd: sitePath });

  // The path is that machine's, checked there: absolute, an existing directory.
  expect((await cli(['projects', 'add', 'site', '--machine', machine])).err).toContain('project.add.path must be an absolute path to an existing directory on this machine');
  expect((await cli(['projects', 'add', join(pc.dataDir, 'nowhere'), '--machine', machine])).err).toContain('a project path must be an existing directory');
  expect(added).toHaveLength(1);
  expect((await owner.call('projects.list', {})).some(project => project.path === sitePath)).toBe(false);
});

test('projects add --machine stays within the caller\'s communication settings, its generation and the group', async () => {
  answering();
  const { desk, pc, owner, pcOwner, threadId, machine, cli } = await setup();
  await pc.core.settings.set({ groupThreads: true });
  const folder = join(pc.dataDir, 'gated');
  mkdirSync(folder, { recursive: true });
  const config = await owner.call('collaboration.get', { threadId }).then(view => view.config);
  await owner.call('collaboration.configure', { threadId, config: { ...config, remote: false } });
  expect((await cli(['projects', 'add', folder, '--machine', machine])).err).toContain('may only reach its own project');
  await owner.call('collaboration.configure', { threadId, config: { ...config, mode: 'off' } });
  expect((await cli(['projects', 'add', folder, '--machine', machine])).err).toContain('communication is off');
  await owner.call('collaboration.configure', { threadId, config: { ...config, paused: true } });
  expect((await cli(['projects', 'add', folder, '--machine', machine])).err).toContain('communication is paused');
  await owner.call('collaboration.configure', { threadId, config });
  expect((await cli(['projects', 'add', folder, '--machine', 'nowhere'])).err).toContain('no machine nowhere in this group');
  expect((await cli(['projects', 'add', folder, '--machine', desk.core.coordination.card().coreId])).err).toContain('is this machine; leave --machine out');
  expect(pc.core.projects.registered(folder)).toBeNull();

  // A thread an agent started, here from the other machine, adds none until the user writes in it.
  const started = JSON.parse((await cli(['thread', 'new', 'notes', 'One', '--machine', machine, '--json'])).out) as AgentSpawn;
  await waitFor(() => pc.core.threads.require(started.thread.id).status === 'idle');
  await desk.core.settings.set({ groupThreads: true });
  const deskFolder = join(desk.dataDir, 'from-pc');
  mkdirSync(deskFolder, { recursive: true });
  expect((await cli(['projects', 'add', deskFolder, '--machine', desk.core.coordination.card().coreId.slice(0, 8)], pc, started.thread.id)).err).toContain('cannot add a project until the user writes in it');
  expect(desk.core.projects.registered(deskFolder)).toBeNull();

  // From a terminal the owner reaches that machine with --core, as for thread new.
  const terminal = async (args: string[]) => {
    let out = '', err = '';
    const code = await runCli([...args, '--core', desk.url], { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_TOKEN: desk.token }, cwd: desk.dataDir });
    return { code, out, err };
  };
  const machineFlag = await terminal(['projects', 'add', folder, '--machine', machine]);
  expect(machineFlag.code).toBe(2);
  expect(machineFlag.err).toContain('projects add --machine is for an agent in a thread; from a terminal, reach that machine with --core');
  // A paired device's terminal adds there by --core, the folder as that machine names it.
  const { grant } = await pcOwner.call('pairing.grant', {});
  const { token } = pc.core.sessions.exchange(grant, { name: 'cli', version: 'test' });
  const device = async (args: string[]) => {
    let out = '', err = '';
    const code = await runCli([...args, '--core', pc.url], { out: s => { out += s; }, err: s => { err += s; }, env: { BOITE_TOKEN: token }, cwd: desk.dataDir });
    return { code, out, err };
  };
  expect((await device(['projects', 'add', folder])).err).toContain('a paired device does not add boite\'s data folder');
  const outside = mkdtempSync(join(tmpdir(), 'boite-device-add-'));
  restores.push(() => rmSync(outside, { recursive: true, force: true }));
  const viaCore = await device(['projects', 'add', outside, '--name', 'Gated']);
  expect([viaCore.code, viaCore.err]).toEqual([0, '']);
  expect(viaCore.out).toContain(`path: ${outside}`);
  expect(pc.core.projects.registered(outside)?.name).toBe('Gated');
  // A relative folder is not resolved here, on another machine's terms: that core refuses it.
  expect((await device(['projects', 'add', 'gated'])).err).toContain('projects.add.path must be an absolute path to an existing directory on this machine');
});

test('the owner turning the switch off while the worktree is prepared stops the thread before its first turn', async () => {
  const prompts = answering();
  const { pc, machine, cli, notes, notesPath } = await setup();
  await pc.core.settings.set({ groupThreads: true });
  const entered = Promise.withResolvers<void>(), release = Promise.withResolvers<void>();
  const threads = pc.core.threads;
  const create = threads.create.bind(threads);
  threads.createInWorktree = async (params) => {
    const { worktree: _worktree, ...base } = params;
    entered.resolve();
    await release.promise;
    return create(base);
  };
  const started = cli(['thread', 'new', 'notes', 'Brief', '--machine', machine, '--worktree']);
  await entered.promise;
  await pc.core.settings.set({ groupThreads: false });
  release.resolve();
  expect((await started).err).toContain('does not let the other machines of its group start threads there');
  expect(prompts.size).toBe(0);
  // The thread made for the worktree goes with the refusal.
  expect(pc.core.journal.listThreads().filter(thread => thread.cwd.startsWith(notesPath) || thread.projectId === notes.id)).toHaveLength(0);
});

test('a card about another machine draws what that machine has, even when the owner flipped it while the read came back', async () => {
  answering();
  const { desk, pc, owner, threadId, machine, cli } = await setup();
  await owner.call('turns.start', { threadId, prompt: 'Print my letter', clientRequestId: 'user-turn-1' });
  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');
  const announcements: Promise<unknown>[] = [];
  const announce = pc.core.coordination.request.bind(pc.core.coordination);
  pc.core.coordination.request = ((peer, operation, payload) => {
    const sent = announce(peer, operation, payload);
    if (operation === 'setting.changed') announcements.push(sent);
    return sent;
  }) as typeof pc.core.coordination.request;
  // The PC answers, then its owner flips the switch and its announcement lands before that answer does.
  let flipTo = true;
  const read = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await read(peer, operation, payload);
    if (operation === 'setting.read') {
      const heard = announcements.length;
      await pc.core.settings.set({ groupThreads: flipTo });
      await waitFor(() => announcements.length > heard);
      await Promise.all(announcements);
    }
    return answer;
  }) as typeof desk.core.coordination.request;
  const ask = () => cli(['settings', 'request', 'groupThreads', 'true', '--machine', machine, '--why', 'Print']);

  // Read false, flipped on: there is nothing left to ask.
  expect((await ask()).err).toContain('groupThreads is already true on');
  expect(await owner.call('questions.list', { threadId })).toHaveLength(0);
  // Read true, flipped off: the card asks, from false.
  flipTo = false;
  expect((await ask()).code).toBe(0);
  const [card] = await owner.call('questions.list', { threadId });
  expect(card?.setting).toMatchObject({ key: 'groupThreads', value: true, previous: false });
});

test('an agent hears of the builds of other machines only for a machine with a fleet', async () => {
  answering();
  const { desk, owner, threadId, machine, cli } = await setup();
  await owner.call('turns.start', { threadId, prompt: 'Build it', clientRequestId: 'user-turn-1' });
  await waitFor(() => desk.core.threads.require(threadId).status === 'idle');
  const ask = (...there: string[]) => cli(['settings', 'request', 'groupBuilds', 'true', ...there, '--why', 'Build it']);

  // This core has none, and its settings do not say the key at all.
  const listed = await cli(['settings', 'machines']);
  expect(listed.out).toContain('groupBots ');
  expect(listed.out).not.toContain('groupBuilds');
  expect((await ask()).err).toContain('this machine has no fleet');
  expect((await cli(['settings', 'request', 'nothing', 'true', '--why', 'Build it'])).err).not.toContain('groupBuilds');
  // Nor has the other, which says nothing of one.
  expect((await ask('--machine', machine)).err).toContain('has no fleet');
  expect(await owner.call('questions.list', { threadId })).toHaveLength(0);

  // The Rust core of a machine with a fleet says that it can.
  const read = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = (async (peer, operation, payload) => {
    const answer = await read(peer, operation, payload);
    return operation === 'setting.read' ? { ...(answer as object), able: true } : answer;
  }) as typeof desk.core.coordination.request;
  expect((await ask('--machine', machine)).code).toBe(0);
  const [card] = await owner.call('questions.list', { threadId });
  expect(card?.setting).toMatchObject({ key: 'groupBuilds', value: true, previous: false });
});

/* `--model`, `--effort` and `--speed` on `thread new`, here and on another machine. */

const TWIN_MODELS: ModelInfo[] = [
  { id: 'twin-a', name: 'Twin A', default: true, effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }], default: 'high' } },
  { id: 'twin-b', name: 'Twin B', effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'max', label: 'Max' }], default: 'max' } },
];

/** A second provider on the echo driver, signed in, that the calling thread does not run on. */
async function twinProvider(h: TestCore, owner: CoreClient, protocol = 'echo'): Promise<void> {
  const shipped = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8')) as Record<string, unknown>;
  mkdirSync(join(h.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(h.dataDir, 'providers', 'twin.json'), JSON.stringify({ ...shipped, id: 'twin', name: 'Twin', shortName: 'Twin', protocol, models: TWIN_MODELS }));
  expect((await owner.call('providers.reload', {})).rejected).toEqual([]);
  h.core.accounts.ensureDefaults();
}

test('thread new --model starts on that model of this machine, and refuses one it lacks with the list', async () => {
  answering();
  const { desk, owner, threadId, cli } = await setup();
  await twinProvider(desk, owner);
  const started = await cli(['thread', 'new', 'test', 'Read the parser', '--model', 'twin/twin-b', '--effort', 'low', '--request-id', 'model-1', '--json']);
  expect(started.err).toBe('');
  const spawned = JSON.parse(started.out) as AgentSpawn;
  expect(desk.core.threads.require(spawned.thread.id)).toMatchObject({ providerId: 'twin', model: 'twin-b', effort: 'low' });

  const before = desk.core.journal.listThreads().length;
  const unknown = await cli(['thread', 'new', 'test', 'Read the parser', '--model', 'nothing-like-it', '--request-id', 'model-2']);
  expect(unknown.err).toContain('model: no installed model matches "nothing-like-it"; run boite delegate models');
  const refusal = await desk.core.threads.spawns.spawn({ threadId, project: 'test', prompt: 'Read the parser', model: 'nothing-like-it', requestId: 'model-3' }).catch((error: unknown) => error);
  expect(refusal).toMatchObject({ data: { field: 'model', expected: expect.arrayContaining(['echo/echo', 'twin/twin-a', 'twin/twin-b']) } });
  expect((await cli(['thread', 'new', 'test', 'Read the parser', '--model', 'twin/twin-b', '--effort', 'high', '--request-id', 'model-4'])).err).toContain('effort: twin/twin-b has no "high" level; expected low, max');
  expect(desk.core.journal.listThreads()).toHaveLength(before);
});

test('thread new --machine --model starts on that machine\'s model, read from it, and refuses one it lacks before anything starts', async () => {
  answering();
  const { desk, pc, pcOwner, threadId, notes, machine, cli } = await setup();
  await twinProvider(pc, pcOwner);
  // Off on the PC: its models are not read either, and the agent is told how to ask.
  const off = await cli(['delegate', 'models', '--machine', machine]);
  expect(off.err).toContain(`boite settings request groupThreads true --machine ${machine} --why`);
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine, '--model', 'twin/twin-b'])).err).toContain(`boite settings request groupThreads true --machine ${machine} --why`);
  await pc.core.settings.set({ groupThreads: true });

  // This machine has no twin provider: the list is the PC's, its own model marked.
  const listed = await cli(['delegate', 'models', '--machine', machine]);
  expect(listed.err).toBe('');
  expect(listed.out).toContain(`models a thread on ${machine} can run on: boite thread new <project> "<brief>" --machine ${machine} --model <provider/model>`);
  expect(listed.out).toContain('twin/twin-b "Twin B" effort=low|max (default max)');
  expect(listed.out).toContain('echo/echo "Echo" effort=low|high (default high) [this conversation]');
  expect((await cli(['delegate', 'models'])).out).not.toContain('twin/');

  const started = await cli(['thread', 'new', 'notes', 'Print the letter', '--machine', machine, '--model', 'twin-b', '--effort', 'low', '--request-id', 'remote-model-1', '--json']);
  expect(started.err).toBe('');
  const spawned = JSON.parse(started.out) as AgentSpawn;
  expect(pc.core.threads.require(spawned.thread.id)).toMatchObject({ projectId: notes.id, providerId: 'twin', model: 'twin-b', effort: 'low' });

  // A model the PC lacks: refused with the PC's list, and no thread.start is sent.
  // Two machines that just met also swap their mochis, about 2 s later: that request is not counted.
  const asked: string[] = [];
  const request = desk.core.coordination.request.bind(desk.core.coordination);
  desk.core.coordination.request = ((peer, operation, payload) => { if (operation !== 'bot.roster') asked.push(operation); return request(peer, operation, payload); }) as typeof desk.core.coordination.request;
  const before = pc.core.journal.listThreads().length;
  const missing = await cli(['thread', 'new', 'notes', 'Print the letter', '--machine', machine, '--model', 'echo/missing', '--request-id', 'remote-model-2']);
  expect(missing.err).toContain(`model: no installed model matches "echo/missing"; run boite delegate models --machine ${machine}`);
  const refusal = await desk.core.threads.spawns.spawn({ threadId, project: 'notes', prompt: 'Print', machine, model: 'echo/missing', requestId: 'remote-model-3' }).catch((error: unknown) => error);
  expect(refusal).toMatchObject({ data: { field: 'model', expected: expect.arrayContaining(['echo/echo', 'twin/twin-a', 'twin/twin-b']) } });
  expect(asked).toEqual(['delegation.catalog', 'delegation.catalog']);
  expect(pc.core.journal.listThreads()).toHaveLength(before);

  // The PC itself starts a strict request on exactly its model or not at all, never its default.
  const peer = desk.core.group.peers().find(member => member.coreId === pc.core.coordination.card().coreId)!;
  const strict = { from: { threadId, title: 'Family helper', projectId: 'p', project: 'test' }, project: 'notes', prompt: 'Brief', title: 'Brief', worktree: false, requestId: 'strict-1', agent: { providerId: 'twin', model: 'twin-c', effort: null, speed: null, permissionMode: 'default', strict: true } };
  expect(await thrown(request(peer, 'thread.start', strict))).toThrow('twin/twin-c is not a model of');
  expect(pc.core.journal.listThreads()).toHaveLength(before);
});

test('a strict start carrying an ACP agent\'s own level, saved when it was a level, starts on no level as it does here', async () => {
  const pc = await startTestCore();
  cores.push(pc);
  await twinProvider(pc, await pc.connect(), 'acp');
  const agent = { providerId: 'twin', model: 'twin-a', effort: 'default', speed: null, permissionMode: 'default', strict: true } as const;
  expect(agentHere(pc.core, { agent }, 'pc')).toMatchObject({ model: 'twin-a', effort: null });
  expect(() => agentHere(pc.core, { agent: { ...agent, effort: 'max' } }, 'pc')).toThrow('twin/twin-a has no "max" level on pc; expected low, high');
});

test('a member whose Boite has no model list is reported too old before anything starts there', async () => {
  answering();
  const { pc, machine, cli } = await setup();
  await pc.core.settings.set({ groupThreads: true });
  // As an older core answers an operation it does not know.
  pc.core.threads.spawns.catalogFor = async () => { throw invalidParams('operation: expected directory, deliver, receipt, search, read, group.sync, group.push, relay.*, thread.start, setting.* or bot.*'); };
  const before = pc.core.journal.listThreads().length;
  const spawned = await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine, '--model', 'echo/echo']);
  expect(spawned.err).toContain('is too old to start threads on a model chosen from another machine; the owner updates it in Settings, Machines and updates');
  expect((await cli(['delegate', 'models', '--machine', machine])).err).toContain('is too old to list its models for another machine');
  expect(pc.core.journal.listThreads()).toHaveLength(before);
  // Without --model nothing is read first: the thread starts as before.
  expect((await cli(['thread', 'new', 'notes', 'Brief', '--machine', machine])).err).toBe('');
});
