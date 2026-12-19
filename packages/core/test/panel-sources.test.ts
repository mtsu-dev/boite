import { afterEach, beforeEach, expect, spyOn, test } from 'bun:test';
import dns from 'node:dns/promises';
import { EventEmitter } from 'node:events';
import { linkSync, mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import type { ClientRequest, IncomingMessage } from 'node:http';
import https, { type RequestOptions } from 'node:https';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { PassThrough } from 'node:stream';
import type { DetailedPeerCertificate } from 'node:tls';
import { RpcErrorCode, type PanelSourceSpec } from '@boite/contracts';
import type { Core } from '../src/core.ts';
import { checkPanelSource, readPanelSource } from '../src/panel-sources.ts';
import { rejection } from './settle.ts';

const limit = 128 * 1024;
const remote = { kind: 'https', url: 'https://data.invalid:8443/current' } as const;
let root: string;
let blocked: boolean;
const core = {
  threads: { require(id: string) {
    if (id !== 'owner') throw new Error('private thread details');
    return { status: 'running', archived: false, runningSince: 12, updatedAt: 13,
      projectId: 'project', title: 'private', cwd: tmpdir(), accountId: 'private' };
  } },
  projects: { require(id: string) {
    if (id !== 'project') throw new Error('wrong project');
    return { path: root };
  } },
  policy: { remotePreviewResourcesOff: () => blocked },
  secrets: { maskAll: (text: string) => text.replaceAll('known-value', 'hidden') },
} as unknown as Core;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), 'panel-sources-'));
  blocked = false;
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

const read = (spec: PanelSourceSpec, signal = new AbortController().signal) => readPanelSource(core, 'owner', spec, signal);
const file = (path: string) => read({ kind: 'file', path });
async function unavailable(promise: Promise<unknown>) {
  const { reason } = await rejection(promise);
  expect(reason).toMatchObject({ code: RpcErrorCode.Refused, message: 'Panel source unavailable', data: undefined });
}

test('only the fields the owner can approve survive normalization', () => {
  expect(checkPanelSource({ kind: 'thread', threadId: 'other' })).toEqual({ kind: 'thread' });
  expect(checkPanelSource({ kind: 'https', url: 'HTTPS://EXAMPLE.ORG:443', headers: { Cookie: 'private' } }))
    .toEqual({ kind: 'https', url: 'https://example.org/' });
  expect(checkPanelSource({ kind: 'file', path: 'report/été 1.txt' })).toEqual({ kind: 'file', path: 'report/été 1.txt' });
  for (const bad of [null, [], {}, 'thread', { kind: 'shell' }, { kind: 'file' }, { kind: 'https', url: 3 }]) {
    expect(() => checkPanelSource(bad)).toThrow('spec.');
  }
});

test('rejects unsafe path components even on a different platform', () => {
  for (const path of ['', '/x', 'a//b', './x', 'a/../x', 'file/', 'C:/x', 'a\\b', 'a\0b', 'x:stream',
    'NUL.txt', 'x./a', 'GIT~1/config', '.git/config', '.boite/state', 'a/.ENV.dev', 'a/.ssh/config',
    'credentials.json', 'keys/id_rsa', 'foo.pfx', 'secret/file', 'auth.json', 'tokens/session', 'prod.env']) {
    expect(() => checkPanelSource({ kind: 'file', path })).toThrow('spec.path');
  }
});

test('rejects credentials, queries, fragments, ambiguous URLs and non-public destinations before DNS', () => {
  for (const url of ['http://example.org', 'https://u:private@example.org', 'https://@example.org',
    'https://example.org/?private', 'https://example.org?', 'https://example.org#', 'https://example.org\\x',
    ...['localhost', 'dev.localhost', 'host.local', 'host.internal', 'localhost.', '0', '127.1', '0x7f000001',
      '0177.0.0.1', '10.0.0.1', '100.127.255.255', '169.254.169.254', '172.31.0.1', '192.168.0.1', '192.0.2.1',
      '198.19.0.1', '224.0.0.1', '255.255.255.255', '[::1]', '[::ffff:127.0.0.1]', '[fc00::3]', '[fe80::1]',
      '[64:ff9b::a00:1]', '[2002:7f00:1::]', '[2001:db8::1]'].map(host => 'https://' + host)]) {
    expect(() => checkPanelSource({ kind: 'https', url })).toThrow('spec.url');
  }
});

