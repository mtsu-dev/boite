/**
 * Stands for `packages/core/test/harness.ts` when `tests.ts` runs a file on another core: the same names, but
 * `startTestCore` starts the program of `BOITE_TEST_CORE`, and `core` is what `tests-answers.ts` makes of it.
 */
import * as bun from 'bun:test';
import { appendFileSync, mkdirSync, mkdtempSync, openSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { OPEN_AGENT_DEFAULTS, type RpcMethodName, type RpcMethods } from '../../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import * as drivers from '../../packages/core/src/drivers/index.ts';
import * as real from '../../packages/core/test/harness.ts';
import type { TestCore, TestCoreOptions } from '../../packages/core/test/harness.ts';
import { Inside, TAILNET, coreOf, invite, shownInPart, type Far } from './tests-answers.ts';
import { asPlayed, askGmail, playGmail } from './tests-gmail.ts';
import { isPlayed, kept, play, setDriver } from './tests-driver.ts';
import { answered, asked } from './tests-names.ts';
import { askNow } from './tests-socket.ts';

const PROGRAM = process.env.BOITE_TEST_CORE as string;
/** Where the runner reads which processes to end after a file that was stopped. */
const PIDS = process.env.BOITE_TEST_PIDS as string;
const READY = /boite-core ready (\S+)/;
/** What of the options has a meaning outside of the core. `mail` only says where to find a mailbox. */
const OPTIONS = ['port', 'settings', 'agentDefaults', 'boiteGuide', 'onShutdown', 'dataDir', 'policyFile', 'mail'];
const loopback = ['127.0.0.1', 'localhost', '[::1]'];

/** The internet of the cores: what the test put in place of `fetch`, else what it serves on this machine. */
const fetchOf = globalThis.fetch;
const web = Bun.serve({
  hostname: '127.0.0.1',
  port: 0,
  idleTimeout: 0,
  async fetch(request) {
    const url = new URL(request.url);
    const near = loopback.includes(url.hostname);
    if (globalThis.fetch !== fetchOf) {
      url.protocol = near ? 'http:' : 'https:';
      const body = request.body === null ? {} : { body: await request.arrayBuffer() };
      return globalThis.fetch(url.href, { method: request.method, headers: request.headers, ...body });
    }
    const said = near && url.port !== String(web.port) ? undefined : await askGmail(request, fetchOf).catch(() => undefined);
    if (said !== undefined) return said;
    if (!near) return new Response(null, { status: 503 });
    return fetchOf(new Request(request, { redirect: 'manual' })).catch(() => new Response(null, { status: 502 }));
  },
});
web.unref();

/** The variables the true harness sets, in the test's own process as it does: some tests read them there. */
function surroundings(dataDir: string): void {
  Object.assign(process.env, {
    BOITE_DATA_DIR: dataDir,
    BOITE_DRAFTS_DIR: join(dataDir, 'Documents', 'Boite'),
    BOITE_ECHO: '1',
    BOITE_HOST_AGENTS: '0',
    BOITE_TAILNET: '0',
    BOITE_FLEET_LINK: '',
    BOITE_TERMINAL_SHELL: '/bin/sh',
  });
}

/** What the test changed of its variables since its core started: the TypeScript one, in the same process, sees that. */
function lend(began: NodeJS.ProcessEnv): void {
  const names = new Set([...Object.keys(began), ...Object.keys(process.env)]);
  const changed = [...names].filter((name) => /^\w+$/.test(name) && process.env[name] !== began[name]);
  const line = (name: string): string => {
    const value = process.env[name];
    return value === undefined ? `unset ${name}\n` : `export ${name}='${value.replaceAll("'", `'\\''`)}'\n`;
  };
  const text = changed.map(line).join('');
  if (text !== lent) writeFileSync(join(dirname(PIDS), 'env'), text);
  lent = text;
}
let lent = '';

async function startTestCore(options: TestCoreOptions = {}): Promise<TestCore> {
  isAsked = true;
  const other = Object.entries(options).find(([name, value]) => value !== undefined && !OPTIONS.includes(name));
  if (other !== undefined) throw new Inside(`startTestCore({ ${other[0]} })`);
  const dataDir = options.dataDir ?? mkdtempSync(join(tmpdir(), 'boite-core-'));
  const isNew = !(await Bun.file(join(dataDir, 'boite.db')).exists());
  surroundings(dataDir);
  mkdirSync(homedir(), { recursive: true });
  const played = process.env.BOITE_TEST_PLAYS === undefined ? undefined : play(dataDir, PROGRAM, (id) => {
    const thread = isStopped ? null : core.journal.getThread(id);
    const turn = core.journal.lastTurn(id);
    if (thread === null || turn === null) return undefined;
    const prompt = Array.from(core.journal.walkTurnMessages(id, turn.id)).filter((message) => message.role === 'user');
    const card = (text: string): string | undefined => core.threads.listQuestions(id).find((one) => one.text === text)?.id
      ?? core.threads.listPermissions(id).find((one) => one.toolName === text)?.id;
    return { thread, turn, card, hasFiles: prompt.some(({ parts }) => parts.some(({ type }) => type !== 'text')) };
  });
  if (options.mail?.gmailUrl !== undefined) playGmail(options.mail.gmailUrl, web.url.origin);
  const log = join(dataDir, 'core.log');
  const tailscale = join(dataDir, 'tailscale');
  writeFileSync(tailscale, `#!/bin/sh\nexec cat '${join(dataDir, TAILNET)}'\n`, { mode: 0o755 });
  const began = { ...process.env };
  lend(began);
  const program = Bun.spawn([PROGRAM, 'core', '--port', String(options.port ?? 0)], {
    env: {
      ...process.env,
      ...(played === undefined ? {} : { BOITE_ECHO: undefined }),
      BOITE_TAILSCALE_CLI: tailscale,
      BOITE_WEB: `127.0.0.1:${web.port}`,
      BOITE_POLICY_FILE: options.policyFile ?? join(dataDir, 'no-policy.json'),
      BOITE_HOST_ALONE: '10',
      BOITE_MAIL_PACE: options.mail?.pollMs?.toString(),
      // The test agent of the TypeScript core says 16 letters every 5 ms, this one a word at a time.
      BOITE_ECHO_PACE: '2',
    },
    stdin: 'ignore',
    stdout: 'pipe',
    stderr: openSync(log, 'a'),
  });
  appendFileSync(PIDS, `${program.pid}\n`);
  const url = await ready(program.stdout, log);
  const { token } = JSON.parse(readFileSync(join(dataDir, 'core.json'), 'utf8')) as { token: string };
  showKey(dataDir);

  const clients: CoreClient[] = [];
  const open = async (): Promise<CoreClient> => {
    const client = await connect(url, token);
    clients.push(client);
    const ask = client.call.bind(client);
    const call = (async (method: RpcMethodName, params: never) => asPlayed(await ask(method, params))) as typeof client.call;
    const plain = { ...client, call } as CoreClient;
    const inviting = ((method, params) => method === 'contacts.invite' ? invite(far, plain, params as never) : call(method, params)) as typeof client.call;
    client.call = (async (method: RpcMethodName, params: never) => {
      lend(began);
      if (method === 'providers.reload') played?.settle();
      const result = answered(await inviting(method, asked(params)));
      if (played === undefined) return result;
      // The TypeScript core has asked the driver when it answers, this one starts the agent meanwhile.
      const thread = method === 'delegation.spawn' ? (result as RpcMethods['delegation.spawn']['result']).thread.id
        : ['turns.start', 'threads.compact'].includes(method) ? (params as { threadId: string }).threadId : undefined;
      const isAwaited = (id: string): boolean => !isPlayed(id) && ['queued', 'running'].includes(core.journal.lastTurn(id)?.status ?? '');
      for (const until = Date.now() + 1000; thread !== undefined && Date.now() < until && isAwaited(thread);) await Bun.sleep(5);
      return result;
    }) as typeof client.call;
    return client;
  };
  let isStopped = false;
  up += 1;
  const end = async (): Promise<void> => {
    if (isStopped) return;
    isStopped = true;
    up -= 1;
    played?.forget();
    // With its agents, which live in a process of their own.
    await fetchOf(`${url}/shutdown`, { method: 'POST', headers: { authorization: `Bearer ${token}` } }).catch(() => undefined);
    await Promise.race([program.exited, Bun.sleep(5000)]);
    program.kill('SIGKILL');
    await program.exited;
  };
  void program.exited.then(() => {
    if (!isStopped) options.onShutdown?.();
  });

  const defaults = isNew && options.agentDefaults !== 'boot' ? { ...OPEN_AGENT_DEFAULTS, contacts: true } : {};
  const setup = await connect(url, token);
  await setup.call('settings.set', { asyncQuestions: false, shortAnswers: false, ...defaults, ...options.settings });
  if (options.boiteGuide !== true) await setup.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
  setup.close();

  const far: Far = {
    dataDir,
    now(method, params, as = token) {
      // One that ends as it was asked to has no answers left, where the true one still is in the test's own process.
      if (isStopped || program.exitCode === 0) throw new Inside(`${method} of a core that has stopped`);
      return answered(asPlayed(askNow({ url, token: as, method, params: asked(params) }))) as never;
    },
    client: open,
    info: setup.core,
    url,
    isAtWork: isPlayed,
    stop: end,
  };

  const core = coreOf(far) as TestCore['core'];
  return {
    core,
    server: { url, port: Number(new URL(url).port), stop: end } as TestCore['server'],
    url,
    token,
    dataDir,
    connect: open,
    async stop() {
      generation += 1;
      for (const client of clients) client.close();
      await end();
      delete process.env.BOITE_DATA_DIR;
      if (options.dataDir === undefined) await real.removeDir(dataDir);
    },
  };
}

/** A test that signs in the name of a core reads its key where the TypeScript core has it. */
function showKey(dataDir: string): void {
  const { own } = JSON.parse(readFileSync(join(dataDir, 'keys.json'), 'utf8')) as { own: string };
  // The form that every library reads has the secret half alone, after 16 bytes that say which kind it is.
  const secret = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(own, 'base64').subarray(16, 48)]);
  writeFileSync(join(dataDir, 'coordination-key.pem'), `-----BEGIN PRIVATE KEY-----\n${secret.toString('base64')}\n-----END PRIVATE KEY-----\n`, { mode: 0o600 });
}

