import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_ENV, type BrowserReply } from '@boite/contracts';
import { boiteosLabels, boiteosParams, threadAddress } from '../src/boiteos/thread-address.ts';
import { findChromium } from '../src/browser/chromium.ts';
import { runCli } from '../src/cli.ts';
import { connect } from '../src/client.ts';
import { echoThread, startTestCore, waitFor, type TestCore } from './harness.ts';

const pair = { thread: 'fix-login', project: 'shop' };
const CORE_PORT = 3773;
const rewrite = (url: string) => threadAddress(url, pair, port => port === CORE_PORT);

test('an http loopback address with a port becomes the thread\'s own, its path, query and hash kept', () => {
  const there = 'http://5173.fix-login.shop.localhost:8070';
  expect(rewrite('http://localhost:5173/')).toBe(`${there}/`);
  expect(rewrite('http://localhost:5173')).toBe(there);
  expect(rewrite('http://127.0.0.1:5173/a/b?next=%2Fc&x=1#d')).toBe(`${there}/a/b?next=%2Fc&x=1#d`);
  expect(rewrite('http://[::1]:5173?q=http://localhost:9/#top')).toBe(`${there}?q=http://localhost:9/#top`);
  expect(rewrite('HTTP://LocalHost:5173/')).toBe(`${there}/`);
});

test('https, the core\'s own port, .localhost names, other hosts and an address without a port are left alone', () => {
  for (const url of [
    'https://localhost:5173/',
    `http://localhost:${CORE_PORT}/`, `http://127.0.0.1:${CORE_PORT}/x`, `http://[::1]:${CORE_PORT}/`,
    'http://app.localhost:5173/', 'http://5173.fix-login.shop.localhost:8070/',
    'http://example.com:5173/', 'http://192.168.1.20:5173/', 'http://127.0.0.2:5173/', 'http://localhost.example.com:5173/',
    'http://localhost/', 'http://localhost:0/', 'http://localhost:70000/',
    // Another host behind a loopback-looking login or port.
    'http://localhost:5173@example.com/', 'http://example.com/?u=http://localhost:5173/',
  ]) expect(rewrite(url)).toBe(url);
});

test('each name is one DNS label, lower-cased, or there is no pair', () => {
  expect(boiteosLabels({ thread: 'Fix-Login', project: 'SHOP2' })).toEqual({ thread: 'fix-login', project: 'shop2' });
  expect(boiteosLabels({ thread: 'a'.repeat(63), project: 'b' })).toEqual({ thread: 'a'.repeat(63), project: 'b' });
  for (const bad of ['', 'a.b', 'a/b', 'a:1', 'a@b', 'a b', 'a_b', '-a', 'a-', 'é', 'a\n', 'a'.repeat(64), 7, null, undefined]) {
    expect(boiteosLabels({ thread: bad, project: 'shop' })).toBeNull();
    expect(boiteosLabels({ thread: 'fix-login', project: bad })).toBeNull();
  }
  expect(boiteosLabels(null)).toBeNull();
  // The CLI sends both names or none.
  expect(boiteosParams({ BOITEOS_THREAD: 'fix-login', BOITEOS_PROJECT: 'shop' })).toEqual({ boiteos: pair });
  for (const env of [{}, { BOITEOS_THREAD: 'fix-login' }, { BOITEOS_PROJECT: 'shop' }, { BOITEOS_THREAD: '', BOITEOS_PROJECT: 'shop' }]) expect(boiteosParams(env)).toEqual({});
});

let h: TestCore | undefined;
afterEach(async () => { await h?.stop(); h = undefined; });

/** A core whose browser only notes the addresses it is asked to open, and the CLI as an agent of `threadId` runs it. */
async function recorded() {
  const harness = h = await startTestCore();
  const owner = await harness.connect();
  const { threadId } = await echoThread(harness, owner);
  const opened: string[] = [];
  harness.core.browser.command = (async ({ action }: { action: { kind: string; url?: string } }) => {
    if (action.url !== undefined) opened.push(action.url);
    return { tabId: 'browser:test' };
  }) as unknown as typeof harness.core.browser.command;
  harness.core.browser.remoteInput = (async ({ input }: { input: { kind: string; url?: string } }) => {
    if (input.url !== undefined) opened.push(input.url);
    return { ok: true };
  }) as unknown as typeof harness.core.browser.remoteInput;
  const boite = async (args: string[], names: Record<string, string> = {}, thread = threadId) => {
    let err = '';
    const env = { [AGENT_ENV.threadId]: thread, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(thread), ...names };
    const code = await runCli(args, { cwd: harness.dataDir, env, out: () => {}, err: text => { err += text; } });
    expect({ code, err }).toEqual({ code: 0, err: '' });
    return opened.splice(0);
  };
  return { harness, owner, threadId, opened, boite };
}

const NAMES = { BOITEOS_THREAD: 'Fix-Login', BOITEOS_PROJECT: 'shop' };
const THERE = 'http://5173.fix-login.shop.localhost:8070/';