test('thread exposes only owner status and times and respects cancellation', async () => {
  expect(await read({ kind: 'thread' })).toEqual({ status: 'running', archived: false, runningSince: 12, updatedAt: 13 });
  await unavailable(read({ kind: 'thread' }, AbortSignal.abort('private reason')));
  await unavailable(readPanelSource(core, 'missing', { kind: 'thread' }, new AbortController().signal));
});

test('reads strictly bounded UTF-8 and JSON from the project, never the thread working directory', async () => {
  mkdirSync(join(root, 'reports'));
  writeFileSync(join(root, 'reports', 'now.json'), '\ufeff{"items":[1]}');
  expect(await file('reports/now.json')).toEqual({ items: [1] });
  const text = 'é'.repeat(limit / 2);
  writeFileSync(join(root, 'out.txt'), text);
  expect(await file('out.txt')).toBe(text);
  writeFileSync(join(root, 'out.txt'), text + '!');
  await unavailable(file('out.txt'));
  await unavailable(file('missing.txt'));
  await unavailable(file('reports'));
});

test('refuses links both within and outside the project', async () => {
  mkdirSync(join(root, 'reports'));
  writeFileSync(join(root, 'reports', 'out.txt'), 'public');
  symlinkSync(join(root, 'reports'), join(root, 'alias'), 'junction');
  symlinkSync(tmpdir(), join(root, 'escape'), 'junction');
  await unavailable(file('alias/out.txt'));
  await unavailable(file(`escape/${basename(root)}/reports/out.txt`));
  if (process.platform !== 'win32') {
    symlinkSync('reports/out.txt', join(root, 'linked.txt'));
    await unavailable(file('linked.txt'));
  }
  linkSync(join(root, 'reports', 'out.txt'), join(root, 'hard.txt'));
  await unavailable(file('hard.txt'));
});

test('withholds binary, malformed JSON, known secrets and credential fields without leaking details', async () => {
  for (const text of ['known-value', 'API_KEY=private', 'Bearer private', 'a\0b', Buffer.from([255])]) {
    writeFileSync(join(root, 'out.txt'), text);
    await unavailable(file('out.txt'));
  }
  for (const json of ['{private', '{"user":{"accessToken":"private"}}', '{"pass\\u0077ord":"private"}', '["known\\u002dvalue"]']) {
    writeFileSync(join(root, 'out.json'), json);
    await unavailable(file('out.json'));
  }
});

// Intercept both system calls. No DNS or socket is needed, even for the success case.
function transport() {
  const reply = { status: 200, headers: { 'content-type': 'application/json' } as Record<string, string>,
    chunks: ['{"ok":true}'], addresses: ['8.8.8.8'], beforeAnswer: () => {} };
  const resolver: { lookup: (host: string, options: { all: true }) => Promise<{ address: string; family: number }[]> } = dns;
  const lookup = spyOn(resolver, 'lookup').mockImplementation(async () => {
    await reply.beforeAnswer();
    return reply.addresses.map(address => ({ address, family: address.includes(':') ? 6 : 4 }));
  });
  const calls: RequestOptions[] = [];
  const request = spyOn(https, 'request').mockImplementation((...args: unknown[]) => {
    const [options, callback] = args as [RequestOptions, (response: IncomingMessage) => void];
    calls.push(options);
    const response = Object.assign(new PassThrough(), { statusCode: reply.status, headers: reply.headers });
    return Object.assign(new EventEmitter(), { end() {
      callback(response as unknown as IncomingMessage);
      for (const chunk of reply.chunks) response.write(Buffer.from(chunk));
      response.end();
    } }) as unknown as ClientRequest;
  });
  return { reply, calls, lookup, [Symbol.dispose]() { request.mockRestore(); lookup.mockRestore(); } };
}

