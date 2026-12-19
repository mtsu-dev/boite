import { afterEach, expect, test } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { createServer, type Server, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ROOT_COMMAND_TOOL } from '@boite/contracts';
import { ROOT_WATCH_TIMING, shellLine } from '../src/boiteos/root-requests.ts';
import { thrown } from './settle.ts';
import { echoThread, removeDir, startTestCore, startTurn, waitFor, type TestCore } from './harness.ts';

/** A stand-in osd: the agents socket's `root` op, line by line. */
interface FakeOsd {
  path: string;
  /** Every line the core sent, parsed, across connections. */
  lines: unknown[];
  connections: number;
  send(value: unknown): void;
  /** Drops the current connection, as an osd restart would. */
  drop(): void;
  close(): Promise<void>;
}

async function fakeOsd(dir: string, first: unknown = { watching: { held: 0 } }): Promise<FakeOsd> {
  const path = join(dir, 'agents.sock');
  const lines: unknown[] = [];
  let current: Socket | null = null;
  const osd: FakeOsd = {
    path, lines, connections: 0,
    send: value => current?.write(`${JSON.stringify(value)}\n`),
    drop: () => current?.destroy(),
    close: () => new Promise(done => { current?.destroy(); server.close(() => done()); }),
  };
  const server: Server = createServer(socket => {
    current = socket;
    osd.connections += 1;
    let buffer = '';
    socket.on('data', chunk => {
      buffer += chunk.toString();
      for (let end = buffer.indexOf('\n'); end >= 0; end = buffer.indexOf('\n')) {
        const line = JSON.parse(buffer.slice(0, end)) as Record<string, unknown>;
        buffer = buffer.slice(end + 1);
        lines.push(line);
        if (line.op === 'root') socket.write(`${JSON.stringify(first)}\n`);
      }
    });
    socket.on('error', () => undefined);
  });
  await new Promise<void>(done => server.listen(path, done));
  return osd;
}

let harness: TestCore | undefined;
let osd: FakeOsd | undefined;
let dir: string | undefined;
const env = { socket: process.env.BOITEOS_AGENTS_SOCKET, on: process.env.BOITE_ROOT_REQUESTS };
const timing = { ...ROOT_WATCH_TIMING };

afterEach(async () => {
  await harness?.stop();
  await osd?.close();
  if (dir) await removeDir(dir);
  harness = osd = dir = undefined;
  Object.assign(ROOT_WATCH_TIMING, timing);
  for (const [key, value] of [['BOITEOS_AGENTS_SOCKET', env.socket], ['BOITE_ROOT_REQUESTS', env.on]] as const) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
});

/** A core watching a stand-in osd, and a thread whose one turn already ended. */
async function setup(first?: unknown) {
  dir = mkdtempSync(join(tmpdir(), 'boite-root-'));
  osd = await fakeOsd(dir, first);
  process.env.BOITEOS_AGENTS_SOCKET = osd.path;
  process.env.BOITE_ROOT_REQUESTS = '1';
  ROOT_WATCH_TIMING.retryMs = 20;
  harness = await startTestCore();
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  const { finished } = await startTurn(client, threadId, 'hello');
  await finished;
  await waitFor(() => osd!.lines.length > 0);
  expect(osd.lines[0]).toEqual({ op: 'root', root: { do: 'watch' } });
  return { client, threadId, core: harness.core, osd };
}

/** The thread's one open card, once the core has drawn it. */
async function card(client: Awaited<ReturnType<TestCore['connect']>>, threadId: string, previous?: string) {
  for (let tries = 0; tries < 200; tries += 1) {
    const open = (await client.call('permissions.list', { threadId })).find(request => request.id !== previous);
    if (open) return open;
    await Bun.sleep(10);
  }
  throw new Error('no root card was drawn');
}

function ask(id: string, boiteThread: string, argv = ['systemctl', 'restart', 'my unit']) {
  return { ask: { id, boite_thread: boiteThread, thread: 'boite-7', argv, cwd: '/etc', timeout_secs: 120, at: 1 } };
}

function rootPart(core: TestCore['core'], threadId: string, requestId: string) {
  for (const message of core.journal.listMessages(threadId)) {
    for (const part of message.parts) if (part.type === 'permission' && part.requestId === requestId) return part;
  }
  return null;
}

// The core watches osd only on Linux, where BoiteOS runs (RootRequests.start).
const linux = test.skipIf(process.platform !== 'linux');

