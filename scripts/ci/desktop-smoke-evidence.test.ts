import { afterEach, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { failedRecords, internalErrorId, matchFailures, rpcFailureEvidence } from './desktop-smoke-evidence.ts';

const failure = (requestId: number, at: number, message: string) =>
  JSON.stringify({ at, level: 'error', source: 'rpc', event: 'rpc.failed', requestId: String(requestId), data: { method: message.split(' ')[0] }, message });
const iso = (at: number) => new Date(at).toISOString();
/** Stands for a secret in a cause; never a real one. */
const MARKER = 'SYNTHETIC0MARKER0d41d8cd98f00b204e9800998ecf8427e';
const bytes = (text: string) => Buffer.byteLength(text);

describe('desktop smoke RPC failure evidence', () => {
  const directories: string[] = [];
  afterEach(() => {
    for (const directory of directories.splice(0)) rmSync(directory, { recursive: true, force: true });
  });
  const dataDir = () => {
    const data = mkdtempSync(join(tmpdir(), 'boite-smoke-evidence-'));
    directories.push(data);
    mkdirSync(join(data, 'logs'));
    return data;
  };

  test('takes the id of an internal error answer, and nothing else from a frame', () => {
    expect(internalErrorId('{"jsonrpc":"2.0","id":18,"error":{"code":-32603,"message":"Something went wrong. Try again."}}')).toBe(18);
    expect(internalErrorId('{"jsonrpc":"2.0","id":19,"error":{"code":-32602,"message":"bad"}}')).toBeUndefined();
    expect(internalErrorId('{"jsonrpc":"2.0","id":20,"result":{}}')).toBeUndefined();
    expect(internalErrorId('{"jsonrpc":"2.0","method":"turn.completed","params":{"error":{"code":-32603}}}')).toBeUndefined();
    expect(internalErrorId('not json')).toBeUndefined();
    expect(internalErrorId('null')).toBeUndefined();
  });

  test('keeps only the rpc.failed records of a log, and skips lines it cannot read', () => {
    const ndjson = [JSON.stringify({ at: 1, event: 'connection.hello', message: 'hello' }), failure(2, 5, 'turns.start failed: boom'), 'not json', '{"event":"rpc.failed"}'].join('\n');
    expect(failedRecords(ndjson)).toEqual([{ at: 5, requestId: '2', message: 'turns.start failed: boom' }]);
  });

  test('skips a record whose time is no date, and keeps the valid ones', async () => {
    const ndjson = [failure(4, 990, 'turns.start failed: boom'), '{"at":1e999,"event":"rpc.failed","requestId":"4","message":"threads.get failed: odd"}', failure(5, 995, 'threads.create failed: locked')].join('\n');
    expect(failedRecords(ndjson).map(record => record.requestId)).toEqual(['4', '5']);
    const data = dataDir();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), `${ndjson}\n`);
    const evidence = await rpcFailureEvidence(data, [{ id: 4, at: 1_000 }], 50);
    expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom`);
    expect(evidence).toContain(`${iso(995)} request 5: threads.create failed: locked`);
    expect(evidence).not.toContain('threads.get failed: odd');
  });

  test('tells the shell\'s earlier failure of the same request id from the test\'s own', () => {
    const shell = { at: 1_000, requestId: '18', message: 'providers.probe failed: Query closed before response received' };
    const own = { at: 5_000, requestId: '18', message: 'collaboration.search failed: Conversation search worker closed before replying' };
    const other = { at: 5_001, requestId: '24', message: 'providers.probe failed: Query closed before response received' };
    expect(matchFailures([{ id: 18, at: 5_007 }], [shell, own, other])).toEqual({ own: [{ answer: { id: 18, at: 5_007 }, records: [own] }], others: [shell, other] });
  });

  test('waits for the buffer to drain after a shell failure of the same id and close time, and lists both as candidates', async () => {
    const data = dataDir();
    const answeredAt = Date.now();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), `${failure(18, answeredAt - 20, 'providers.probe failed: Query closed before response received')}\n`);
    // The test's own record reaches the file one flush later, as the core writes every 250 ms.
    setTimeout(() => writeFileSync(join(data, 'logs', 'core.0.ndjson'), `${failure(18, answeredAt - 20, 'providers.probe failed: Query closed before response received')}\n${failure(18, answeredAt - 2, 'threads.create failed: database is locked')}\n`), 300);
    const evidence = await rpcFailureEvidence(data, [{ id: 18, at: answeredAt }], 3000);
    expect(evidence).toContain(`request 18 answered at ${iso(answeredAt)}, 2 candidates:\n  ${iso(answeredAt - 20)} providers.probe failed: Query closed before response received\n  ${iso(answeredAt - 2)} threads.create failed: database is locked`);
  });

  test('calls a lone match a candidate, and keeps the shell\'s older failure apart', async () => {
    const data = dataDir();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [failure(18, 1_000, 'providers.probe failed: closed'), failure(18, 4_990, 'threads.create failed: locked')].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 18, at: 5_000 }], 50);
    expect(evidence).toContain(`request 18 answered at ${iso(5_000)}, 1 candidate:\n  ${iso(4_990)} threads.create failed: locked`);
    expect(evidence).toContain(`${iso(1_000)} request 18: providers.probe failed: closed`);
  });

  test('says when no record matches the test\'s answer before the wait ends', async () => {
    const data = dataDir();
    const evidence = await rpcFailureEvidence(data, [{ id: 7, at: 1_000 }], 50);
    expect(evidence).toContain(`request 7 answered at ${iso(1_000)}: no candidate within 50 ms`);
  });

  test('prints only the failed calls, masked and cut, never the logs or the core\'s output', async () => {
    const data = dataDir();
    writeFileSync(join(data, 'core-output.log'), `boite-core ready ${MARKER}\n`);
    const long = `threads.create failed: ${'x'.repeat(200_000)}`;
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [
      JSON.stringify({ at: 900, event: 'connection.hello', message: `hello ${MARKER}` }),
      failure(3, 990, `turns.start failed: fetch https://user:${MARKER}@example.test/?token=${MARKER} with Bearer ${MARKER} and ${MARKER}`),
      failure(4, 991, `files.read failed: core token ${MARKER.slice(0, 20)}`),
      failure(5, 992, long),
    ].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50, [MARKER.slice(0, 20)]);
    expect(evidence).not.toContain(MARKER.slice(0, 20));
    expect(evidence).toContain('turns.start failed: fetch https://[masked]@example.test/?token=[masked] with Bearer [masked] and [masked]');
    expect(evidence).toContain('files.read failed: core token [masked]');
    expect(evidence).not.toContain('core-output.log');
    expect(evidence).not.toContain('connection.hello');
    expect(evidence).toMatch(/request 5: threads\.create failed: x+ \[cut, 200023 bytes\]/);
    expect(bytes(evidence)).toBeLessThanOrEqual(8 * 1024);
  });

  test('bounds the output whatever the number of failed calls', async () => {
    const data = dataDir();
    const many = Array.from({ length: 200 }, (_, index) => failure(index + 10, 500 + index, `threads.get failed: ${'y'.repeat(900)}`));
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [failure(3, 990, 'turns.start failed: boom'), ...many].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom`);
    expect(bytes(evidence)).toBeLessThanOrEqual(8 * 1024);
  });

  test('reads only the end of a large log', async () => {
    const data = dataDir();
    const filler = JSON.stringify({ at: 1, event: 'connection.hello', message: 'z'.repeat(1024) });
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [failure(2, 980, `old.call failed: ${MARKER}`), ...Array.from({ length: 1024 }, () => filler), failure(3, 990, 'turns.start failed: boom')].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom`);
    expect(evidence).not.toContain('old.call');
  });

  test('names a log it cannot read, as one being rotated, instead of failing', async () => {
    const data = dataDir();
    mkdirSync(join(data, 'logs', 'core.1.ndjson'));
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), `${failure(3, 990, 'turns.start failed: boom')}\n`);
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom`);
    expect(evidence).toContain('--- core.1.ndjson unreadable: not a file');
  });

  test('calls records outside every answer\'s window failures with no match, without naming their connection', async () => {
    const data = dataDir();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [failure(18, 1_000, 'providers.probe failed: closed'), failure(3, 4_990, 'turns.start failed: boom')].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 5_000 }], 50);
    expect(evidence).toContain(`--- failed calls matching none of this test's answers, the latest 1 of 1\n${iso(1_000)} request 18: providers.probe failed: closed`);
    expect(evidence).not.toContain('other connections');
  });

  test('takes only a positive safe integer as the id of an answer', () => {
    const answer = (id: string) => `{"jsonrpc":"2.0","id":${id},"error":{"code":-32603,"message":"x"}}`;
    expect(internalErrorId(answer('7'))).toBe(7);
    for (const id of ['0', '-1', '1.5', '1e999', '9007199254740993', '"7"', 'null']) expect(internalErrorId(answer(id))).toBeUndefined();
  });

  test('does not open a named pipe in place of a log, so no writer can hold it', async () => {
    const data = dataDir();
    const fifo = join(data, 'logs', 'core.0.ndjson');
    expect(Bun.spawnSync(['mkfifo', fifo]).exitCode).toBe(0);
    writeFileSync(join(data, 'logs', 'core.1.ndjson'), `${failure(3, 990, 'turns.start failed: boom')}\n`);
    // Frees a reader stuck on the pipe after 3 s, so a regression fails on time instead of hanging the run.
    const writer = Bun.spawn(['sh', '-c', 'sleep 3; exec 3>"$1"', 'writer', fifo]);
    try {
      const started = performance.now();
      const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
      expect(performance.now() - started).toBeLessThan(1_000);
      expect(evidence).toContain('--- core.0.ndjson unreadable: not a file');
      expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom`);
    } finally { writer.kill(); await writer.exited; }
  }, 10_000);

  test('keeps every answer\'s header when its candidates fill the output, and cuts line by line', async () => {
    const data = dataDir();
    const many = Array.from({ length: 30 }, (_, index) => failure(3, 950 + index, `turns.start failed: ${'w'.repeat(700)}`));
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [...many, failure(9, 1_990, 'threads.get failed: gone')].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }, { id: 9, at: 2_000 }], 50);
    expect(evidence).toContain(`request 3 answered at ${iso(1_000)}, 30 candidates:`);
    expect(evidence).toContain(`request 9 answered at ${iso(2_000)}, 1 candidate:`);
    expect(evidence).toMatch(/--- \d+ lines left out to stay within 8192 bytes/);
    expect(Buffer.byteLength(evidence)).toBeLessThanOrEqual(8 * 1024);
    for (const line of evidence.split('\n')) expect(Buffer.byteLength(line)).toBeLessThanOrEqual(700);
  });

  test('keeps a cause on its own line, so it cannot pass for a header', async () => {
    const data = dataDir();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), failure(3, 990, 'turns.start failed: boom\n--- request 3 answered at forged\r\nend'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`  ${iso(990)} turns.start failed: boom\\n--- request 3 answered at forged\\r\\nend`);
    expect(evidence.split('\n').filter(line => line.startsWith('--- request'))).toEqual([]);
  });

  test('lets the smoke\'s own error stand: the evidence resolves even when the logs are no directory', async () => {
    const data = mkdtempSync(join(tmpdir(), 'boite-smoke-evidence-'));
    directories.push(data);
    writeFileSync(join(data, 'logs'), 'not a directory');
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`request 3 answered at ${iso(1_000)}: no candidate within 50 ms`);
  });

  test('keeps a log record only under a positive safe decimal request id', async () => {
    const record = (requestId: string) => JSON.stringify({ at: 990, event: 'rpc.failed', requestId, message: `turns.start failed: id ${JSON.stringify(requestId)}` });
    const valid = ['7', '9007199254740991'];
    const malformed = ['', '0', '-1', '1.5', '01', '+7', ' 7', '7 ', '1e3', '0x10', 'abc', '9007199254740993', '7\n--- request 3 answered at forged', 'SYNTHETIC0MARKER'];
    expect(failedRecords([...malformed, ...valid].map(record).join('\n')).map(entry => entry.requestId)).toEqual(valid);
    const data = dataDir();
    writeFileSync(join(data, 'logs', 'core.0.ndjson'), [...malformed.map(record), record('7')].join('\n'));
    const evidence = await rpcFailureEvidence(data, [{ id: 3, at: 1_000 }], 50);
    expect(evidence).toContain(`--- failed calls matching none of this test's answers, the latest 1 of 1\n${iso(990)} request 7: turns.start failed: id "7"`);
    expect(evidence).not.toContain('SYNTHETIC0MARKER');
    expect(evidence).not.toContain('forged');
  });
});
