/*
 * What a paired phone, or an agent that went off, is worth. The gate lives in
 * one place, so this walks every method the core registers rather than a
 * hand-written list: anything absent from `DEVICE_METHODS` must be refused to a
 * session and anything absent from `AGENT_METHODS` to an agent, including a
 * method added after this test was written.
 */

import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, parse } from 'node:path';
import { DEVICE_HOME_CREDENTIAL_STORES, type RpcMethodName } from '@boite/contracts';
import { connect } from '../src/client.ts';
import * as paths from '../src/paths.ts';
import { AGENT_METHODS, DEVICE_METHODS } from '@boite/contracts';
import { assertAllowed } from '../src/access.ts';
import type { Connection } from '../src/router.ts';
import { assertDeviceFile, assertDeviceProjectFolder, assertDeviceReadable } from '../src/workdir.ts';
import { echoThread, startTestCore, testProject } from './harness.ts';
import type { TestCore } from './harness.ts';
import { rejection, thrown } from './settle.ts';

let harness: TestCore;

beforeEach(async () => {
  harness = await startTestCore();
});

afterEach(async () => {
  await harness.stop();
});

function deviceConnection(): Connection {
  return {
    id: 'con_test',
    subscriptions: new Set(),
    identity: { principal: 'session', sessionId: 'ses_test', threadId: null },
    sendEvent: () => undefined,
    close: () => undefined,
  };
}

function agentConnection(threadId: string): Connection {
  return { ...deviceConnection(), identity: { principal: 'agent', sessionId: null, threadId } };
}

/** A real paired device: a grant minted by the owner, exchanged once. */
async function pairedDevice(): Promise<Awaited<ReturnType<typeof connect>>> {
  const owner = await harness.connect();
  const { grant } = await owner.call('pairing.grant', {});
  return await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
}

/** What the live core has and this one, kept as the way back, does not get. */
const RUST_ONLY: ReadonlySet<RpcMethodName> = new Set<RpcMethodName>([
  'questions.askAndWait', 'questions.withdraw', 'incidents.fix', 'subscriptionProxy.logo', 'messages.find',
  'screens.list', 'screens.stream', 'screens.take', 'screens.input', 'screens.release'
]);

