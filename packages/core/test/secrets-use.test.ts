import { afterEach, expect, test } from 'bun:test';
import { chmodSync, existsSync, mkdirSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { SECRET_TRANSIT_TTL_MS, secretMask } from '@boite/contracts';
import { parse } from '../src/cli-args.ts';
import { runCli } from '../src/cli.ts';
import type { CoreClient } from '../src/client.ts';
import { heldUntil, secretCommand } from '../src/secret-cli.ts';
import { forgetSecretPipeLauncher } from '../src/platform/linux-secret-pipe.ts';
import { encryptedLink, linkOf } from '../src/server.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { holdTurn, leaks, saveSecret, secretValue } from './secret-fixture.ts';
import { rejection, thrown } from './settle.ts';

let h: TestCore;
afterEach(async () => { await h?.stop(); });

function git(cwd: string, ...args: string[]): void {
  const run = Bun.spawnSync({
    cmd: ['git', ...args], cwd, stdout: 'pipe', stderr: 'pipe', windowsHide: true,
    env: { ...process.env, GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@boite.invalid', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@boite.invalid' },
  });
  if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
}

/** A repository that ignores `.env`, tracks `config.env` and neither tracks nor ignores `notes.env`, with an echo thread in it. */
async function repoThread(): Promise<{ owner: Awaited<ReturnType<TestCore['connect']>>; root: string; threadId: string }> {
  const owner = await h.connect();
  const root = join(h.dataDir, 'repo');
  mkdirSync(root);
  git(root, 'init', '-q');
  writeFileSync(join(root, '.gitignore'), '.env\n');
  writeFileSync(join(root, 'config.env'), 'MODE=dev\n');
  git(root, 'add', '.');
  git(root, 'commit', '-qm', 'first');
  writeFileSync(join(root, 'notes.env'), '');
  const project = await owner.call('projects.add', { path: root, name: 'repo' });
  const account = (await owner.call('accounts.list', {})).find(entry => entry.providerId === 'echo');
  const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account?.id ?? '', title: 'repo' });
  await holdTurn(h, owner, thread.id);
  return { owner, root, threadId: thread.id };
}

const bun = process.execPath;

/** Runs `fn` as the core under BoiteOS: its agents socket set, outside a thread sandbox. */
async function underBoiteOs(fn: () => Promise<void>): Promise<void> {
  const socket = process.env.BOITEOS_AGENTS_SOCKET;
  const sandbox = process.env.BOITEOS_THREAD;
  process.env.BOITEOS_AGENTS_SOCKET = '/fixture/agents.sock';
  delete process.env.BOITEOS_THREAD;
  forgetSecretPipeLauncher();
  try { await fn(); } finally {
    forgetSecretPipeLauncher();
    for (const [name, value] of Object.entries({ BOITEOS_AGENTS_SOCKET: socket, BOITEOS_THREAD: sandbox })) {
      if (value === undefined) delete process.env[name];
      else process.env[name] = value;
    }
  }
}

