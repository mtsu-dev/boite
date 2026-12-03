import { afterEach, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { PROTOCOL_VERSION, type ThreadId } from '../../packages/contracts/src/index.ts';
import { connect, type CoreClient } from '../../packages/core/src/client.ts';
import { coreRecords, rethrowWithReport, runTerminalStep, terminalCommand, terminalFacts, terminalReport } from './desktop-smoke-terminal.ts';

const project = "/tmp/Projet d'équipe été";

describe('desktop smoke terminal', () => {
  for (const platform of ['darwin', 'linux', 'win32'] as const) {
    test(`on ${platform}, the echo of the typed line alone does not count as the command having run`, () => {
      // A shell that never read its input still shows what was typed: the PTY echoes it.
      expect(terminalFacts(terminalCommand(platform), project, false).markerRan).toBe(false);
    });
  }

  test('the output of the command itself counts', () => {
    const echo = terminalCommand('darwin');
    const output = `${echo}\r\nboite-terminal-ok\r\n${project}\r\n`;
    expect(terminalFacts(output, project, true)).toEqual({ markerRan: true, cwdShown: true, exited: true, outputChars: output.length });
  });

  test('a failure reports facts and keeper milestones, never paths or output', () => {
    const logs = mkdtempSync(join(tmpdir(), 'boite-smoke-terminal-'));
    try {
      writeFileSync(join(logs, 'keeper.log'), [
        '2026-12-03T00:00:00.000Z keeper pid 7 listening on /tmp/secret-dir/keeper.sock (protocol 3)',
        '2026-12-03T00:00:01.000Z core pid 6 (2.0.0) attached, 0 processes held',
        '2026-12-03T00:00:02.000Z started k7-1 pid 8 on pipes: /usr/bin/boite',
        '2026-12-03T00:00:03.000Z started k7-2 pid 9: /bin/sh',
        '',
      ].join('\n'));
      writeFileSync(join(logs, 'core.0.ndjson'), [
        JSON.stringify({ source: 'terminals', event: 'terminal.opened', message: 'Terminal terminal:thr_1 kept with sh', data: { kept: true } }),
        JSON.stringify({ source: 'keeper', event: 'keeper.agent-direct', message: 'The keeper is not reachable: /secret/agent' }),
        'not json',
        '',
      ].join('\n'));
      const report = terminalReport(terminalFacts('sh-3.2$ ', project, false), logs);
      expect(report).toBe([
        'terminal: marker ran no, working directory shown no, terminal.exited received no, 8 characters of output',
        'keeper.log: listening 1, cores attached 1, cores detached 0, shells started 1, pipes started 1, stopping 0, another keeper 0, socket errors 0',
        'core log (files): terminal.opened kept 1, terminal.opened direct 0, terminal.exited 0, keeper.terminal-direct 0, keeper.agent-direct 1',
      ].join('\n'));
      expect(report).not.toContain('/tmp');
    } finally {
      rmSync(logs, { recursive: true, force: true });
    }
  });

  test('a run without logs says so', () => {
    expect(terminalReport(terminalFacts('', project, false), join(tmpdir(), 'boite-smoke-no-such-dir')).split('\n').slice(1)).toEqual([
      'keeper.log: absent',
      'core log (files): absent',
    ]);
  });

  test('logs that cannot be read say so without their path', () => {
    const logs = mkdtempSync(join(tmpdir(), 'boite-smoke-terminal-'));
    try {
      // A directory under a log's name: reading it fails with a message that names the path.
      mkdirSync(join(logs, 'keeper.log'));
      mkdirSync(join(logs, 'core.0.ndjson'));
      const report = terminalReport(terminalFacts('', project, false), logs);
      expect(report.split('\n').slice(1)).toEqual(['keeper.log: unreadable', 'core log (files): unreadable']);
      expect(report).not.toContain(logs);
    } finally {
      rmSync(logs, { recursive: true, force: true });
    }
  });

  test('only record objects count, and a shell counts as direct only when the log says it was not kept', () => {
    const logs = mkdtempSync(join(tmpdir(), 'boite-smoke-terminal-'));
    try {
      writeFileSync(join(logs, 'core.0.ndjson'), [
        'null', '5', '"terminal.opened"', '[{"event":"terminal.opened"}]',
        JSON.stringify({ event: 'terminal.opened', data: null }),
        JSON.stringify({ event: 'terminal.opened' }),
        JSON.stringify({ event: 'terminal.opened', data: { kept: false } }),
        JSON.stringify({ event: 'terminal.exited', data: { exitCode: 0 } }),
      ].join('\n'));
      expect(terminalReport(terminalFacts('', project, false), logs).split('\n')[2])
        .toBe('core log (files): terminal.opened kept 0, terminal.opened direct 1, terminal.exited 1, keeper.terminal-direct 0, keeper.agent-direct 0');
    } finally {
      rmSync(logs, { recursive: true, force: true });
    }
  });

  test("the core's own records, unwritten ones included, replace its files when core.logs answers", () => {
    const records = [null, { event: 'terminal.opened', data: { kept: true } }, { event: 'keeper.terminal-direct' }];
    expect(terminalReport(terminalFacts('', project, false), join(tmpdir(), 'boite-smoke-no-such-dir'), records).split('\n')[2])
      .toBe('core log (rpc): terminal.opened kept 1, terminal.opened direct 0, terminal.exited 0, keeper.terminal-direct 1, keeper.agent-direct 0');
  });

  test('core.logs falls back to the files when it fails, hangs or answers something else', async () => {
    expect(await coreRecords(() => Promise.reject(new Error('the client is closed')), 1000)).toBeNull();
    const started = performance.now();
    expect(await coreRecords(() => new Promise(() => undefined), 50)).toBeNull();
    expect(performance.now() - started).toBeLessThan(1000);
    expect(await coreRecords(() => Promise.resolve({ records: [] }), 1000)).toBeNull();
    expect(await coreRecords(() => Promise.resolve([{ event: 'terminal.exited' }]), 1000)).toEqual([{ event: 'terminal.exited' }]);
  });

  test('the terminal error is the one thrown, even when its report fails', async () => {
    const printed: string[] = [];
    const original = new Error('timed out waiting for terminal.exited');
    const thrown = await rethrowWithReport(original, () => Promise.reject(new Error('report broke')), text => printed.push(text)).catch((error: unknown) => error);
    expect(thrown).toBe(original);
    expect(printed).toEqual(['terminal report: unavailable']);
    const reported = await rethrowWithReport(original, () => Promise.resolve('terminal: marker ran no'), text => printed.push(text)).catch((error: unknown) => error);
    expect(reported).toBe(original);
    expect(printed.at(-1)).toBe('terminal: marker ran no');
  });
});

type Frame = { id: number; method: string; params: { id?: string } };
type Answer = { result: unknown } | { error: { code: number; message: string } } | 'close 1011';
type After = 'exit' | 'silent' | 'drop';

/**
 * A core on a real socket for the terminal step: `answer` decides each call
 * after hello. After a write that succeeds, `then` sends the output and
 * terminal.exited, sends nothing, or drops the socket with 1011. It lists the
 * methods it was called with.
 */
function fakeCore(answer: (frame: Frame) => Answer, then: After) {
  const calls: string[] = [];
  const server = Bun.serve({
    port: 0,
    fetch: (request, bun) => (bun.upgrade(request) ? undefined : new Response('no', { status: 400 })),
    websocket: {
      message(socket, raw) {
        const frame = JSON.parse(String(raw)) as Frame;
        if (frame.method === 'hello') {
          socket.send(JSON.stringify({ jsonrpc: '2.0', id: frame.id, result: { core: { protocolVersion: PROTOCOL_VERSION }, principal: { kind: 'owner' } } }));
          return;
        }
        calls.push(frame.method);
        const reply = answer(frame);
        if (reply === 'close 1011') { socket.close(1011, 'internal error'); return; }
        socket.send(JSON.stringify({ jsonrpc: '2.0', id: frame.id, ...reply }));
        if (frame.method !== 'terminals.write' || !('result' in reply)) return;
        if (then === 'drop') setTimeout(() => socket.close(1011, 'internal error'), 20);
        if (then === 'exit') {
          socket.send(JSON.stringify({ jsonrpc: '2.0', method: 'terminal.output', params: { id: frame.params.id, data: `boite-terminal-ok\r\n${project}\r\n` } }));
          socket.send(JSON.stringify({ jsonrpc: '2.0', method: 'terminal.exited', params: { id: frame.params.id, exitCode: 0 } }));
        }
      },
    },
  });
  return { url: `ws://127.0.0.1:${server.port}/rpc`, calls, stop: () => server.stop(true) };
}

const opened = { result: { id: 'terminal:thr_1', cwd: project } };
const ok = { result: {} };
const refused = (message: string) => ({ error: { code: -32000, message } });
const threadId = 'thr_1' as ThreadId;

describe('desktop smoke terminal step', () => {
  const cleanups: (() => void)[] = [];
  afterEach(() => { for (const cleanup of cleanups.splice(0)) cleanup(); });

  async function step(answer: (frame: Frame) => Answer, then: After = 'exit') {
    const core = fakeCore(answer, then);
    const client = await connect(core.url, 'token');
    cleanups.push(() => { client.close(); core.stop(); });
    let unwatched = 0;
    const counted: CoreClient = { ...client, on: (event, handler) => { const off = client.on(event, handler); return () => { unwatched++; off(); }; } };
    const printed: string[] = [];
    const error = await runTerminalStep(counted, threadId, project, join(tmpdir(), 'boite-smoke-no-such-dir'), text => printed.push(text))
      .then(() => null, (thrown: unknown) => thrown);
    return { error, calls: core.calls, unwatched, printed };
  }

  test('a shell that runs the command in the project passes and closes its terminal', async () => {
    const run = await step(frame => (frame.method === 'terminals.open' ? opened : ok));
    expect(run.error).toBeNull();
    expect(run.calls).toEqual(['terminals.open', 'terminals.write', 'terminals.close']);
    expect(run.unwatched).toBe(1);
  });

  test('a core that drops the socket fails the step with its close, not with the closed client of the cleanup', async () => {
    const run = await step(frame => (frame.method === 'terminals.open' ? opened : frame.method === 'terminals.write' ? ok : refused('unreachable')), 'drop');
    expect(String(run.error)).toContain('the socket closed (1011');
    expect(run.unwatched).toBe(1);
  });

  test('the step error stays when closing the terminal fails too', async () => {
    const run = await step(frame => (frame.method === 'terminals.open' ? { result: { id: 'terminal:thr_1', cwd: '/elsewhere' } } : refused('cannot close')));
    expect(String(run.error)).toContain('The installed terminal opened in the wrong directory');
    expect(run.calls).toEqual(['terminals.open', 'terminals.close']);
    expect(run.unwatched).toBe(1);
  });

  test('a terminal that cannot be closed fails a step that passed', async () => {
    const run = await step(frame => (frame.method === 'terminals.open' ? opened : frame.method === 'terminals.close' ? refused('cannot close') : ok));
    expect(String(run.error)).toContain('cannot close');
    expect(run.calls).toEqual(['terminals.open', 'terminals.write', 'terminals.close']);
  });

  test('a write that fails leaves no exit wait to reject later, and the terminal is still closed', async () => {
    const unhandled: unknown[] = [];
    const listen = (reason: unknown) => { unhandled.push(reason); };
    process.on('unhandledRejection', listen);
    try {
      // The write fails, then the core drops the socket on the close: the exit wait rejects at once.
      const run = await step(frame => (frame.method === 'terminals.open' ? opened : frame.method === 'terminals.write' ? refused('cannot write') : 'close 1011'), 'silent');
      expect(String(run.error)).toContain('cannot write');
      expect(run.calls).toEqual(['terminals.open', 'terminals.write', 'terminals.close']);
      await Bun.sleep(50);
      expect(unhandled).toEqual([]);
    } finally {
      process.off('unhandledRejection', listen);
    }
  });
});