describe('the access gate', () => {
  test('paired phones discover and refresh account models without opening owner settings', async () => {
    const owner = await harness.connect();
    const account = (await owner.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    const phone = await pairedDevice();
    try {
      const params = { providerId: 'echo', accountId: account.id };
      const expected = await owner.call('providers.probe', params);
      expect((await phone.call('providers.probe', params)).models).toEqual(expected.models);
      expect((await phone.call('providers.probe', { ...params, refresh: true })).models).toEqual(expected.models);
      expect(await thrown(phone.call('providers.probe', { ...params, accountId: 'missing' }))).toThrow('account');
      expect(await thrown(phone.call('providers.reload', {}))).toThrow('owner only');
      expect(await thrown(phone.call('accounts.add', { providerId: 'echo', label: 'Phone' }))).toThrow('owner only');
    } finally { phone.close(); }
  });

  test('paired phones read the limit bars the core holds, but never make it ask the providers', async () => {
    const owner = await harness.connect();
    const phone = await pairedDevice();
    try {
      expect(await phone.call('quotas.list', {})).toEqual(await owner.call('quotas.list', {}));
      expect(await phone.call('quotas.list', { refresh: false })).toBeArray();
      expect((await phone.call('subscriptionProxy.quotas', {})).status).toBe('off');
      expect(await thrown(phone.call('quotas.list', { refresh: true }))).toThrow('quotas.list: paired devices read the last reading; refresh must be false or absent');
      expect(await thrown(phone.call('subscriptionProxy.quotas', { refresh: true }))).toThrow('refresh must be false or absent');
      const account = (await owner.call('accounts.list', {}))[0]!;
      expect(await thrown(phone.call('quotas.configure', { accountId: account.id, enabled: false }))).toThrow('owner only');
      expect(await thrown(phone.call('quotas.reset', { accountId: account.id, confirmed: true }))).toThrow('owner only');
    } finally { phone.close(); }
  });

  test('paired phones can focus a conversation, but agent sockets cannot', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const phone = await pairedDevice();
    const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
    try {
      expect(await phone.call('threads.focus', { threadId })).toEqual({ ok: true });
      expect(await phone.call('threads.focus', { threadId: null })).toEqual({ ok: true });
      let rejected: Error | null = null;
      try { await agent.call('threads.focus', { threadId }); }
      catch (error) { rejected = error as Error; }
      expect(rejected?.message).toContain('threads.focus');
    } finally { phone.close(); agent.close(); }
  });

  test('a paired device reads and opens agents, and talks to them through their threads, never as one', () => {
    expect(() => assertAllowed('agents.snapshot', deviceConnection(), {})).not.toThrow();
    expect(() => assertAllowed('agents.open', deviceConnection(), { agentId: 'agt_profile_x' })).not.toThrow();
    for (const method of ['agents.memory.note', 'agents.routine.save', 'agents.watch', 'agents.profile.save'] as const) {
      expect(() => assertAllowed(method, deviceConnection(), {})).toThrow('owner');
    }
  });
  test('agent sockets cannot receive owner broadcasts or another thread activity', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
    const seen: string[] = [];
    agent.onAny(name => seen.push(name));
    try {
      harness.core.bus.emit('core.log', { level: 'info', message: 'private diagnostic', at: Date.now() });
      harness.core.bus.emit('account.login', { accountId: 'other-account', state: 'running', output: 'private login output', url: 'https://example.test/login', exitCode: null });
      harness.core.bus.emit('thread.updated', harness.core.threads.require(threadId));
      harness.core.bus.emit('thread.activity', { threadId: 'another-thread', activity: { goal: null, loop: null, tasks: [] } });
      harness.core.bus.emit('thread.activity', { threadId, activity: { goal: null, loop: null, tasks: [] } });
      harness.core.bus.emit('delegation.changed', { threadId: 'another-thread' });
      harness.core.bus.emit('delegation.changed', { threadId });
      // The response follows every event on this socket, with no timing guess.
      await agent.call('agent.where', { threadId });
      expect(seen).toEqual(['thread.activity']);
    } finally { agent.close(); }
  });

  test('device sockets receive readable state and limits, but no login output, trace or diagnostics', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const phone = await pairedDevice();
    await phone.call('threads.subscribe', { threadId });
    const seen: string[] = [];
    phone.onAny(name => seen.push(name));
    try {
      const scheduler = phone.next('scheduler.updated');
      harness.core.bus.emit('account.login', { accountId: 'other-account', state: 'running', output: 'private login output', url: 'https://example.test/login', exitCode: null });
      harness.core.bus.emit('core.log', { level: 'error', message: 'private diagnostic', at: Date.now() });
      harness.core.bus.emit('process.focusPushed', { threadId: 'private-thread', pid: 123, title: 'private window', restored: true, at: Date.now() });
      harness.core.bus.emit('quotas.updated', []);
      harness.core.bus.emit('quotas.progress', { requestId: 'private-read', quota: {
        accountId: 'private-account', providerId: 'claude', providerName: 'Claude', label: 'Private', enabled: true,
        status: 'ready', windows: [], checkedAt: 1, error: null,
      } });
      harness.core.bus.emit('settings.updated', harness.core.settings.get());
      harness.core.bus.emit('delegation.changed', { threadId: 'another-thread' });
      harness.core.bus.emit('delegation.changed', { threadId });
      harness.core.bus.emit('scheduler.updated', harness.core.scheduler.state());
      expect(await scheduler).toEqual(harness.core.scheduler.state());
      await phone.call('settings.get', {});
      // Startup can also deliver a coalesced scheduler snapshot during this fixture.
      expect(seen.filter(name => name !== 'scheduler.updated')).toEqual(['quotas.updated', 'quotas.progress', 'settings.updated', 'delegation.changed']);
    } finally { phone.close(); }
  });

  test('every method outside DEVICE_METHODS is refused to a session, the gate being the only list', () => {
    const connection = deviceConnection();
    const owner: Connection = { ...connection, identity: { principal: 'owner', sessionId: null, threadId: null } };
    const refusedNames: RpcMethodName[] = [];
    for (const method of harness.core.router.methods()) {
      // The owner calls everything, always.
      expect(() => assertAllowed(method, owner)).not.toThrow();
      if (DEVICE_METHODS.has(method)) {
        expect(() => assertAllowed(method, connection)).not.toThrow();
        continue;
      }
      expect(() => assertAllowed(method, connection)).toThrow(`${method} is for the owner only`);
      refusedNames.push(method);
    }
    // Guard against a gate that refuses nothing because the router was empty.
    expect(refusedNames.length).toBeGreaterThan(20);
    // The Add a project form works from a phone; what it browses and adds is checked in projects.ts.
    expect(refusedNames).not.toContain('projects.add');
    expect(refusedNames).toContain('accounts.add');
    expect(refusedNames).toContain('settings.set');
    expect(refusedNames).toContain('accounts.login');
    expect(refusedNames).toContain('resources.killTree');
    expect(refusedNames).toContain('trace.get');
  });

  test('every name in DEVICE_METHODS is a method the core really registers', () => {
    const registered = new Set(harness.core.router.methods());
    for (const method of DEVICE_METHODS) expect(registered.has(method)).toBe(!RUST_ONLY.has(method));
  });

  test('an agent reaches exactly AGENT_METHODS, on its own thread and nowhere else', () => {
    const connection = agentConnection('thr_own');
    const reached: RpcMethodName[] = [];
    for (const method of harness.core.router.methods()) {
      if (AGENT_METHODS.has(method)) {
        expect(() => assertAllowed(method, connection, { threadId: 'thr_own' })).not.toThrow();
        // Its own thread or nothing: another thread id, and no thread id at all.
        expect(() => assertAllowed(method, connection, { threadId: 'thr_other' })).toThrow(
          `${method} is for thread thr_own, not thread thr_other`,
        );
        expect(() => assertAllowed(method, connection, {})).toThrow(`${method} is for thread thr_own`);
        reached.push(method);
        continue;
      }
      expect(() => assertAllowed(method, connection, { threadId: 'thr_own' })).toThrow(
        `${method} is not one of the agent's methods`,
      );
    }
    expect([...reached].sort()).toEqual([...AGENT_METHODS.keys()].filter((method) => !RUST_ONLY.has(method)).sort());
    // The ones it is worth saying out loud: writing a file, confirming a card,
    // reading the trace, and following another thread's events.
    for (const owned of ['files.write', 'todos.remove', 'trace.get', 'threads.subscribe'] as RpcMethodName[]) {
      expect(AGENT_METHODS.has(owned)).toBe(false);
    }
  });

  test('every name in AGENT_METHODS is a method the core really registers, and carries a reason', () => {
    const registered = new Set(harness.core.router.methods());
    for (const [method, reason] of AGENT_METHODS) {
      expect(registered.has(method)).toBe(!RUST_ONLY.has(method));
      expect(reason.length).toBeGreaterThan(10);
    }
  });

  test('an agent connection is refused an owner method and another thread over the wire', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const other = await harness.core.threads.create({
      projectId: harness.core.projects.require(harness.core.threads.require(threadId).projectId).id,
      providerId: 'echo',
      accountId: harness.core.threads.require(threadId).accountId,
      title: 'another thread',
    });
    const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId), {
      client: { name: 'boite-cli', version: 'test' },
    });
    try {
      expect(agent.principal).toBe('agent');
      expect(agent.threadId).toBe(threadId);
      expect(await agent.call('agent.where', { threadId })).toMatchObject({ threadId });
      const failures: string[] = [];
      const attempts: (() => Promise<unknown>)[] = [
        () => agent.call('files.write', { threadId, path: 'from-the-agent.txt', text: 'no' }),
        () => agent.call('trace.get', { threadId }),
        // What `boite server check` asks from a thread (#991).
        () => agent.call('core.updateStatus', {}),
        () => agent.call('agent.where', { threadId: other.id }),
        () => agent.call('todos.list', { threadId: other.id }),
      ];
      for (const attempt of attempts) {
        try {
          await attempt();
          failures.push('none');
        } catch (error) {
          failures.push((error as Error).message);
        }
      }
      expect(failures).toEqual([
        "files.write is not one of the agent's methods: it is for the owner only",
        "trace.get is not one of the agent's methods: it is for the owner only",
        "core.updateStatus is not one of the agent's methods: it is for the owner only",
        `agent.where is for thread ${threadId}, not thread ${other.id}`,
        `todos.list is for thread ${threadId}, not thread ${other.id}`,
      ]);
    } finally {
      agent.close();
    }
  });

  test('a paired device adds a project over the wire, and stays refused on the three others it used to reach', async () => {
    const phone = await pairedDevice();
    const owner = await harness.connect();
    const home = mkdtempSync(join(tmpdir(), 'boite-device-projects-'));
    try {
      // The Add a project form from a phone: browse to a folder of this machine, then add it.
      const folder = join(home, 'From the phone');
      mkdirSync(folder);
      expect((await phone.call('projects.browse', { path: home })).directories.map(entry => entry.name)).toEqual(['From the phone']);
      const added = owner.next('project.added');
      const project = await phone.call('projects.add', { path: `  ${folder}  `, name: ' Phone project ' });
      expect(project).toMatchObject({ name: 'Phone project', path: folder });
      expect((await added).id).toBe(project.id);
      // The same folder again answers the project, from either side.
      expect((await phone.call('projects.add', { path: folder })).id).toBe(project.id);

      // This core checks the path it is handed: absolute, an existing directory.
      expect(await thrown(phone.call('projects.add', { path: 'relative/folder' }))).toThrow('projects.add.path must be an absolute path to an existing directory on this machine');
      expect(await thrown(phone.call('projects.add', { path: join(home, 'missing') }))).toThrow('a project path must be an existing directory');
      writeFileSync(join(home, 'file.txt'), 'not a folder');
      expect(await thrown(phone.call('projects.add', { path: join(home, 'file.txt') }))).toThrow('a project path must be an existing directory');
      expect(await thrown(phone.call('projects.add', { path: folder, name: 'x'.repeat(1025) }))).toThrow('projects.add.name must be');

      // A device's reads start from its projects: never boite's data folder, nor one that holds keys.
      mkdirSync(join(harness.dataDir, 'inside'));
      expect(await thrown(phone.call('projects.add', { path: harness.dataDir }))).toThrow('a paired device does not add boite\'s data folder');
      expect(await thrown(phone.call('projects.add', { path: join(harness.dataDir, 'inside') }))).toThrow('a paired device does not add boite\'s data folder');
      mkdirSync(join(home, '.ssh', 'keys'), { recursive: true });
      expect(await thrown(phone.call('projects.add', { path: join(home, '.SSH', 'keys') }))).toThrow('a paired device does not add a folder that holds keys or tokens');
      // The owner's own app is not held to the device's rules.
      expect((await owner.call('projects.add', { path: join(home, '.ssh', 'keys') })).path).toBe(join(home, '.ssh', 'keys'));
      // This machine's home folder, a parent of it and a disk root hold every login.
      for (const path of [homedir(), dirname(homedir()), parse(homedir()).root]) {
        expect(await thrown(phone.call('projects.add', { path }))).toThrow('a paired device does not add the home folder');
      }
      // The device's form says it in its own words, by this reason.
      const kept = await phone.call('projects.add', { path: homedir() }).catch((error: { rpc?: { data?: unknown } }) => error.rpc?.data);
      expect(kept).toMatchObject({ field: 'path', reason: 'device-kept' });

      const failures: string[] = [];
      const attempts: (() => Promise<unknown>)[] = [
        () => phone.call('settings.set', { listenOnLan: true }),
        () => phone.call('accounts.add', { providerId: 'echo', label: 'from the phone' }),
      ];
      for (const attempt of attempts) {
        try {
          await attempt();
          failures.push('none');
        } catch (error) {
          failures.push((error as Error).message);
        }
      }
      expect(failures).toEqual([
        'settings.set is for the owner only',
        'accounts.add is for the owner only',
      ]);
      // Nothing else went through: the gate runs before the handler.
      expect((await owner.call('projects.list', {})).map(entry => entry.path).sort()).toEqual([folder, join(home, '.ssh', 'keys')].sort());
      expect(harness.core.settings.get().listenOnLan).toBe(false);
      expect((await owner.call('accounts.list', {})).some(account => account.label === 'from the phone')).toBe(false);
    } finally {
      phone.close();
      rmSync(home, { recursive: true, force: true });
    }
  });

  test('a paired device still reads threads and answers the agent', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const phone = await pairedDevice();
    try {
      expect((await phone.call('threads.list', {})).map((thread) => thread.id)).toEqual([threadId]);
      const finished = phone.next<'turn.finished'>('turn.finished', (turn) => turn.threadId === threadId, 10_000);
      await phone.call('turns.start', { threadId, prompt: 'from the phone' });
      expect((await finished).status).toBe('done');
    } finally {
      phone.close();
    }
  });

  test('a paired device opens a reasoning step its page sent as a preview', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const text = 'The phone reads the rest of this step when it opens. '.repeat(12);
    harness.core.journal.putMessage({ id: 'msg_thought', threadId, turnId: 'trn_seed', role: 'assistant', parts: [{ type: 'thinking', text, startedAt: 1, finishedAt: 2 }], state: 'complete', createdAt: 5_000 });
    const phone = await pairedDevice();
    try {
      const page = await phone.call('threads.get', { threadId, compactThinking: true });
      expect(page.messages.find((message) => message.id === 'msg_thought')!.parts[0]).toMatchObject({ type: 'thinking', textDeferred: true });
      expect(await phone.call('messages.thinking', { threadId, messageId: 'msg_thought', partIndex: 0 })).toEqual({ text });
    } finally {
      phone.close();
    }
  });

  test('a thread the phone creates reaches the computer at once, without a subscription', async () => {
    const owner = await harness.connect();
    const project = await testProject(harness, owner);
    const account = (await owner.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    const phone = await pairedDevice();
    try {
      const created = owner.next<'thread.created'>('thread.created', (thread) => thread.title === 'from the phone', 5_000);
      const thread = await phone.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', title: 'from the phone' });
      expect((await created).id).toBe(thread.id);
      // Its first turn moves the computer's row too, though the computer never opened it.
      const updated = owner.next<'thread.updated'>('thread.updated', (row) => row.id === thread.id && row.status === 'idle' && row.lastUserMessageAt !== null, 10_000);
      await phone.call('turns.start', { threadId: thread.id, prompt: 'hello' });
      expect((await updated).id).toBe(thread.id);
    } finally {
      phone.close();
    }
  });
});