test.skipIf(process.platform !== 'linux')('a BoiteOS os without the report flag still pipes: the value goes through its plain exec route, from the thread folder', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  // An os that knows only `os agent exec -- <program> <args...>`, as BoiteOS ships it: it refuses the report
  // flag the way agentcmd.rs does, and otherwise runs the program in its own cwd, where osd would.
  const launcher = join(h.dataDir, 'old-os.js');
  writeFileSync(launcher, `
    const args = process.argv.slice(2);
    require('node:fs').appendFileSync(${JSON.stringify(join(h.dataDir, 'launches'))}, JSON.stringify({ args, cwd: process.cwd() }) + '\\n');
    // \`report\`: an up-to-date os, which takes the report flag and has osd check the route.
    if (args[2] === '--secret-pipe-report' && require('node:fs').existsSync(${JSON.stringify(join(h.dataDir, 'report'))})) args.splice(2, 2);
    if (args[0] !== 'agent' || args[1] !== 'exec' || args[2] !== '--') {
      console.error('error: os agent exec: usage: os agent exec -- <program> <args...>; next: os agent exec -- <program> <args...>');
      process.exit(125);
    }
    const fs = require('node:fs');
    const at = name => ${JSON.stringify(h.dataDir)} + '/' + name;
    // \`pause\`: hold the launch until the test says \`resume\`, as a slow thread start would.
    if (fs.existsSync(at('pause'))) {
      fs.writeFileSync(at('launched'), '');
      while (!fs.existsSync(at('resume'))) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 20);
    }
    // \`host-landing\`: osd runs the launch on the host, where no thread is named.
    const env = { ...process.env };
    if (fs.existsSync(at('host-landing'))) delete env.BOITEOS_THREAD; else env.BOITEOS_THREAD = 'repo';
    const run = require('node:child_process').spawnSync(args[3], args.slice(4), { stdio: 'inherit', env });
    process.exit(run.status ?? 1);
  `);
  const realRoute = h.core.procs.platform.secretPipeRecipient!;
  h.core.procs.platform.secretPipeRecipient = (command, args, env, threadCwd, cwd) => {
    const route = realRoute(command, args, env, threadCwd, cwd);
    expect(route.command).toBe('/usr/bin/os');
    return { ...route, command: bun, args: [launcher, ...route.args] };
  };
  await underBoiteOs(async () => {
    mkdirSync(join(root, 'sub'));
    const recipient = ['-e', `require('node:fs').writeFileSync('received', String((await Bun.stdin.text()).length))`];
    const value = secretValue();
    const ref = await saveSecret(h, owner, threadId, 'API_KEY', value, 'hour');
    expect(await owner.call('secrets.use', { threadId, ref, use: { action: 'pipe', command: bun, args: recipient, cwd: 'sub' } })).toMatchObject({ exitCode: 0 });
    expect(Number(readFileSync(join(root, 'sub', 'received'), 'utf8'))).toBe(value.length);
    // Once refused, the core goes straight to the plain route.
    expect(await owner.call('secrets.use', { threadId, ref, use: { action: 'pipe', command: bun, args: recipient, cwd: root } })).toMatchObject({ exitCode: 0 });
    const launches = readFileSync(join(h.dataDir, 'launches'), 'utf8').trim().split('\n').map(line => JSON.parse(line) as { args: string[]; cwd: string });
    expect(launches.map(launch => launch.args.includes('--secret-pipe-report'))).toEqual([true, false, false]);
    // Every launch starts where the conversation's agent does, so osd lands it in the same place; the gate moves to \`sub\`.
    expect(launches.map(launch => launch.cwd)).toEqual(Array(3).fill(realpathSync(root)));
    // The recipient's own output comes back whole, without the gate's line.
    const printed = await owner.call('secrets.use', { threadId, ref, use: { action: 'pipe', command: bun, args: ['-e', 'console.log("first"); console.log("second")'], cwd: root } });
    expect(printed).toMatchObject({ exitCode: 0, stdout: 'first\nsecond\n' });

    // A program that is not there never starts, and a once ref stays usable.
    const once = await saveSecret(h, owner, threadId, 'ONCE_KEY', secretValue());
    expect(await thrown(owner.call('secrets.use', { threadId, ref: once, use: { action: 'pipe', command: join(root, 'no-such-program'), args: [], cwd: root } }))).toThrow('never started');
    // Nor does a script whose interpreter is missing, though the program itself is there.
    writeFileSync(join(root, 'broken.sh'), '#!/no/such/interpreter\n', { mode: 0o755 });
    expect(await thrown(owner.call('secrets.use', { threadId, ref: once, use: { action: 'pipe', command: './broken.sh', args: [], cwd: root } }))).toThrow('never started');
    rmSync(join(root, 'received'));
    // On the plain route a host landing may be a folder in no project: nothing is sent.
    writeFileSync(join(h.dataDir, 'host-landing'), '');
    expect(await thrown(owner.call('secrets.use', { threadId, ref: once, use: { action: 'pipe', command: bun, args: recipient, cwd: root } }))).toThrow('cannot confirm that the host');
    expect(existsSync(join(root, 'received'))).toBe(false);
    // Through the report flag osd checked the route, so a host project gets the value.
    forgetSecretPipeLauncher();
    writeFileSync(join(h.dataDir, 'report'), '');
    expect(await owner.call('secrets.use', { threadId, ref, use: { action: 'pipe', command: bun, args: recipient, cwd: root } })).toMatchObject({ exitCode: 0 });
    expect(Number(readFileSync(join(root, 'received'), 'utf8'))).toBe(value.length);
    rmSync(join(root, 'received'));
    rmSync(join(h.dataDir, 'host-landing'));
    // A ref revoked while the launcher starts the thread is not handed over once it has.
    writeFileSync(join(h.dataDir, 'pause'), '');
    const held = owner.call('secrets.use', { threadId, ref: once, use: { action: 'pipe', command: bun, args: recipient, cwd: root } });
    await waitFor(() => existsSync(join(h.dataDir, 'launched')));
    expect(await owner.call('secrets.revoke', { threadId, ref: once })).toEqual({ revoked: true });
    writeFileSync(join(h.dataDir, 'resume'), '');
    expect(await thrown(held)).toThrow('erased');
    expect(existsSync(join(root, 'received'))).toBe(false);
    rmSync(join(h.dataDir, 'pause'));
    // A recipient that started spends the ref, whatever code it exits with.
    const spent = await saveSecret(h, owner, threadId, 'SPENT_KEY', secretValue());
    const failing = { action: 'pipe' as const, command: bun, args: ['-e', 'await Bun.stdin.text(); process.exit(127)'], cwd: root };
    expect(await owner.call('secrets.use', { threadId, ref: spent, use: failing })).toMatchObject({ exitCode: 127 });
    expect(await thrown(owner.call('secrets.use', { threadId, ref: spent, use: failing }))).toThrow('erased or never existed');
  });
});