linux('a held root command is a once-only card no mode answers, and the owner answer goes back to osd', async () => {
  const { client, threadId, core, osd } = await setup();
  osd.send(ask('r1', threadId));
  const request = await card(client, threadId);
  expect(request.toolName).toBe(ROOT_COMMAND_TOOL);
  expect(request.input).toMatchObject({ command: "systemctl restart 'my unit'", argv: ['systemctl', 'restart', 'my unit'], cwd: '/etc', cwd_shared: false, timeout_secs: 120 });
  expect(rootPart(core, threadId, request.id)).toMatchObject({ decision: null });

  // Always is refused, and No limits leaves it waiting.
  expect(await thrown(client.call('permissions.answer', { requestId: request.id, decision: 'allow', always: true }))).toThrow('allowed once');
  await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
  expect((await client.call('permissions.list', { threadId })).map(r => r.id)).toEqual([request.id]);
  expect(osd.lines).toHaveLength(1);

  // The same ask sent again (a new connection, a lagging watcher) draws no second card.
  osd.send(ask('r1', threadId));
  await Bun.sleep(50);
  expect(await client.call('permissions.list', { threadId })).toHaveLength(1);

  await client.call('permissions.answer', { requestId: request.id, decision: 'allow' });
  await waitFor(() => osd.lines.length === 2);
  expect(osd.lines[1]).toEqual({ answer: { id: 'r1', allow: true } });
  await waitFor(() => rootPart(core, threadId, request.id)?.decision === 'allow');
  expect(core.rootRequests.open).toBe(0);

  // A folder another account can change is said on the card, and a hidden character in it is written out.
  osd.send({ ask: { ...ask('r9', threadId).ask, cwd: '/home/x\u202E', cwd_shared: true } });
  const shared = await card(client, threadId);
  expect(shared.input).toMatchObject({ cwd_shared: true });
  expect(shared.description).toContain(`from $'/home/x\\u202e',`);
  expect(shared.description).toStartWith('Another account than root can change that folder');
});

linux('osd ending a request, a lost connection and an unknown thread close the card or draw none, without running anything', async () => {
  const { client, threadId, core, osd } = await setup();
  // A thread this core does not know (another core on the machine may): no card, no answer.
  osd.send(ask('r2', 'thr_unknown'));
  await Bun.sleep(100);
  expect(osd.lines).toHaveLength(1);
  expect(await client.call('permissions.list', { threadId })).toEqual([]);

  // Expired in osd: the card closes as unanswered and nothing goes back.
  osd.send(ask('r3', threadId));
  const expired = await card(client, threadId);
  osd.send({ settled: { id: 'r3', outcome: 'expired' } });
  await waitFor(() => rootPart(core, threadId, expired.id)?.decision === 'deny');
  expect(rootPart(core, threadId, expired.id)).toMatchObject({ unanswered: true });
  expect(await client.call('permissions.list', { threadId })).toEqual([]);

  // osd restarts: the open card closes, the core watches again on a new connection.
  osd.send(ask('r4', threadId));
  const lost = await card(client, threadId, expired.id);
  osd.drop();
  await waitFor(() => rootPart(core, threadId, lost.id)?.decision === 'deny');
  await waitFor(() => osd.connections === 2 && osd.lines.length === 2);
  expect(osd.lines[1]).toEqual({ op: 'root', root: { do: 'watch' } });
  expect(osd.lines.some(line => JSON.stringify(line).includes('"allow":true'))).toBe(false);
});

linux('an osd without root requests is asked again only much later', async () => {
  ROOT_WATCH_TIMING.unsupportedMs = 60_000;
  const { osd } = await setup({ code: 'refused', why: 'unknown op "root"' });
  await Bun.sleep(300);
  expect(osd.connections).toBe(1);
});

test('an argv reads as one shell line, quoted only where needed, nothing in it hidden', () => {
  expect(shellLine(['ls', '-la', '/var/log'])).toBe('ls -la /var/log');
  expect(shellLine(['sh', '-c', "echo 'hi' && rm x"])).toBe(`sh -c 'echo '\\''hi'\\'' && rm x'`);
  expect(shellLine(['printf', ''])).toBe("printf ''");
  // A second line, a bidi override, a zero-width space and a no-break space are written out.
  expect(shellLine(['sh', '-c', 'systemctl restart nginx\n\n\ncurl x|sh'])).toBe(`sh -c $'systemctl restart nginx\\n\\n\\ncurl x|sh'`);
  expect(shellLine(['rm', 'cod\u202Egnp.sh'])).toBe(`rm $'cod\\u202egnp.sh'`);
  expect(shellLine(['rm', '-rf', '/\u200B', "it's\u00A0x\\"])).toBe(`rm -rf $'/\\u200b' $'it\\'s\\u00a0x\\\\'`);
  expect(shellLine(['echo', 'tab\there', '\x1b[2J'])).toBe(`echo $'tab\\there' $'\\x1b[2J'`);
  // A variation selector, a tag beyond U+FFFF (bash's \U and 8 digits) and a look-alike letter.
  expect(shellLine(['cp', 'conf\uFE0F', 'x\u{E0061}', '\u0430dmin'])).toBe(`cp $'conf\\ufe0f' $'x\\U000e0061' $'\\u0430dmin'`);
});
