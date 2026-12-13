import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { accessRefusal } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { LinkedBuilds } from '../src/delegation/build.ts';
import { ADMIT, CARGO_BUILD, linuxLinkedBuild } from '../src/platform/linux-linked-build.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

const cores: TestCore[] = [];
afterEach(async () => { for (const core of cores.splice(0)) await core.stop(); });

/** A small, deterministic HEAD in the test core's disposable directory. */
function fixture(cwd: string, roots = [''], broken = false) {
  function git(args: string[], input?: string) {
    const run = Bun.spawnSync({ cmd: ['git', ...args], cwd, stdin: input ? Buffer.from(input) : 'ignore',
      env: { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1' } });
    if (!run.success) throw new Error(run.stderr.toString());
    return run.stdout.toString().trim();
  }
  git(['init', '--quiet']);
  for (const dir of roots) {
    const root = join(cwd, dir);
    mkdirSync(join(root, 'src'), { recursive: true });
    writeFileSync(join(root, 'Cargo.toml'), '[package]\nname="committed"\nversion="0.1.0"\nedition="2021"\n');
    writeFileSync(join(root, 'Cargo.lock'), 'version = 3\n[[package]]\nname="committed"\nversion="0.1.0"\n');
    writeFileSync(join(root, 'src/lib.rs'), broken ? 'compile_error!("private build error");' : 'pub fn sum(a: i32, b: i32) -> i32 { a + b }');
    writeFileSync(join(root, '.gitattributes'), 'src/lib.rs export-ignore\n');
    git(['add', '--', join(dir, 'Cargo.toml'), join(dir, 'Cargo.lock'), join(dir, 'src/lib.rs'), join(dir, '.gitattributes')]);
  }
  if (roots[0]) {
    symlinkSync('absent', join(cwd, 'other-link'));
    git(['add', 'other-link']);
  }
  const author = 'Fixture <fixture@example.invalid> 1700000000 +0000';
  const revision = git(['hash-object', '-w', '-t', 'commit', '--stdin'],
    `tree ${git(['write-tree'])}\nauthor ${author}\ncommitter ${author}\n\nfixture\n`);
  writeFileSync(join(cwd, '.git', 'HEAD'), revision + '\n');
  writeFileSync(join(cwd, roots[0]!, 'Cargo.toml'), 'dirty');
  return revision;
}

/** Two loopback test cores use the actual agent door, group seal, RPC and process
 * registry. Only the machine's BoiteOS launcher is replaced. */
async function setup(roots = [''], broken = false) {
  const local = await startTestCore({ loadSampling: false });
  cores.push(local);
  const remote = await startTestCore({ loadSampling: false, settings: { groupThreads: true } });
  cores.push(remote);
  const owner = await local.connect(), member = await remote.connect();
  const sha = fixture(local.dataDir, roots, broken);
  const { threadId } = await echoThread(local, owner);
  await local.core.group.create('Build tests');
  await remote.core.group.join((await local.core.group.invite()).invite);
  const machine = remote.core.coordination.card().coreId;
  await waitFor(() => local.core.group.peers().some(p => p.coreId === machine) && remote.core.group.peers().length === 1);
  const peer = remote.core.group.peers()[0]!;
  const launches: string[] = [];
  remote.core.procs.platform.linkedBuild = revision => {
    launches.push(revision);
    return {
      command: process.execPath, env: {},
      args: ['-e', `console.log('compiler-private-text'); while (!(await Bun.file('finish').exists())) await Bun.sleep(10); process.exit(0)`],
    };
  };
  const cli = async (target: string, id = 'one', extra: string[] = [], host = machine) => {
    let out = '', err = '';
    const code = await runCli(['delegate', 'build', target, '--machine', host, '--request-id', id, ...extra], {
      env: { BOITE_CORE_URL: local.url, BOITE_AGENT_TOKEN: local.core.agents.tokenFor(threadId), BOITE_THREAD_ID: threadId },
      out: s => { out += s; }, err: s => { err += s; }, cwd: local.dataDir,
    });
    return { code, out, err };
  };
  const add = async (dir = 'workspace') => {
    const path = join(remote.dataDir, dir);
    mkdirSync(path);
    await member.call('projects.add', { path, name: 'Test' });
    return path;
  };
  // On Windows a process can leave the registry before its exit code reaches the receipt.
  const completed = async (target = 'status') => {
    const deadline = Date.now() + 15000;
    let reply = await cli(target, 'one', ['--json']);
    while (reply.code === 3 && Date.now() < deadline) {
      await Bun.sleep(20);
      reply = await cli('status', 'one', ['--json']);
    }
    return reply;
  };
  return { local, remote, owner, member, peer, threadId, machine, sha, cli, add, launches, completed };
}

test('delegate build via a real group link reserves once, shows contention and reads a bounded result', async () => {
  const { cli, sha, add, launches, local, threadId, machine, completed } = await setup();
  const path = await add();
  const request = local.core.coordination.request.bind(local.core.coordination);
  const gate = Promise.withResolvers<void>();
  let packets = 0;
  local.core.coordination.request = async (peer, operation, payload, options) => {
    if (operation === 'delegation.build' && ++packets === 1) await gate.promise;
    return request(peer, operation, payload, options);
  };
  const first = cli(sha);
  await waitFor(() => packets === 1);
  const concurrent = cli(sha);
  // A read before the first packet goes out must share the pending answer.
  const status = local.core.delegation.remote.build({ threadId, machine, requestId: 'one' });
  expect(packets).toBe(1);
  gate.resolve();
  expect((await status).state).toBe('waiting');
  const replies = await Promise.all([first, concurrent]);
  expect(replies.map(r => [r.code, r.err])).toEqual([[3, ''], [3, '']]);
  expect(replies[0]!.out).toContain('waiting');
  const busy = await cli(sha, 'second');
  expect(busy.code).toBe(1);
  expect(busy.out).toContain('another linked build');
  expect((await cli('a'.repeat(40))).err).toContain('already bound');
  expect((await cli('status', 'never')).err).toContain('no such build');
  writeFileSync(join(path, 'finish'), 'ok');
  const done = await completed();
  expect(done).toMatchObject({ code: 0, err: '' });
  expect(JSON.parse(done.out)).toMatchObject({ revision: sha, state: 'succeeded', exitCode: 0 });
  expect(done.out).not.toContain('compiler-private-text');
  expect((await cli(sha)).out).toContain('succeeded');
  expect((await cli(sha, 'second')).out).toContain('refused');
  expect(launches).toEqual([sha]);
  expect(local.core.delegation.remote.members(threadId)).toHaveLength(0);
}, 15000);

test('a lost reply and a repeated submit only read the original receipt', async () => {
  const { local, cli, sha, add, launches, completed } = await setup();
  const path = await add();
  const sent: unknown[] = [];
  const request = local.core.coordination.request.bind(local.core.coordination);
  local.core.coordination.request = async (peer, operation, payload, options) => {
    const reply = await request(peer, operation, payload, options);
    if (operation === 'delegation.build') {
      sent.push(payload);
      if (sent.length === 1) throw new Error('lost');
    }
    return reply;
  };
  expect((await cli(sha)).err).toContain('may already be running');
  writeFileSync(join(path, 'finish'), 'ok');
  expect((await completed(sha)).out).toContain('succeeded');
  expect(sent.length).toBeGreaterThan(1);
  expect(sent[0]).toMatchObject({ start: true });
  for (const read of sent.slice(1)) expect(read).toEqual({ ...sent[0] as object, start: false });
  expect(Object.keys(sent[0] as object).sort()).toEqual(['id', 'project', 'revision', 'start']);
  expect(launches).toEqual([sha]);
}, 15000);

test('rejects bad input, disabled permissions, self, missing and ambiguous projects, unsupported members', async () => {
  const { cli, local, remote, owner, threadId, add, sha, launches } = await setup();
  expect((await cli('HEAD')).err).toContain('full lowercase');
  expect((await cli('f'.repeat(40))).err).toContain('must match');
  expect((await cli(sha, 'one', ['--', 'other'])).code).toBe(2);
  expect((await cli(sha, 'one', ['--project', 'other'])).code).toBe(2);
  expect((await cli(sha, 'one', ['--wait'])).code).toBe(2);
  expect((await cli(sha, 'one', [], local.core.coordination.card().coreId)).err).toContain('this machine');
  expect((await cli(sha, 'missing')).err).toContain('exactly one matching');
  await remote.core.settings.set({ groupThreads: false });
  expect((await cli(sha, 'off')).err).toContain('groupThreads');
  await remote.core.settings.set({ groupThreads: true });
  await add();
  remote.core.procs.platform.linkedBuild = () => null;
  expect((await cli(sha, 'unsupported')).err).toContain('BoiteOS host');
  await add('other');
  expect((await cli(sha, 'ambiguous')).err).toContain('exactly one matching');
  const config = local.core.coordination.config(threadId);
  local.core.coordination.configure(threadId, { ...config, remote: false });
  expect((await cli(sha)).err).toContain('communication');
  local.core.coordination.configure(threadId, config);
  await owner.call('threads.update', { threadId, permissionMode: 'plan' });
  expect((await cli(sha)).err).toContain('plan mode');
  await owner.call('threads.update', { threadId, permissionMode: 'default' });
  await owner.call('delegation.configure', { threadId, config: { ...local.core.delegation.config(threadId), enabled: false } });
  expect((await cli(sha)).err).toContain('subagents are off');
  expect(launches).toHaveLength(0);
  expect(accessRefusal('delegation.build', { principal: 'session', threadId: null }, { threadId })).toBeTruthy();
  expect(accessRefusal('delegation.build', { principal: 'agent', threadId: 'other' }, { threadId })).toBeTruthy();
}, 15000);

test('the member independently rejects extra commands, stale membership and status that would start a job', async () => {
  const { remote, peer, sha, add, launches } = await setup();
  const payload = { id: 'a'.repeat(64), revision: sha, project: 'test', start: true };
  const receive = (fields: object) => remote.core.delegation.remote.peer(peer, 'delegation.build', { ...payload, ...fields });
  expect(await thrown(receive({ args: ['untrusted'] }))).toThrow('only');
  expect(await thrown(receive({ revision: '--help' }))).toThrow('commit SHA');
  expect(await thrown(receive({ start: false }))).toThrow('cannot start');
  expect(await thrown(remote.core.delegation.remote.peer({ ...peer, coreId: 'gone' }, 'delegation.build', payload))).toThrow('current group member');
  await add();
  expect(await receive({})).toEqual({ revision: sha, code: 'waiting' });
  expect(await receive({})).toEqual({ revision: sha, code: 'waiting' });
  expect(await thrown(receive({ revision: 'a'.repeat(40) }))).toThrow('already bound');
  const restarted = new LinkedBuilds(remote.core, () => {});
  expect(restarted.receive(peer, payload)).toEqual({ revision: sha, code: null });
  expect(launches).toEqual([sha]);
}, 15000);

test.skipIf(process.platform !== 'linux')('BoiteOS launcher has no host fallback and passes the revision as data', () => {
  const env = { BOITEOS_AGENTS_SOCKET: '/test-only' };
  const sha = '1'.repeat(40), launch = linuxLinkedBuild(sha, env)!;
  expect(launch.command).toBe('/usr/bin/flock');
  expect(launch.args.slice(0, 10)).toEqual(['-n', '-E', '73', '/run/boiteos', '/usr/bin/os', 'agent', 'exec', '--', '/bin/sh', '-c']);
  expect(launch.args[10]).toContain('job run --no-share --ram 4G --wait --');
  expect(launch.args.at(-1)).toBe(sha);
  expect(Object.keys(launch.env).sort()).toEqual(['BOITEOS_AGENTS_SOCKET', 'PATH']);
  const host = Bun.spawnSync({ cmd: launch.args.slice(8), env: { PATH: '/usr/bin:/bin' } });
  expect(host.exitCode).toBe(70);
  expect(linuxLinkedBuild(sha, { ...env, BOITEOS_THREAD: 'already-sandboxed' })).toBeNull();
  expect(linuxLinkedBuild(sha, { ...env, BOITE_HOST_AGENTS: '0' })).toBeNull();
  expect(linuxLinkedBuild(sha, {})).toBeNull();
});

test.skipIf(process.platform !== 'linux')('job checks HEAD, CPU affinity and disk before compiling the committed snapshot only', async () => {
  const core = await startTestCore();
  cores.push(core);
  const cwd = core.dataDir, sha = fixture(cwd);
  mkdirSync(join(cwd, '.git/info'), { recursive: true });
  writeFileSync(join(cwd, '.git/info/attributes'), 'Cargo.lock export-ignore\n');
  // Stub disk availability and the final compiler only. Git and extraction are real.
  const run = (revision: string, free: number, root = cwd) => Bun.spawnSync({
    cmd: ['/bin/bash', '-c', `df() { printf 'header\\nfs 1 1 ${free} 0 /\\n'; }
nice() { cat Cargo.toml src/lib.rs; echo " $*"; }
${CARGO_BUILD}`, 'build', revision], cwd: root, env: { HOME: cwd, PATH: '/usr/bin:/bin' },
  });
  expect(run('2'.repeat(40), 20000000).exitCode).toBe(71);
  const missingAwk = Bun.spawnSync({
    cmd: ['/bin/bash', '-c', `awk() { return 127; }\n${CARGO_BUILD}`, 'build', sha], cwd,
  });
  expect(missingAwk.exitCode).toBe(75);
  expect(run(sha, 1).exitCode).toBe(72);
  const built = run(sha, 20000000);
  expect(built.stderr.toString()).toBe('');
  expect(built.exitCode).toBe(0);
  expect(built.stdout.toString()).toContain('committed');
  expect(built.stdout.toString()).toContain('pub fn sum');
  expect(built.stdout.toString()).toContain('cargo build --locked --offline --jobs 2');
  expect(readFileSync(join(cwd, 'Cargo.toml'), 'utf8')).toBe('dirty');
  const sub = mkdtempSync(join(cwd, 'sub-'));
  expect(run(fixture(sub, ['crate']), 20000000, sub).stdout.toString()).toContain('committed');
  const ambiguous = mkdtempSync(join(cwd, 'ambiguous-'));
  expect(run(fixture(ambiguous, ['one', 'two']), 20000000, ambiguous).exitCode).toBe(76);
});

// Opt in inside a BoiteOS thread. Replace only the host-to-thread hop, which
// cannot be made from inside a sandbox. osd and Cargo run on the local host.
for (const broken of [false, true]) {
  test.skipIf(process.env.BOITE_E2E_LINKED_BUILD !== '1' || !process.env.BOITEOS_THREAD)(
    `delegate build through local BoiteOS job admission reports Cargo ${broken ? 'failure' : 'success'}`, async () => {
      const { remote, member, cli, sha, completed } = await setup(['crate'], broken);
      const path = mkdtempSync(join(process.cwd(), '.boite-build-test-'));
      try {
        expect(fixture(path, ['crate'], broken)).toBe(sha);
        await member.call('projects.add', { path, name: 'Test' });
        remote.core.procs.platform.linkedBuild = revision => ({
          command: '/bin/sh', args: ['-c', ADMIT, 'admit', CARGO_BUILD, revision],
          env: { PATH: '/usr/bin:/bin', BOITEOS_THREAD: process.env.BOITEOS_THREAD, BOITEOS_SOCKET: process.env.BOITEOS_SOCKET },
        });
        expect((await cli(sha)).code).toBe(3);
        const done = await completed();
        expect(JSON.parse(done.out)).toMatchObject({ state: broken ? 'failed' : 'succeeded', exitCode: broken ? 101 : 0 });
        expect(done.code).toBe(broken ? 1 : 0);
        expect(done.out).not.toContain('private build error');
        expect(readFileSync(join(path, 'crate', 'Cargo.toml'), 'utf8')).toBe('dirty');
      } finally { rmSync(path, { force: true, recursive: true }); }
    }, 30000);
}