test.skipIf(process.platform !== 'linux')('a BoiteOS osd version refusal preserves the ref with or without a recipient check', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const realRoute = h.core.procs.platform.secretPipeRecipient;
  let compatible = false;
  let routed = 0;
  const legacyDaemon = 'error: agent exec: bad request: unknown field `secretCheckout`; next: os agent exec -- <program> <args...>';
  const recipient = ['-e', `require('node:fs').writeFileSync('recipient-ran', String((await Bun.stdin.text()).length))`];
  h.core.procs.platform.secretPipeRecipient = (command, args, env, threadCwd, cwd) => {
    routed++;
    const route = realRoute!(command, args, env, threadCwd, cwd);
    if (compatible) return { command, args, env };
    return { ...route, command: bun, args: ['-e', `require('node:fs').writeSync(3, 'OD'); console.error(${JSON.stringify(legacyDaemon)}); process.exit(125)`] };
  };
  await underBoiteOs(async () => {
    const since = h.core.secrets.now();
    h.core.secrets.now = () => since;
    const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue());
    const use = { action: 'pipe' as const, command: bun, args: recipient, cwd: root };
    for (const check of [false, true]) {
      const replay = { ...use, cwd: check ? root : '.', checkArgs: check ? [] : undefined };
      const error = await thrown(owner.call('secrets.use', { threadId, ref, use: replay }));
      expect(error).toThrow('BoiteOS version mismatch: update osd ');
      expect(error).toThrow('unknown field `secretCheckout`');
      expect(existsSync(join(root, 'recipient-ran'))).toBe(false);
    }
    mkdirSync(join(root, 'other'));
    for (const change of [
      { ...use, command: 'other-program', checkArgs: [] },
      { ...use, args: ['-e', 'process.exit(0)'] },
      { ...use, cwd: 'other' },
      { ...use, action: 'run' as const, as: 'TOKEN' },
      { action: 'write' as const, key: 'TOKEN', path: '.env' },
    ]) {
      expect(await thrown(owner.call('secrets.use', { threadId, ref, use: change }))).toThrow('retry the same recipient');
      expect(routed).toBe(2);
    }
    expect(existsSync(join(root, '.env'))).toBe(false);

    const expiring = await saveSecret(h, owner, threadId, 'EXPIRING', secretValue());
    h.core.secrets.now = () => since + SECRET_TRANSIT_TTL_MS - 10_000;
    expect(await thrown(owner.call('secrets.use', { threadId, ref: expiring, use }))).toThrow('BoiteOS version mismatch');
    h.core.secrets.now = () => since + SECRET_TRANSIT_TTL_MS;
    expect(await thrown(owner.call('secrets.use', { threadId, ref: expiring, use }))).toThrow('expired');
    expect(routed).toBe(3);
    h.core.secrets.now = () => since;
    compatible = true;
    expect(await owner.call('secrets.use', { threadId, ref, use })).toMatchObject({ exitCode: 0 });
    expect(Number(readFileSync(join(root, 'recipient-ran'), 'utf8'))).toBeGreaterThan(0);
    expect(await thrown(owner.call('secrets.use', { threadId, ref, use }))).toThrow('erased or never existed');
  });
});

test('a pipe recipient checks its configuration in the same cwd and environment before the ref is used', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  writeFileSync(join(root, 'recipient.ts'), `
    import { existsSync } from 'node:fs';
    const input = await Bun.stdin.text();
    if (process.argv[2] === 'check' && input !== '') process.exit(4);
    const configured = process.env.RECIPIENT_CONFIG && existsSync(process.env.RECIPIENT_CONFIG);
    if (!configured) process.exit(3);
    if (process.argv[2] === 'put' && input.length > 0) console.log('stored');
  `);
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue());
  const use = {
    action: 'pipe' as const, command: bun, args: ['recipient.ts', 'put'], cwd: root,
    env: { RECIPIENT_CONFIG: 'recipient.json' }, checkArgs: ['recipient.ts', 'check'],
  };
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use }))).toThrow('recipient check exited with code 3');
  writeFileSync(join(root, 'recipient.json'), '{}');
  expect(await owner.call('secrets.use', { threadId, ref, use })).toMatchObject({ action: 'pipe', exitCode: 0, stdout: 'stored\n' });
  expect(await thrown(owner.call('secrets.use', { threadId, ref, use }))).toThrow('erased or never existed');
});