/** The fixture's own git identity: the machine's config is not the test's business. */
function git(cwd: string, ...args: string[]): void {
  const run = Bun.spawnSync({
    cmd: ['git', ...args], cwd, stdout: 'pipe', stderr: 'pipe', windowsHide: true,
    env: { ...process.env, GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@boite.invalid', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@boite.invalid' },
  });
  if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
}

/** A repository with one committed file changed since, and a thread working in `cwd` (the root by default). */
async function repoThread(owner: Awaited<ReturnType<TestCore['connect']>>, cwd?: (root: string) => string): Promise<{ root: string; threadId: string }> {
  const root = join(harness.dataDir, 'repo');
  mkdirSync(root);
  git(root, 'init', '-q');
  writeFileSync(join(root, 'a.txt'), 'one\n');
  git(root, 'add', '.');
  git(root, 'commit', '-qm', 'first');
  writeFileSync(join(root, 'a.txt'), 'two\n');
  const project = await owner.call('projects.add', { path: root, name: 'repo' });
  const account = (await owner.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
  const thread = await owner.call('threads.create', {
    projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', title: 'repo', ...(cwd ? { cwd: cwd(root) } : {}),
  });
  return { root, threadId: thread.id };
}

describe('a paired device reads a thread\'s changes and files', () => {
  test('it reads the status, a diff, a directory and a file, and writes nothing', async () => {
    const owner = await harness.connect();
    const { root, threadId } = await repoThread(owner);
    writeFileSync(join(harness.dataDir, 'outside.txt'), 'secret\n');
    const phone = await pairedDevice();
    try {
      expect((await phone.call('git.status', { threadId })).changes.map((change) => change.path)).toEqual(['a.txt']);
      expect(await phone.call('git.diff', { threadId, path: 'a.txt' })).toMatchObject({ oldText: 'one\n', newText: 'two\n' });
      expect(await phone.call('git.diff', { threadId, path: 'a.txt', ref: 'HEAD' })).toMatchObject({ newText: 'two\n' });
      expect((await phone.call('files.list', { threadId })).map((entry) => entry.name)).toContain('a.txt');
      expect(await phone.call('files.read', { threadId, path: 'a.txt' })).toMatchObject({ kind: 'text', text: 'two\n' });

      // No writing, no history beyond HEAD, nothing outside the working tree.
      expect(await thrown(phone.call('files.write', { threadId, path: 'a.txt', text: 'from the phone' }))).toThrow('files.write is for the owner only');
      expect(await thrown(phone.call('git.diff', { threadId, path: 'a.txt', ref: 'HEAD~1' }))).toThrow('HEAD only');
      expect(await thrown(phone.call('git.diff', { threadId, path: 'a.txt', ref: '--output=x' }))).toThrow('HEAD only');
      expect(await thrown(phone.call('files.read', { threadId, path: '../outside.txt' }))).toThrow('leaves the thread\'s working directory');
      expect(await thrown(phone.call('files.read', { threadId, path: join(harness.dataDir, 'outside.txt') }))).toThrow('leaves the thread\'s working directory');
      expect(await thrown(phone.call('files.list', { threadId, path: '..' }))).toThrow('leaves the thread\'s working directory');
      expect(await thrown(phone.call('git.diff', { threadId, path: '../outside.txt' }))).toThrow('leaves the thread\'s working directory');
      expect(readFileSync(join(root, 'a.txt'), 'utf8')).toBe('two\n');
      // The owner still diffs against any revision.
      expect(await owner.call('git.diff', { threadId, path: 'a.txt', ref: 'HEAD' })).toMatchObject({ oldText: 'one\n' });
    } finally {
      phone.close();
    }
  });

  test('it leaves credential files and the git folder to the owner', async () => {
    const owner = await harness.connect();
    const { root, threadId } = await repoThread(owner);
    mkdirSync(join(root, '.ssh'));
    const secrets = ['.env', '.env.local', '.envrc', '.dev.vars', 'id_ed25519', 'server.pem', '.pgpass', '.htpasswd', 'terraform.tfvars', 'terraform.tfstate', 'release.jks', 'debug.keystore'];
    for (const name of [...secrets, '.env.example', 'terraform.tfvars.example', '.ssh/config']) writeFileSync(join(root, name), 'token\n');
    const phone = await pairedDevice();
    try {
      for (const path of [...secrets, '.ssh/config', '.git/config']) {
        expect(await thrown(phone.call('files.read', { threadId, path }))).toThrow('credential files');
      }
      expect(await thrown(phone.call('files.list', { threadId, path: '.git' }))).toThrow('credential files');
      expect(await thrown(phone.call('git.diff', { threadId, path: '.env' }))).toThrow('credential files');
      // A credential renamed and rewritten since HEAD: the origin git reads for the old side is checked
      // too, when the device names it and when the core takes it from the status.
      writeFileSync(join(root, 'deploy.pem'), 'inert fixture, not a key\n');
      git(root, 'add', 'deploy.pem');
      git(root, 'commit', '-qm', 'fixture');
      git(root, 'mv', 'deploy.pem', 'notes.txt');
      writeFileSync(join(root, 'notes.txt'), 'notes\n');
      expect(await thrown(phone.call('git.diff', { threadId, path: 'notes.txt' }))).toThrow('credential files');
      expect(await thrown(phone.call('git.diff', { threadId, path: 'notes.txt', oldPath: 'deploy.pem' }))).toThrow('credential files');
      expect(await owner.call('git.diff', { threadId, path: 'notes.txt' })).toMatchObject({ oldPath: 'deploy.pem', oldText: 'inert fixture, not a key\n' });
      expect(await phone.call('files.read', { threadId, path: '.env.example' })).toMatchObject({ kind: 'text' });
      expect(await phone.call('files.read', { threadId, path: 'terraform.tfvars.example' })).toMatchObject({ kind: 'text' });
      expect(await owner.call('files.read', { threadId, path: '.env' })).toMatchObject({ kind: 'text', text: 'token\n' });
    } finally {
      phone.close();
    }
  });

  test('a thread in a subfolder diffs local renames and reads arrivals as additions, through a link to its folder too', async () => {
    const owner = await harness.connect();
    // Windows drops a trailing space from a folder name; elsewhere it is part of it.
    const space = process.platform === 'win32' ? '' : ' ';
    const root = join(harness.dataDir, `repo${space}`);
    const cwd = join(root, `notes${space}`, 'docs');
    mkdirSync(cwd, { recursive: true });
    git(root, 'init', '-q');
    writeFileSync(join(cwd, 'a.md'), 'one\n');
    mkdirSync(join(cwd, 'old'));
    writeFileSync(join(cwd, 'old', 'c.md'), 'inert notes in the old folder\n');
    writeFileSync(join(root, 'incoming.md'), 'inert notes before the move\n');
    writeFileSync(join(root, 'top.md'), 'top\n');
    git(root, 'add', '.');
    git(root, 'commit', '-qm', 'first');
    git(cwd, 'mv', 'a.md', 'b.md');
    writeFileSync(join(cwd, 'b.md'), 'two\n');
    // A file now stands where the origin's folder was: its path ends at a file, not a folder.
    git(cwd, 'mv', join('old', 'c.md'), 'c.md');
    rmSync(join(cwd, 'old'), { recursive: true, force: true });
    writeFileSync(join(cwd, 'old'), 'inert file where the folder was\n');
    git(root, 'mv', 'incoming.md', join(`notes${space}`, 'docs', 'arrived.md'));
    writeFileSync(join(cwd, 'arrived.md'), 'inert notes after the move\n');
    writeFileSync(join(root, 'top.md'), 'changed\n');
    // The project is named through a link, as macOS names `/private/var` through `/var`:
    // a moved origin is on no disk, so only its folder resolves.
    const linked = join(harness.dataDir, 'linked-docs');
    symlinkSync(cwd, linked, process.platform === 'win32' ? 'junction' : 'dir');
    const project = await owner.call('projects.add', { path: linked, name: 'docs' });
    const account = (await owner.call('accounts.list', {})).find((entry) => entry.providerId === 'echo');
    const { id: threadId } = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', title: 'docs' });
    const phone = await pairedDevice();
    try {
      for (const client of [owner, phone]) {
        const { changes } = await client.call('git.status', { threadId });
        expect(changes.find((change) => change.path === 'b.md')).toMatchObject({ status: 'renamed', oldPath: 'a.md' });
        expect(changes.find((change) => change.path === '../../top.md')).toMatchObject({ status: 'modified', additions: 1, deletions: 1 });
        expect(await client.call('git.diff', { threadId, path: 'b.md' })).toMatchObject({ status: 'renamed', oldPath: 'a.md', oldText: 'one\n', newText: 'two\n' });
        expect(await client.call('git.diff', { threadId, path: 'b.md', oldPath: 'a.md' })).toMatchObject({ oldPath: 'a.md', oldText: 'one\n', newText: 'two\n' });
        const replaced = { status: 'renamed', oldPath: 'old/c.md', oldText: 'inert notes in the old folder\n' };
        expect(await client.call('git.diff', { threadId, path: 'c.md' })).toMatchObject(replaced);
        expect(await client.call('git.diff', { threadId, path: 'c.md', oldPath: 'old/c.md' })).toMatchObject(replaced);
        const arrived = changes.find((change) => change.path === 'arrived.md')!;
        expect(arrived).toMatchObject({ status: 'added', oldPath: null });
        const addition = { status: 'added', oldPath: null, oldText: null, newText: 'inert notes after the move\n' };
        expect(await client.call('git.diff', { threadId, path: arrived.path, oldPath: arrived.oldPath })).toMatchObject(addition);
        expect(await client.call('git.diff', { threadId, path: arrived.path })).toMatchObject(addition);
        expect(await thrown(client.call('git.diff', { threadId, path: arrived.path, oldPath: '../../incoming.md' })))
          .toThrow("git.diff oldPath leaves the thread's working directory");
      }
    } finally {
      phone.close();
    }
  });

  test('a rename\'s origin is held to the name HEAD records, not to where a link in the tree now leads', async () => {
    const owner = await harness.connect();
    const { root, threadId } = await repoThread(owner);
    mkdirSync(join(root, '.aws'));
    writeFileSync(join(root, '.aws', 'notes.txt'), 'inert fixture, not a credential\n');
    mkdirSync(join(root, 'drafts'));
    writeFileSync(join(root, 'drafts', 'e.txt'), 'inert draft\n');
    git(root, 'add', '.');
    git(root, 'commit', '-qm', 'fixture');
    git(root, 'mv', '.aws/notes.txt', 'moved.txt');
    // And `drafts` is now a link to nothing: where its file would lie is unknown.
    git(root, 'mv', 'drafts/e.txt', 'e.txt');
    rmSync(join(root, 'drafts'), { recursive: true, force: true });
    symlinkSync(join(root, 'nowhere'), join(root, 'drafts'), process.platform === 'win32' ? 'junction' : 'dir');
    writeFileSync(join(root, 'moved.txt'), 'moved\n');
    // `.aws` is now a link to an ordinary folder holding a file of the same name.
    rmSync(join(root, '.aws'), { recursive: true, force: true });
    mkdirSync(join(root, 'public'));
    writeFileSync(join(root, 'public', 'notes.txt'), 'public\n');
    symlinkSync(join(root, 'public'), join(root, '.aws'), process.platform === 'win32' ? 'junction' : 'dir');
    const phone = await pairedDevice();
    try {
      expect(await thrown(phone.call('git.diff', { threadId, path: 'moved.txt' }))).toThrow('credential files');
      expect(await thrown(phone.call('git.diff', { threadId, path: 'moved.txt', oldPath: '.aws/notes.txt' }))).toThrow('credential files');
      expect(await owner.call('git.diff', { threadId, path: 'moved.txt' })).toMatchObject({ oldPath: '.aws/notes.txt', oldText: 'inert fixture, not a credential\n' });
      for (const oldPath of [undefined, 'drafts/e.txt']) {
        expect(await thrown(phone.call('git.diff', { threadId, path: 'e.txt', ...(oldPath ? { oldPath } : {}) }))).toThrow("outside the thread's working directory");
      }
      expect(await owner.call('git.diff', { threadId, path: 'e.txt' })).toMatchObject({ oldPath: 'drafts/e.txt', oldText: 'inert draft\n' });
    } finally {
      phone.close();
    }
  });

  test('a project the owner made at the home folder keeps every hidden entry of it from the device', () => {
    // The check resolves paths and reads nothing, so the real home folder is safe to name here.
    const home = homedir();
    const core = { dataDir: harness.dataDir, providers: harness.core.providers, accounts: harness.core.accounts, threads: { require: () => ({ cwd: home, projectId: 'p' }) }, projects: { require: () => ({ id: 'p', path: home }) }, settings: { get: () => ({}) } } as unknown as Parameters<typeof assertDeviceFile>[0];
    for (const path of ['.codex/auth.json', '.config/gh/hosts.yml', '.gemini/oauth_creds.json', '.local/share/opencode/auth.json', '.pi/agent/auth.json', '.bash_history', 'AppData/Roaming/rclone/rclone.conf']) {
      expect(() => assertDeviceFile(core, 't', home, path)).toThrow('credential files');
    }
    expect(() => assertDeviceFile(core, 't', home, 'notes/todo.md')).not.toThrow();
  });

  test('a project or worktree folder the owner keeps in cloud storage or a hidden folder stays readable and addable', () => {
    // Real home paths, outside the temporary folder; nothing is read from disk.
    const home = homedir();
    const shared = join(home, '.worktrees');
    for (const project of [join(home, 'Library', 'CloudStorage', 'Dropbox', 'site'), join(home, 'Library', 'Mobile Documents', 'com~apple~CloudDocs', 'site'), join(home, '.dotfiles')]) {
      const worktree = join(shared, 'site-p');
      const core = {
        dataDir: harness.dataDir,
        providers: harness.core.providers,
        accounts: harness.core.accounts,
        threads: { require: (id: string) => ({ cwd: id === 'wt' ? worktree : project, projectId: 'p' }) },
        projects: { require: () => ({ id: 'p', path: project }) },
        settings: { get: () => ({ worktreeStorage: { mode: 'shared', directory: shared } }) },
      } as unknown as Parameters<typeof assertDeviceFile>[0];
      expect(() => assertDeviceFile(core, 't', project, 'README.md')).not.toThrow();
      expect(() => assertDeviceFile(core, 'wt', worktree, 'src/app.ts')).not.toThrow();
      expect(() => assertDeviceProjectFolder(core, project)).not.toThrow();
      // Credential files stay out inside them.
      expect(() => assertDeviceFile(core, 't', project, '.env')).toThrow('credential files');
    }
  });

  test('dedicated credential stores cannot become device project roots or expose files in owner-added projects', () => {
    const home = homedir();
    const shipped = join(import.meta.dir, '../src/providers/shipped');
    const declaredRoots = readdirSync(shipped).filter(file => file.endsWith('.json')).flatMap(file =>
      JSON.parse(readFileSync(join(shipped, file), 'utf8')).roots as string[]);
    const protectedRoots = new Set(['{agentsDir}', '{isolationDir}', ...DEVICE_HOME_CREDENTIAL_STORES.map(root => `{home}/${root}`)]);
    expect([...new Set(declaredRoots)].filter(root => !protectedRoots.has(root))).toEqual([]);
    const providerRoots = declaredRoots.filter(root => root.startsWith('{home}/')).map(root => root.slice('{home}/'.length));
    for (const path of ['.config/muse', '.gemini', '.config/gh', '.local/share/keyrings', '.config/rclone', '.password-store', '.mozilla', '.config/chromium', ...new Set(providerRoots)]) {
      const root = join(home, path, 'nested');
      const core = {
        dataDir: harness.dataDir,
        providers: harness.core.providers,
        accounts: harness.core.accounts,
        threads: { require: () => ({ cwd: root, projectId: 'p' }) },
        projects: { require: () => ({ id: 'p', path: root }) },
        settings: { get: () => ({}) },
      } as unknown as Parameters<typeof assertDeviceFile>[0];
      expect(() => assertDeviceProjectFolder(core, root)).toThrow('folder that holds keys or tokens');
      expect(() => assertDeviceFile(core, 't', root, 'auth.json')).toThrow('credential files');
    }
  });

  test('a relocated native login stays protected without blocking other projects in the same configuration folder', () => {
    const before = process.env.XDG_CONFIG_HOME;
    const config = mkdtempSync(join(tmpdir(), 'boite-provider-config-'));
    try {
      process.env.XDG_CONFIG_HOME = config;
      const root = join(config, 'muse');
      mkdirSync(root);
      writeFileSync(join(root, 'auth.json'), '{"test":true}');
      expect(() => assertDeviceProjectFolder(harness.core, root)).toThrow('folder that holds keys or tokens');
      expect(() => assertDeviceProjectFolder(harness.core, join(config, 'unrelated-project'))).not.toThrow();
    } finally {
      if (before === undefined) delete process.env.XDG_CONFIG_HOME;
      else process.env.XDG_CONFIG_HOME = before;
      rmSync(config, { force: true, recursive: true });
    }
  });

  test.each(['fallback', 'shared XDG'] as const)('protects the custom account resolver’s %s directory', async location => {
    const home = mkdtempSync(join(tmpdir(), 'boite-login-home-'));
    const id = 'synthetic-login';
    const config = join(home, 'shared');
    const root = location === 'fallback' ? join(home, `.${id}`) : join(config, 'vendor', id);
    const folder = join(harness.dataDir, 'providers');
    const profile = location === 'fallback'
      ? { isolation: {} }
      : { isolation: { XDG_CONFIG_HOME: '{isolationDir}' }, env: { XDG_CONFIG_HOME: config }, session: [`vendor/${id}/token.txt`] };
    const homePath = spyOn(paths, 'homePath').mockReturnValue(home);
    try {
      mkdirSync(root, { recursive: true });
      writeFileSync(join(root, 'token.txt'), 'synthetic login only');
      mkdirSync(folder, { recursive: true });
      writeFileSync(join(folder, `${id}.json`), JSON.stringify({
        id, schemaVersion: 1, name: id, shortName: id, protocol: 'acp', roots: ['{isolationDir}'],
        profiles: { [paths.currentOs()]: { detect: {}, executable: [{ kind: 'path', value: 'synthetic-cli' }], ...profile } },
        auth: { kind: 'oauth-cli', session: ['token.txt'] }, models: [],
        capabilities: { approvals: true, hooks: false, checkpoint: false, images: false, planMode: false, resume: true },
      }));
      expect(harness.core.providers.load().rejected).toEqual([]);
      const provider = harness.core.providers.require(id);
      expect(harness.core.accounts.defaultLocation(provider)).toBe(location === 'fallback' ? root : config);

      const owner = await harness.connect();
      const account = (await owner.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
      const project = await owner.call('projects.add', { path: root });
      const { id: threadId } = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
      const phone = await pairedDevice();
      try {
        const attempts = [
          await thrown(phone.call('projects.add', { path: root })),
          await thrown(phone.call('files.read', { threadId, path: 'token.txt' })),
        ];
        expect(attempts[0]).toThrow('folder that holds keys or tokens');
        expect(attempts[1]).toThrow('credential files');
        if (location === 'shared XDG') {
          const alias = join(config, 'login-alias');
          symlinkSync(root, alias, 'junction');
          expect(await thrown(phone.call('projects.add', { path: alias }))).toThrow('folder that holds keys or tokens');
          const other = join(config, 'vendor', 'unrelated-project');
          mkdirSync(other, { recursive: true });
          expect((await phone.call('projects.add', { path: other })).path).toBe(other);
          const nested = join(root, 'ordinary-project');
          mkdirSync(nested);
          expect((await phone.call('projects.add', { path: nested })).path).toBe(nested);
        }
      } finally { phone.close(); }
    } finally {
      homePath.mockRestore();
      rmSync(home, { force: true, recursive: true });
    }
  });

  test('every shipped agent\'s default folder in the home folder is a login folder to a device', () => {
    // The descriptors' own roots, so a new agent's folder cannot be missed; only names are resolved.
    const home = homedir();
    const shipped = join(import.meta.dir, '..', 'src', 'providers', 'shipped');
    const roots = readdirSync(shipped).filter((name) => name.endsWith('.json'))
      .flatMap((name) => (JSON.parse(readFileSync(join(shipped, name), 'utf8')) as { roots?: string[] }).roots ?? [])
      .filter((root) => root.startsWith('{home}/'));
    expect(roots).toContain('{home}/.config/muse');
    expect(roots).toContain('{home}/.local/share/opencode-v2');
    for (const root of roots) {
      const folder = join(home, ...root.slice('{home}/'.length).split('/'));
      const core = { dataDir: harness.dataDir, threads: { require: () => ({ cwd: folder, projectId: 'p' }) }, projects: { require: () => ({ id: 'p', path: folder }) }, settings: { get: () => ({}) } } as unknown as Parameters<typeof assertDeviceFile>[0];
      expect(() => assertDeviceProjectFolder(core, folder), root).toThrow('holds logins');
      expect(() => assertDeviceFile(core, 't', folder, 'auth.json'), root).toThrow('holds logins');
    }
  });

  test('a login folder of the home folder stays out of a device, added by it or already registered by the owner', () => {
    // Real home paths, outside the temporary folder; only names are resolved, no file is opened.
    const home = homedir();
    for (const project of [join(home, '.codex'), join(home, '.config', 'gh'), join(home, '.local', 'share', 'opencode'), join(home, '.pi', 'agent'), join(home, 'AppData', 'Roaming', 'rclone'), join(home, 'Library', 'Keychains')]) {
      const core = {
        dataDir: harness.dataDir,
        threads: { require: () => ({ cwd: project, projectId: 'p' }) },
        projects: { require: () => ({ id: 'p', path: project }) },
        settings: { get: () => ({}) },
      } as unknown as Parameters<typeof assertDeviceFile>[0];
      expect(() => assertDeviceProjectFolder(core, project), project).toThrow('holds logins');
      expect(() => assertDeviceReadable(core, 't'), project).toThrow('holds logins');
      for (const path of ['auth.json', 'hosts.yml', '.']) expect(() => assertDeviceFile(core, 't', project, path), `${project} ${path}`).toThrow('holds logins');
    }
    const at = (project: string, dataDir = harness.dataDir) => ({
      dataDir,
      providers: harness.core.providers,
      accounts: harness.core.accounts,
      threads: { require: () => ({ cwd: project, projectId: 'p' }) },
      projects: { require: () => ({ id: 'p', path: project }) },
      settings: { get: () => ({}) },
    }) as unknown as Parameters<typeof assertDeviceFile>[0];
    // A device does not add a folder that holds one; one the owner added keeps its other folders.
    const config = join(home, '.config');
    expect(() => assertDeviceProjectFolder(at(config), config)).toThrow('.config/gh');
    expect(() => assertDeviceProjectFolder(at(config), join(home, '.local'))).toThrow('holds logins');
    expect(() => assertDeviceFile(at(config), 't', config, 'gh/hosts.yml')).toThrow('holds logins');
    expect(() => assertDeviceFile(at(config), 't', config, 'nvim/init.lua')).not.toThrow();
    // A work folder in another folder of `.config`, and boite's data folder in `.local/share`, keep their reads.
    const nvim = join(home, '.config', 'nvim');
    expect(() => assertDeviceProjectFolder(at(nvim), nvim)).not.toThrow();
    expect(() => assertDeviceReadable(at(nvim), 't')).not.toThrow();
    const data = join(home, '.local', 'share', 'boite2');
    const worktree = join(data, 'worktrees', 'app-p');
    expect(() => assertDeviceReadable(at(worktree, data), 't')).not.toThrow();
    expect(() => assertDeviceFile(at(worktree, data), 't', worktree, 'src/main.ts')).not.toThrow();
  });

  test('a project that holds boite\'s data folder does not open it to the device', async () => {
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    writeFileSync(join(harness.dataDir, 'notes.txt'), 'hello\n');
    const phone = await pairedDevice();
    try {
      expect(await thrown(phone.call('files.read', { threadId, path: 'journal.db' }))).toThrow('data folder');
      expect(await thrown(phone.call('files.list', { threadId }))).toThrow('data folder');
      expect(await owner.call('files.read', { threadId, path: 'notes.txt' })).toMatchObject({ kind: 'text', text: 'hello\n' });
    } finally {
      phone.close();
    }
  });

  test('a link out of the project, swapped in after the thread was made, is not followed', async () => {
    const owner = await harness.connect();
    const outside = join(harness.dataDir, 'outside');
    mkdirSync(outside);
    writeFileSync(join(outside, 'secret.txt'), 'secret\n');
    const { root, threadId } = await repoThread(owner, (root) => {
      mkdirSync(join(root, 'nested'));
      symlinkSync(join(root, 'nested'), join(root, 'link'), process.platform === 'win32' ? 'junction' : 'dir');
      return join(root, 'link');
    });
    const phone = await pairedDevice();
    try {
      expect(await phone.call('files.list', { threadId })).toEqual([]);
      unlinkSync(join(root, 'link'));
      symlinkSync(outside, join(root, 'link'), process.platform === 'win32' ? 'junction' : 'dir');
      for (const attempt of [
        () => phone.call('files.list', { threadId }),
        () => phone.call('files.read', { threadId, path: 'secret.txt' }),
        () => phone.call('git.status', { threadId }),
        () => phone.call('git.diff', { threadId, path: 'secret.txt' }),
      ]) {
        expect(await thrown(attempt())).toThrow('a paired device reads only inside the thread\'s project or its worktrees');
      }
      // The owner's own read is not changed by this guard.
      expect((await owner.call('files.list', { threadId })).map((entry) => entry.name)).toEqual(['secret.txt']);
    } finally {
      phone.close();
    }
  });

  test('the gate holds a device to diffs against HEAD and leaves writing to the owner', () => {
    const owner: Connection = { ...deviceConnection(), identity: { principal: 'owner', sessionId: null, threadId: null } };
    expect(() => assertAllowed('git.diff', owner, { threadId: 't', path: 'a', ref: 'HEAD~3' })).not.toThrow();
    expect(() => assertAllowed('git.diff', deviceConnection(), { threadId: 't', path: 'a' })).not.toThrow();
    expect(() => assertAllowed('git.diff', deviceConnection(), { threadId: 't', path: 'a', ref: 'main' })).toThrow('HEAD only');
    expect(() => assertAllowed('files.write', deviceConnection(), { threadId: 't', path: 'a', text: '' })).toThrow('owner only');
  });
});

describe('a working directory outside the project', () => {
  test('threads.create refuses a cwd the project does not contain, and writes no thread', async () => {
    const client = await harness.connect();
    const project = await testProject(harness, client);
    const accounts = await client.call('accounts.list', {});
    const account = accounts.find((entry) => entry.providerId === 'echo');
    let failure = 'none';
    try {
      await client.call('threads.create', {
        projectId: project.id,
        providerId: 'echo',
        accountId: account?.id ?? '',
        title: 'escaped',
        cwd: process.platform === 'win32' ? 'C:\\Windows' : '/etc',
      });
    } catch (error) {
      failure = (error as Error).message;
    }
    expect(failure).toBe('the working directory must be inside the project');
    expect(await client.call('threads.list', {})).toEqual([]);
  });

  test('a cwd inside the project is kept, and the project root itself is fine', async () => {
    const client = await harness.connect();
    const project = await testProject(harness, client);
    const accounts = await client.call('accounts.list', {});
    const account = accounts.find((entry) => entry.providerId === 'echo');
    const thread = await client.call('threads.create', {
      projectId: project.id,
      providerId: 'echo',
      accountId: account?.id ?? '',
      title: 'at the root',
      cwd: harness.dataDir,
    });
    expect(thread.cwd).toBe(harness.dataDir);
    const nested = join(harness.dataDir, 'nested');
    mkdirSync(nested);
    const containedLink = join(harness.dataDir, 'contained-link');
    symlinkSync(nested, containedLink, process.platform === 'win32' ? 'junction' : 'dir');
    for (const cwd of [nested, containedLink]) {
      const created = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', cwd });
      expect(created.cwd).toBe(cwd);
    }

    const linkedRoot = join(harness.dataDir, 'linked-root');
    symlinkSync(nested, linkedRoot, process.platform === 'win32' ? 'junction' : 'dir');
    const linkedProject = await client.call('projects.add', { path: linkedRoot, name: 'linked project' });
    const child = join(linkedRoot, 'child');
    mkdirSync(child);
    for (const cwd of [linkedRoot, child]) {
      const created = await client.call('threads.create', { projectId: linkedProject.id, providerId: 'echo', accountId: account?.id ?? '', cwd });
      expect(created.cwd).toBe(cwd);
    }
    expect(await thrown(client.call('threads.create', {
      projectId: linkedProject.id, providerId: 'echo', accountId: account?.id ?? '', cwd: join(nested, 'child'),
    }))).toThrow('the working directory must be inside the project');
  });

  test('threads.create refuses a cwd whose directory link escapes the project, and writes no thread', async () => {
    const client = await harness.connect();
    const projectRoot = join(harness.dataDir, 'project');
    const outside = join(harness.dataDir, 'outside');
    mkdirSync(projectRoot); mkdirSync(outside);
    const cwd = join(projectRoot, 'escape');
    symlinkSync(outside, cwd, process.platform === 'win32' ? 'junction' : 'dir');
    const project = await client.call('projects.add', { path: projectRoot, name: 'contained project' });
    const account = (await client.call('accounts.list', {})).find(entry => entry.providerId === 'echo');
    const creation = client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', cwd });
    expect(await thrown(creation)).toThrow('the working directory must resolve inside the project');
    expect((await rejection(creation)).reason).toMatchObject({ rpc: { data: {
      field: 'cwd', expected: 'a directory inside the project filesystem root', cwd, projectPath: projectRoot,
    } } });
    expect(await client.call('threads.list', {})).toEqual([]);
  });
});