test('every command that opens a page reaches the thread\'s server, and nothing changes without the two names', async () => {
  const { harness, owner, threadId, boite } = await recorded();
  const script = join(harness.dataDir, 'open.js');
  writeFileSync(script, 'await page.goto("http://localhost:5173/");');
  const commands = [['browse', 'http://localhost:5173/'], ['browser', 'open', 'http://localhost:5173/'], ['browser', 'navigate', 'http://localhost:5173/'], ['browser', 'tab', 'new', 'http://localhost:5173/'], ['browser', 'run', script]];
  for (const command of commands) expect(await boite(command)).toEqual(['http://localhost:5173/']);
  for (const command of commands) {
    // Put away and back, the conversation has no pair: each command has to send the names itself.
    await owner.call('threads.archive', { threadId, archived: true });
    await owner.call('threads.archive', { threadId, archived: false });
    expect(await boite(command, NAMES)).toEqual([THERE]);
  }
  // The core's own pages answer on the host.
  expect(await boite(['browser', 'open', `${harness.url}/`], NAMES)).toEqual([`${harness.url}/`]);
  // A bad name is no pair, and drops the one before it.
  expect(await boite(['browser', 'open', 'http://localhost:5173/'], { ...NAMES, BOITEOS_PROJECT: 'shop.example.com/' })).toEqual(['http://localhost:5173/']);
  expect(await boite(['browser', 'open', 'http://localhost:5173/'])).toEqual(['http://localhost:5173/']);
});

test('a preview the core serves opens as it is in a conversation of a BoiteOS thread', async () => {
  const { harness, owner, threadId, boite } = await recorded();
  const { cwd } = harness.core.threads.require(threadId);
  mkdirSync(cwd, { recursive: true });
  writeFileSync(join(cwd, 'page.html'), '<title>Page</title>');
  const { url } = await owner.call('artifacts.preview', { threadId, path: 'page.html' });
  expect(new URL(url).hostname).toBe('127.0.0.1');
  expect(await boite(['browser', 'open', url], NAMES)).toEqual([url]);
  await owner.call('artifacts.previewClose', { threadId, path: 'page.html' });
});

test('what the user opens in the conversation follows its agent, never another conversation or a caller that is no agent', async () => {
  const { harness, owner, threadId, opened, boite } = await recorded();
  const { threadId: other } = await echoThread(harness, owner, 'other');
  const typed = async (thread: string) => {
    await owner.call('browser.command', { threadId: thread, action: { kind: 'open', url: 'http://localhost:5173/', manual: true } });
    await owner.call('browser.remoteInput', { threadId: thread, frameId: 'frame', input: { kind: 'navigate', url: 'http://localhost:5173/' } });
    return opened.splice(0);
  };
  const plain = ['http://localhost:5173/', 'http://localhost:5173/'];
  expect(await typed(threadId)).toEqual(plain);
  // The owner's own call names no thread, whatever it sends.
  await owner.call('browser.command', { threadId, action: { kind: 'status' }, boiteos: pair });
  expect(await typed(threadId)).toEqual(plain);

  expect(await boite(['browser', 'status'], NAMES)).toEqual([]);
  expect(await typed(threadId)).toEqual([THERE, THERE]);
  expect(await typed(other)).toEqual(plain);
  // Not every call of the CLI carries the names: one without them keeps the pair.
  expect(await boite(['browser', 'status'])).toEqual([]);
  expect(await typed(threadId)).toEqual([THERE, THERE]);
  // A wait looks for the address the tab shows; a pattern that names no port of this machine stays.
  expect(await boite(['browser', 'wait', '--url', 'http://localhost:5173/**'], NAMES)).toEqual([`${THERE}**`]);
  expect(await boite(['browser', 'wait', '--url', '**/cart'], NAMES)).toEqual(['**/cart']);

  await owner.call('turns.start', { threadId, prompt: 'hello' });
  await waitFor(() => harness.core.journal.lastTurn(threadId) !== null);
  const { questionId } = await owner.call('questions.ask', { threadId, text: 'Does the new page look right?', options: ['Yes', 'No'], open: 'http://localhost:5173/' });
  await owner.call('questions.openPage', { threadId, questionId });
  expect(opened.splice(0)).toEqual([THERE]);

  // Put away, the conversation forgets the thread it ran in.
  await owner.call('threads.archive', { threadId, archived: true });
  await owner.call('threads.archive', { threadId, archived: false });
  expect(await typed(threadId)).toEqual(plain);
});

// Chromium resolves any `.localhost` name to this machine, as it does on BoiteOS: a server here stands in for the proxy.
const real = findChromium().path ? test : test.skip;
real('the browser opens the address of the thread and shows what its server answers', async () => {
  const hosts: string[] = [];
  const page = (request: Request) => { hosts.push(request.headers.get('host') ?? ''); return new Response('<title>Thread server</title>', { headers: { 'content-type': 'text/html' } }); };
  const proxy = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: page });
  const harness = h = await startTestCore();
  const owner = await harness.connect();
  const { threadId } = await echoThread(harness, owner);
  const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
  try {
    // The proxy's fixed port may be taken on this machine: the browser is sent to the stand-in's.
    const command = harness.core.browser.command.bind(harness.core.browser);
    harness.core.browser.command = (params, signal) => command('url' in params.action && params.action.url ? { ...params, action: { ...params.action, url: params.action.url.replace(':8070/', `:${proxy.port}/`) } as typeof params.action } : params, signal);
    const reply: BrowserReply = await agent.call('browser.command', { threadId, action: { kind: 'open', url: 'http://localhost:5173/cart?id=4' }, boiteos: pair });
    expect(reply.title).toBe('Thread server');
    expect(reply.url).toBe(`http://5173.fix-login.shop.localhost:${proxy.port}/cart?id=4`);
    expect(hosts[0]).toBe(`5173.fix-login.shop.localhost:${proxy.port}`);
    await agent.call('browser.command', { threadId, action: { kind: 'wait', url: 'http://localhost:5173/cart', timeoutMs: 3000 }, boiteos: pair });
  } finally { agent.close(); await proxy.stop(true); }
}, 60_000);