test('write puts the value in an ignored env file, keeps its other lines, and refuses a path outside, a tracked file and a file git does not ignore', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const value = secretValue();
  // The key is set twice: loaders read the last line, so the later one must not keep the old value,
  // and the shell block that sets it again keeps its body.
  writeFileSync(join(root, '.env'), 'FIRST=1\r\nAPI_KEY=old\r\n# kept comment\r\nif true; then\r\n  export API_KEY=older\r\nfi\r\n');
  if (process.platform !== 'win32') chmodSync(join(root, '.env'), 0o644);
  const write = async (path: string, extra: { allowUnignored?: boolean } = {}) => {
    const fresh = await saveSecret(h, owner, threadId, 'API_KEY', value);
    return owner.call('secrets.use', { threadId, ref: fresh, use: { action: 'write', path, key: 'API_KEY', ...extra } });
  };

  // The path given back is the real one: on macOS the temp folder is under /private.
  expect(await write(join(root, '.env'))).toEqual({ action: 'write', path: realpathSync(join(root, '.env')), replaced: true });
  // A file others could read before is narrowed to its owner once it holds the value.
  if (process.platform !== 'win32') expect(statSync(join(root, '.env')).mode & 0o777).toBe(0o600);
  // The value holds `$`, so it is quoted the way dotenv parsers read it back.
  const quoted = `"${value.replaceAll('$', '\\$')}"`;
  expect(readFileSync(join(root, '.env'), 'utf8')).toBe(`FIRST=1\r\nAPI_KEY=${quoted}\r\n# kept comment\r\nif true; then\r\n  export API_KEY=${quoted}\r\nfi\r\n`);

  const outside = await rejection(write(join(h.dataDir, 'outside.env')));
  expect(outside.reason).toMatchObject({ message: expect.stringContaining('outside the conversation\'s folder'), rpc: { data: { field: 'path', expected: expect.stringContaining('a file inside') } } });
  expect(await thrown(write(join(root, 'config.env')))).toThrow('tracked by git');
  expect(await thrown(write(join(root, 'notes.env')))).toThrow('git does not ignore notes.env');
  expect(readFileSync(join(root, 'notes.env'), 'utf8')).toBe('');
  expect(await write(join(root, 'notes.env'), { allowUnignored: true })).toMatchObject({ replaced: false });
  expect(readFileSync(join(root, 'config.env'), 'utf8')).toBe('MODE=dev\n');
  if (process.platform !== 'win32') {
    // A dangling link inside the folder would have the write create its target outside it.
    symlinkSync(join(h.dataDir, 'created.env'), join(root, 'link.env'));
    expect(await thrown(write(join(root, 'link.env'), { allowUnignored: true }))).toThrow('a link to a missing file');
    expect(existsSync(join(h.dataDir, 'created.env'))).toBe(false);
  }
  expect(await leaks(h, value, [root])).toEqual([]);
});

test('run and pipe hand the value to the command and give back its exit code and output masked, URL-encoded form included', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const value = secretValue();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', value);
  const mask = secretMask('API_KEY');

  const ran = await owner.call('secrets.use', { threadId, ref, use: {
    action: 'run', as: 'API_KEY', command: bun, cwd: root,
    args: ['-e', 'process.stdout.write(`k=${process.env.API_KEY} u=${encodeURIComponent(process.env.API_KEY)}`); process.exit(3)'],
  } });
  expect(ran).toMatchObject({ action: 'run', exitCode: 3, timedOut: false, stdout: `k=${mask} u=${mask}`, truncated: false });

  const pipeRef = await saveSecret(h, owner, threadId, 'API_KEY', value);
  const piped = await owner.call('secrets.use', { threadId, ref: pipeRef, use: {
    action: 'pipe', command: bun, cwd: root, args: ['-e', 'console.error("got " + (await Bun.stdin.text()))'],
  } });
  expect(piped).toMatchObject({ action: 'pipe', exitCode: 0, stderr: `got ${mask}\n` });
  const outsideRef = await saveSecret(h, owner, threadId, 'API_KEY', value);
  expect(await thrown(owner.call('secrets.use', { threadId, ref: outsideRef, use: { action: 'run', as: 'API_KEY', command: bun, args: [], cwd: h.dataDir } }))).toThrow('outside the conversation\'s folder');

  // A shell handed the value can expand it into a grandchild's command line, which the trace keeps and sends.
  const traced: string[] = [];
  const stop = h.core.bus.onAny((name, payload) => {
    const record = payload as { threadId?: string; commandLine?: string | null };
    if (name === 'process.started' && record.threadId === threadId) traced.push(record.commandLine ?? '');
  });
  await h.core.procs.spawnPiped(threadId, bun, ['-e', '0', value], { cwd: root }).exited;
  stop();
  expect(traced.some(line => line.endsWith(`-e 0 ${mask}`))).toBe(true);
  expect(await leaks(h, value)).toEqual([]);
});

test('run stops the command and what it started at the deadline: a child of its own holds the output open and the value in its env', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', secretValue());
  const started = Date.now();
  const ran = await owner.call('secrets.use', { threadId, ref, use: {
    action: 'run', as: 'API_KEY', command: bun, cwd: root, timeoutMs: 1000,
    args: ['-e', "const child = Bun.spawn([process.execPath, '-e', 'setInterval(() => {}, 1000)'], { stdout: 'inherit', stderr: 'inherit' }); require('node:fs').writeFileSync('grandchild.pid', String(child.pid)); setInterval(() => {}, 1000);"],
  } });
  expect(ran).toMatchObject({ action: 'run', timedOut: true });
  expect(Date.now() - started).toBeLessThan(15_000);
  // Signal 0 only asks whether the pid the command wrote is still running.
  const pid = Number(readFileSync(join(root, 'grandchild.pid'), 'utf8'));
  const alive = () => { try { process.kill(pid, 0); return true; } catch { return false; } };
  await waitFor(() => !alive(), 10_000);
  // `boite secret run` exits 124 for it, like timeout(1), whatever code the stop left.
  const client = { call: () => Promise.resolve({ ...ran, exitCode: 143 }) } as unknown as CoreClient;
  const cli = await secretCommand(['run', ref, '--as', 'API_KEY', '--', bun], { out: () => undefined, err: () => undefined, env: {}, cwd: root }, client, threadId);
  expect(cli.output).toMatchObject({ exitCode: 124, stderr: expect.stringContaining('stopped at its deadline') });
}, 30_000);