test('pins the only connection to a checked IP, preserving Host, SNI and certificate verification', async () => {
  using net = transport();
  net.reply.headers['content-type'] = 'application/problem+json; charset=UTF-8';
  expect(await read(remote)).toEqual({ ok: true });
  expect(net.lookup).toHaveBeenCalledTimes(1);
  expect(net.lookup).toHaveBeenCalledWith('data.invalid', { all: true, verbatim: true });
  expect(net.calls).toHaveLength(1);
  const options = net.calls[0]!;
  expect(options).toMatchObject({ method: 'GET', agent: false, hostname: '8.8.8.8', servername: 'data.invalid',
    rejectUnauthorized: true, port: 8443, path: '/current',
    headers: { Host: 'data.invalid:8443', Accept: 'application/json', 'Accept-Encoding': 'identity' } });
  const verify = options.checkServerIdentity!;
  expect(verify('8.8.8.8', { subjectaltname: 'DNS:data.invalid' } as DetailedPeerCertificate)).toBeUndefined();
  expect(verify('8.8.8.8', { subjectaltname: 'DNS:other.invalid' } as DetailedPeerCertificate)).toBeInstanceOf(Error);
});

test('the total deadline includes a pending lookup, and a late answer cannot start a request', async () => {
  using net = transport();
  const deadline = new AbortController();
  const timer = spyOn(AbortSignal, 'timeout').mockReturnValue(deadline.signal);
  let release!: () => void;
  net.reply.beforeAnswer = () => new Promise<void>(resolve => {
    release = resolve;
    deadline.abort();
  });
  try {
    await unavailable(read(remote));
    expect(timer).toHaveBeenCalledWith(10_000);
    release();
    await net.lookup.mock.results[0]!.value;
    expect(net.calls).toHaveLength(0);
  } finally { timer.mockRestore(); }
});

test('respects policy before DNS and after lookup, and refuses mixed answers and cancellation', async () => {
  using net = transport();
  blocked = true;
  await unavailable(read(remote));
  blocked = false;
  await unavailable(read({ kind: 'https', url: 'https://data.invalid/known-value' }));
  expect(net.lookup).not.toHaveBeenCalled();
  net.reply.addresses = ['2606:4700:4700::1111', '10.0.0.1'];
  await unavailable(read(remote));
  net.reply.addresses = ['8.8.8.8', '::ffff:127.0.0.1'];
  await unavailable(read(remote));
  net.reply.addresses = ['8.8.8.8'];
  net.reply.beforeAnswer = () => { blocked = true; };
  await unavailable(read(remote));
  blocked = false;
  const controller = new AbortController();
  net.reply.beforeAnswer = () => controller.abort('private reason');
  await unavailable(read(remote, controller.signal));
  expect(net.calls).toHaveLength(0);
});

test('withholds redirects, wrong MIME, compressed or invalid data, credentials and oversized streams', async () => {
  using net = transport();
  const { reply } = net;
  reply.status = 302;
  reply.headers.location = 'https://127.0.0.1/';
  await unavailable(read(remote));
  expect(net.calls).toHaveLength(1);
  reply.status = 200;
  reply.headers = { 'content-type': 'text/html' };
  await unavailable(read(remote));
  reply.headers = { 'content-type': 'application/json', 'content-encoding': 'gzip' };
  await unavailable(read(remote));
  reply.headers = { 'content-type': 'application/json', 'content-length': String(limit + 1) };
  await unavailable(read(remote));
  reply.headers = { 'content-type': 'application/json' };
  for (const data of ['private', '{"token":"private"}', '{"value":"known-value"}']) {
    reply.chunks = [data];
    await unavailable(read(remote));
  }
  reply.chunks = ['"', 'x'.repeat(limit - 2), '"'];
  expect(await read(remote)).toHaveLength(limit - 2);
  reply.chunks.push(' ');
  await unavailable(read(remote));
});