/** The address of a core that has just started. */
async function ready(said: ReadableStream<Uint8Array>, log: string): Promise<string> {
  let text = '';
  const decoder = new TextDecoder();
  for await (const piece of said) {
    text += decoder.decode(piece, { stream: true });
    const url = READY.exec(text)?.[1];
    if (url !== undefined) return url;
  }
  throw new Error(`the core did not start: ${readFileSync(log, 'utf8').trim().split('\n').at(-1)}`);
}

/** How many cores have stopped: a wait that outlives the one it began with says nothing, as in the true harness. */
let generation = 0;

function waitFor(predicate: () => boolean, timeoutMs = 5000): Promise<void> {
  const late = new Error('timed out waiting for a condition');
  const [started, mine] = [Date.now(), generation];
  return new Promise((resolve, reject) => {
    const look = (): void => {
      if (mine !== generation) return;
      try {
        if (predicate()) resolve();
        else if (Date.now() - started > timeoutMs) reject(late);
        else setTimeout(look, 10);
      } catch (error) {
        reject(error);
      }
    };
    look();
  });
}

/** How many cores are up, and whether this test had any. */
let up = 0;
let isAsked = false;
let putBack: (() => void) | undefined;
bun.beforeEach(() => {
  isAsked = up > 0;
  putBack = kept();
});
bun.afterEach(() => {
  putBack?.();
  if (!isAsked) console.error('inside: this test starts no core');
});