test('an agent that reads the env file back gets the value masked in its conversation, though it reached its provider', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const value = `sk-plain-${crypto.randomUUID().replaceAll('-', '')}`;
  const ref = await saveSecret(h, owner, threadId, 'API_KEY', value);
  writeFileSync(join(root, '.env'), '');
  await owner.call('secrets.use', { threadId, ref, use: { action: 'write', path: join(root, '.env'), key: 'API_KEY' } });
  // A later turn in the same conversation still masks output using hashes, without the value.
  await owner.call('turns.stop', { threadId });
  await waitFor(() => h.core.journal.runningTurn(threadId) === null);
  await owner.call('threads.subscribe', { threadId });
  const finished = owner.next('turn.finished', turn => turn.threadId === threadId, 15000);
  await owner.call('turns.start', { threadId, prompt: `[spawn:${process.platform === 'win32' ? 'type' : 'cat'} ${join(root, '.env')}]` });
  expect((await finished).status).toBe('done');
  const text = (await owner.call('threads.get', { threadId })).messages.flatMap(message => message.parts).map(part => part.type === 'text' ? part.text : '').join('\n');
  expect(text).toContain(`API_KEY=${secretMask('API_KEY')}`);
  expect(text).not.toContain(value);
  // Another thread of the project, a subagent say, that reads the same file sees it masked too.
  const thread = h.core.threads.require(threadId);
  const other = await owner.call('threads.create', { projectId: thread.projectId!, providerId: 'echo', accountId: thread.accountId, title: 'reader' });
  await owner.call('threads.subscribe', { threadId: other.id });
  const read = owner.next('turn.finished', turn => turn.threadId === other.id, 15000);
  await owner.call('turns.start', { threadId: other.id, prompt: `[spawn:${process.platform === 'win32' ? 'type' : 'cat'} ${join(root, '.env')}]` });
  expect((await read).status).toBe('done');
  const seen = (await owner.call('threads.get', { threadId: other.id })).messages.flatMap(message => message.parts).map(part => part.type === 'text' ? part.text : '').join('\n');
  expect(seen).toContain(`API_KEY=${secretMask('API_KEY')}`);
  expect(seen).not.toContain(value);
  expect(await leaks(h, value, [root])).toEqual([]);
});

test('boite secret: an agent asks, lists and runs by ref from the command line, and its flags after -- are the command\'s', async () => {
  h = await startTestCore();
  const { owner, root, threadId } = await repoThread();
  const env = { BOITE_THREAD_ID: threadId, BOITE_CORE_URL: h.url, BOITE_AGENT_TOKEN: h.core.agents.tokenFor(threadId) };
  const cli = async (args: string[]) => {
    let out = '', err = '';
    const code = await runCli(args, { out: s => { out += s; }, err: s => { err += s; }, env, cwd: root });
    await Bun.sleep(5);
    return { code, out, err };
  };
  expect((await cli(['secret', 'list'])).out).toContain('no keys held');

  const asked = cli(['secret', 'ask', 'API_KEY', '--why', 'to call the API']);
  let requestId = '';
  await waitFor(() => {
    const part = h.core.journal.listMessages(threadId).flatMap(message => message.parts).find(item => item.type === 'secret_request' && item.status === 'pending');
    if (part?.type === 'secret_request') requestId = part.requestId;
    return requestId !== '';
  });
  const value = secretValue();
  await owner.call('secrets.answer', { threadId, requestId, value, lifetime: 'hour' });
  const answer = await asked;
  expect(answer).toMatchObject({ code: 0 });
  expect(answer.out).toContain('note: any number of uses for an hour');
  const ref = /saved (secret:sec_[a-z0-9]+)/.exec(answer.out)?.[1];
  expect(ref).toBeString();
  const listed = (await cli(['secret', 'list'])).out;
  expect(listed).toStartWith(`${ref} API_KEY: any number of uses for an hour, until `);
  // The local clock the card's receipt shows, not an ISO instant in UTC.
  expect(listed).toMatch(/, until (\d{4}-\d{2}-\d{2} )?\d{2}:\d{2}; not used yet\n/);

  writeFileSync(join(root, 'echo-args.js'), 'console.log(process.argv.slice(2).join(" ") + " " + process.env.API_KEY); process.exit(4);\n');
  const ran = await cli(['secret', 'run', ref!, '--as', 'API_KEY', '--', bun, 'echo-args.js', '--json']);
  expect(ran.code).toBe(4);
  expect(ran.out).toBe(`--json ${secretMask('API_KEY')}\n`);
  expect(ran.out + ran.err).not.toContain(value);
  expect((await cli(['secret', 'list'])).out).toContain('used once');
  expect((await cli(['secret', 'revoke', ref!])).out).toBe(`revoked ${ref}\n`);
  expect((await cli(['secret', 'list'])).out).toContain('no keys held');
  expect((await cli(['secret', 'delete'])).code).not.toBe(0);
  expect(await leaks(h, value)).toEqual([]);
});

test('a socket counts as encrypted on loopback both ways, from the tailnet, behind an HTTPS page or through a forwarder of an encrypted name, never over plain HTTP', () => {
  expect(encryptedLink('127.0.0.1', '127.0.0.1:7000', null)).toBe(true);
  expect(encryptedLink('::1', 'localhost:7000', 'http://localhost:7000')).toBe(true);
  // A tunnel on this machine: loopback socket, someone else's Host.
  expect(encryptedLink('127.0.0.1', 'phone.example', 'http://phone.example')).toBe(false);
  expect(encryptedLink('127.0.0.1', 'phone.example', 'https://phone.example')).toBe(true);
  expect(encryptedLink('100.101.102.103', '100.64.0.1:7000', 'http://100.64.0.1:7000')).toBe(true);
  expect(encryptedLink('fd7a:115c:a1e0::1', 'box.tail.ts.net', null)).toBe(true);
  expect(encryptedLink('192.168.1.20', '192.168.1.5:7000', 'http://192.168.1.5:7000')).toBe(false);
  expect(encryptedLink('::ffff:192.168.1.20', '192.168.1.5:7000', null)).toBe(false);
  expect(encryptedLink(null, null, null)).toBe(false);
  // Another member carrying a phone's socket says whether the phone's hop to it was encrypted.
  expect(encryptedLink('100.101.102.103', '100.64.0.1:7000', null, 'plain')).toBe(false);
  expect(encryptedLink('100.101.102.103', '100.64.0.1:7000', null, 'encrypted')).toBe(true);
  expect(encryptedLink('192.168.1.20', '192.168.1.5:7000', null, 'encrypted')).toBe(false);
  // Off a tailnet, 100.64.0.0/10 is a carrier's range.
  expect(encryptedLink('100.101.102.103', '100.64.0.1:7000', null, null, false)).toBe(false);
  // A forwarder on this machine (systemd-socket-proxyd, an HTTPS proxy whose upstream is this tailnet address) hands
  // over a socket from loopback; the name the client dialled says its hop: this tailnet address or the HTTPS public name.
  const routes = ['100.64.0.15', 'boite.example.net'];
  expect(encryptedLink('127.0.0.1', '100.64.0.15:3773', 'http://tauri.localhost', null, true, routes)).toBe(true);
  expect(encryptedLink('127.0.0.1', 'boite.example.net', 'http://tauri.localhost', null, true, routes)).toBe(true);
  expect(encryptedLink('127.0.0.1', 'BOITE.example.net:443', null, 'encrypted', true, routes)).toBe(true);
  expect(encryptedLink('127.0.0.1', '192.168.1.60:3773', 'http://tauri.localhost', null, true, routes)).toBe(false);
  expect(encryptedLink('127.0.0.1', 'boite.example.net', null, 'plain', true, routes)).toBe(false);

  expect(parse(['secret', 'list', '--json']).json).toBe(true);
  const run = parse(['secret', 'run', 'secret:project/K', '--as', 'K', '--', 'tool', '--json', '--thread', 'x']);
  expect(run.json).toBe(false);
  expect(run.thread).toBeUndefined();
  expect(run.positional).toEqual(['secret', 'run', 'secret:project/K', '--as', 'K', '--', 'tool', '--json', '--thread', 'x']);
});