/** What a test puts in place of a function of the TypeScript core, or of its clock, changes nothing in another one. */
/** The true one, taken before `bun:test` is replaced: `bun.spyOn` is ours after that, and would call itself for ever. */
const spyOnOf = bun.spyOn;
const spyOn = ((target: object, name: string) => {
  if (target === globalThis || target === console) return spyOnOf(target as typeof console, name as 'log');
  throw new Inside(`spyOn(${target === Date ? 'Date' : target.constructor?.name ?? 'core'}, '${name}')`);
}) as typeof bun.spyOn;
const setSystemTime = (time?: Date | number): typeof bun.jest => {
  if (time !== undefined) throw new Inside('setSystemTime()');
  return bun.jest;
};

const { structuredClone } = globalThis;
globalThis.structuredClone = ((value: unknown, options?: StructuredSerializeOptions) => {
  if (typeof value === 'object' && value !== null && shownInPart.has(value)) throw new Inside('a copy of a record of the core');
  return structuredClone(value, options);
}) as typeof structuredClone;

const stands = async (path: string, module: object): Promise<void> => { await bun.mock.module(path, () => module); };
const tests = join(import.meta.dir, '../../packages/core');
const mine = { ...bun, spyOn, setSystemTime };
await stands(join(tests, 'src/drivers/index.ts'), { ...drivers, setDriver });
await stands(join(tests, 'test/harness.ts'), { ...real, startTestCore, waitFor });
await stands('bun:test', mine);