test('a forwarder at one of this machine\'s own addresses counts like loopback, behind an HTTPS page or an encrypted name only', () => {
  // A core listening on its private address only: the reverse proxy beside it dials that address, and the socket comes from it.
  const own = ['192.0.2.10', '2001:db8::10', 'fe80::10'];
  const routes = ['boite.example'];
  expect(encryptedLink('192.0.2.10', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', 'boite.example', 'http://tauri.localhost', null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', 'BOITE.example:443', null, 'encrypted', false, routes, own)).toBe(true);
  expect(encryptedLink('::ffff:192.0.2.10', 'phone.example', 'https://phone.example', null, false, [], own)).toBe(true);
  expect(encryptedLink('2001:DB8::10', 'boite.example', null, null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', 'boite.example', 'https://boite.example', null, false, routes, ['::ffff:192.0.2.10'])).toBe(true);
  // Another host of the LAN, even naming the public address from an HTTPS page.
  expect(encryptedLink('192.0.2.20', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(false);
  expect(encryptedLink('::ffff:192.0.2.20', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(false);
  expect(encryptedLink('2001:db8::20', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(false);
  // Its own address without either proof: a direct dial, or a plain relay here carrying a LAN client, whatever the port.
  expect(encryptedLink('192.0.2.10', '192.0.2.10:7000', null, null, false, routes, own)).toBe(false);
  expect(encryptedLink('192.0.2.10', '192.0.2.10:9000', 'http://192.0.2.10:9000', null, false, routes, own)).toBe(false);
  expect(encryptedLink('::ffff:192.0.2.10', '[2001:db8::10]:7000', null, null, false, routes, own)).toBe(false);
  // Unlike on loopback, a loopback Host is only a forwarder dialled as localhost on some machine, whose next hop nobody sees.
  expect(encryptedLink('192.0.2.10', 'localhost:7000', 'http://localhost:7000', null, false, routes, own)).toBe(false);
  // Another member carrying a phone's socket through the proxy, whose phone hop was plain.
  expect(encryptedLink('192.0.2.10', 'boite.example', 'https://boite.example', 'plain', false, routes, own)).toBe(false);
  expect(encryptedLink('192.0.2.10', 'boite.example', null, 'plain', false, routes, own)).toBe(false);
  // An IPv6 link-local address names a host on one link only: another link may hold the same one.
  expect(encryptedLink('fe80::10', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(false);
  expect(encryptedLink('fe80::10%3', 'boite.example', 'https://boite.example', null, false, routes, own)).toBe(false);
  // A container's gateway, which Docker's proxy dials from for every client, is not one of the container's addresses.
  expect(encryptedLink('198.51.100.1', 'boite.example', 'https://boite.example', null, false, routes, ['198.51.100.2'])).toBe(false);
  // Without this machine's addresses, its own address is a LAN peer as before.
  expect(encryptedLink('192.0.2.10', 'boite.example', 'https://boite.example', null, false, routes)).toBe(false);
});

test('behind a forwarder at its own address, an address of this machine as Host proves nothing, even as the HTTPS public address', () => {
  // The public address set to `https://<private address>`: a plain relay on another port of it carries a LAN client's Host too.
  const own = ['192.0.2.10', '2001:db8::10'];
  const routes = ['192.0.2.10', '2001:db8::10', '::ffff:c000:20a', 'boite.example'];
  expect(encryptedLink('192.0.2.10', '192.0.2.10:8080', null, null, false, routes, own)).toBe(false);
  expect(encryptedLink('192.0.2.10', '192.0.2.10', null, null, false, routes, own)).toBe(false);
  expect(encryptedLink('192.0.2.10', '192.0.2.10:8080', 'http://tauri.localhost', null, false, routes, own)).toBe(false);
  expect(encryptedLink('::ffff:192.0.2.10', '192.0.2.10:8080', null, 'encrypted', false, routes, own)).toBe(false);
  expect(encryptedLink('192.0.2.10', '[2001:db8::10]:8080', null, null, false, routes, own)).toBe(false);
  // `new URL` writes `https://[::ffff:192.0.2.10]` in hex: the same address.
  expect(encryptedLink('192.0.2.10', '[::ffff:c000:20a]:8080', null, null, false, routes, own)).toBe(false);
  // A loopback name or address as the public address proves nothing here either.
  expect(encryptedLink('192.0.2.10', 'localhost:8080', null, null, false, ['localhost'], own)).toBe(false);
  expect(encryptedLink('192.0.2.10', '[::ffff:7f00:1]:8080', null, null, false, ['::ffff:7f00:1'], own)).toBe(false);
  // An HTTPS page still proves its hop, and a name in the list stays a proof.
  expect(encryptedLink('192.0.2.10', '192.0.2.10:8443', 'https://192.0.2.10:8443', null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', '192.0.2.10', 'https://192.0.2.10', null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', 'boite.example', null, null, false, routes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', 'boite.example:443', 'http://tauri.localhost', null, false, routes, own)).toBe(true);
  // The tailnet address, which the caller leaves out of the addresses reached in plain, stays a proof: a client reaches it
  // through WireGuard only. Counted among them, or off the list, it is not one.
  const tailnetRoutes = ['100.64.0.15', 'boite.example'];
  expect(encryptedLink('192.0.2.10', '100.64.0.15:3773', 'http://tauri.localhost', null, true, tailnetRoutes, own)).toBe(true);
  expect(encryptedLink('192.0.2.10', '100.64.0.15:3773', null, null, true, tailnetRoutes, [...own, '100.64.0.15'])).toBe(false);
  expect(encryptedLink('192.0.2.10', '100.64.0.15:3773', null, null, false, ['boite.example'], own)).toBe(false);
  // Loopback keeps the rule it had: there the public address counts whatever it is.
  expect(encryptedLink('127.0.0.1', '192.0.2.10:8080', null, null, false, routes, own)).toBe(true);
  expect(encryptedLink('127.0.0.1', 'boite.example', null, null, false, routes, own)).toBe(true);
  expect(encryptedLink('127.0.0.1', '192.0.2.20:8080', 'http://192.0.2.20:8080', null, false, routes, own)).toBe(false);
});

test('boite secret list says until when in local time: the clock today, the date on another day', () => {
  const now = new Date(2026, 11, 8, 17, 31, 26).getTime();
  expect(heldUntil(new Date(2026, 11, 8, 18, 31, 26, 399).getTime(), now)).toBe('18:31');
  expect(heldUntil(new Date(2026, 11, 9, 0, 5).getTime(), now)).toBe('2026-12-09 00:05');
});

test('in plain, a key travels only inside a private network, or from the proxy of an HTTPS page there', () => {
  const link = (address: string, host: string | null, origin: string | null = null, relayed: string | null = null) => linkOf(address, host, origin, relayed, false);
  // At home by address, by a local name, over IPv6, and through the gateway of a container.
  for (const [address, host] of [
    ['192.168.1.20', '192.168.1.60:3773'], ['::ffff:10.0.0.4', '10.0.0.2:3773'], ['172.17.0.1', '192.168.1.60:3773'], ['192.168.1.20', 'nas:3773'],
    ['192.168.1.20', 'NAS.local:3773'], ['192.168.1.20', 'nas.home.arpa'], ['fe80::4%3', '[fe80::10]:3773'], ['fd12:3456::4', '[fd12:3456::10]:3773'],
    ['100.101.102.103', '100.64.0.15:3773'], ['172.17.0.1', 'box.tail.ts.net:3773'], ['127.0.0.1', '192.168.1.60:3773'],
  ] as const) expect([address, host, link(address, host)]).toEqual([address, host, 'private']);
  // From outside, or by a name of the internet, whose client hides behind that gateway.
  for (const [address, host] of [
    ['203.0.113.4', '192.168.1.60:3773'], ['172.17.0.1', '203.0.113.9:3773'], ['172.17.0.1', 'boite.example'], ['172.32.0.1', '192.168.1.60:3773'],
    ['192.168.1.20', '10.boite.example'], ['192.168.1.20', null], ['192.168.1.20', ''],
  ] as const) expect([address, host, link(address, host)]).toEqual([address, host, 'plain']);
  // A proxy in another container: its page was HTTPS, and only the way from it is plain.
  expect(link('172.18.0.3', 'boite.example', 'https://boite.example')).toBe('private');
  expect(link('203.0.113.4', 'boite.example', 'https://boite.example')).toBe('plain');
  // One that asks for the core by a name of its own hides neither the page nor the clients it speaks for.
  for (const [origin, clients, is] of [
    [null, null, 'private'], ['http://nas:3773', '192.168.1.20', 'private'], ['http://tauri.localhost', 'fd12:3456::4, 172.18.0.2', 'private'],
    ['https://boite.example', '203.0.113.4', 'private'], ['http://boite.example', null, 'plain'], ['http://tauri.localhost', '203.0.113.4, 172.18.0.2', 'plain'],
    [null, '2001:db8::4', 'plain'], [null, 'unknown', 'plain'], [null, '192.168.1.20, 203.0.113.4', 'plain'],
  ] as const) expect([origin, clients, linkOf('172.18.0.3', 'core:3773', origin, null, false, [], [], clients)]).toEqual([origin, clients, is]);
  // One of this machine that asks by a loopback name does not either.
  for (const [origin, clients, is] of [
    [null, null, 'encrypted'], ['http://localhost:5173', null, 'encrypted'], ['http://tauri.localhost', null, 'encrypted'], ['https://boite.example', '203.0.113.4', 'encrypted'],
    ['http://nas:3773', null, 'private'], [null, '192.168.1.20', 'private'], ['http://boite.example', null, 'plain'], [null, '203.0.113.4', 'plain'],
    ['http://localhost:5173', '203.0.113.4', 'plain'],
  ] as const) expect([origin, clients, linkOf('127.0.0.1', '127.0.0.1:3773', origin, null, false, [], [], clients)]).toEqual([origin, clients, is]);
  // A proxy that also serves the public name in plain hands it over as it is: the page tells how the client came.
  for (const [address, host, origin, is] of [
    ['127.0.0.1', 'boite.example', 'https://boite.example', 'encrypted'], ['127.0.0.1', 'boite.example', null, 'encrypted'],
    ['127.0.0.1', 'boite.example', 'http://boite.example', 'plain'], ['192.0.2.10', 'boite.example', 'http://boite.example', 'plain'],
    ['127.0.0.1', '100.64.0.15:3773', 'http://100.64.0.15:3773', 'encrypted'], ['127.0.0.1', '100.64.0.15:3773', 'http://boite.example', 'plain'],
  ] as const) expect([address, host, origin, linkOf(address, host, origin, null, true, ['100.64.0.15', 'boite.example'], ['192.0.2.10'])]).toEqual([address, host, origin, is]);
  // The app's own page came with it.
  expect(link('192.168.1.20', 'boite.example', 'https://tauri.localhost')).toBe('plain');
  // The weaker of the two hops of a relayed socket counts.
  expect(link('127.0.0.1', '127.0.0.1:3773', null, 'encrypted')).toBe('encrypted');
  expect(link('127.0.0.1', '127.0.0.1:3773', null, 'private')).toBe('private');
  expect(link('127.0.0.1', '127.0.0.1:3773', null, 'plain')).toBe('plain');
  expect(link('192.168.1.20', '192.168.1.60:3773', null, 'encrypted')).toBe('private');
  expect(link('192.168.1.20', '192.168.1.60:3773', null, 'plain')).toBe('plain');
});
