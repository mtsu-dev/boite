import { constants } from 'node:fs';
import { lstat, open, realpath } from 'node:fs/promises';
import { BlockList, isIP } from 'node:net';
import { basename, dirname, join } from 'node:path';
import { markFeature, type PanelSourceSpec } from '@boite/contracts';
import { maskBody } from './browser/network.ts';
import { policyIdentity, secretPath, secretText } from './contacts/file-policy.ts';
import type { Core } from './core.ts';
import { refused } from './errors.ts';

markFeature('boite-feature:panel-apps');

const LIMIT = 128 * 1024;
const TIMEOUT_MS = 10_000;

// Keep one spelling across platforms. In particular, no hidden components,
// alternate streams, DOS devices, short-name aliases or trailing dots/spaces.
function projectPath(path: unknown): path is string {
  return typeof path === 'string' && path.length <= 2048 && !/[\x00-\x1f\x7f\\:*?"<>|]/.test(path)
    && path.split('/').every(part => part && part === part.trim() && !part.startsWith('.') && !part.endsWith('.')
      && !/~\d|^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i.test(part)
      && !/^(?:auth|tokens?|passwords?|service[-_]?account|private[-_]?key)(?:\.|$)|\.env$/i.test(part))
    && !secretPath(path);
}

// Exclude private and special-use networks, including carrier NAT, metadata
// services, documentation, benchmarks, multicast and IPv6 transition ranges.
const reserved = new BlockList();
for (const [network, bits] of [
  ['0.0.0.0', 8], ['10.0.0.0', 8], ['100.64.0.0', 10], ['127.0.0.0', 8],
  ['168.63.129.16', 32], ['169.254.0.0', 16], ['172.16.0.0', 12], ['192.0.0.0', 24],
  ['192.0.2.0', 24], ['192.88.99.0', 24], ['192.168.0.0', 16], ['198.18.0.0', 15],
  ['198.51.100.0', 24], ['203.0.113.0', 24], ['224.0.0.0', 3],
] as const) reserved.addSubnet(network, bits);
const unicast = new BlockList();
unicast.addSubnet('2000::', 3, 'ipv6');
reserved.addSubnet('2001::', 23, 'ipv6');
reserved.addSubnet('2001:db8::', 32, 'ipv6');
reserved.addSubnet('2002::', 16, 'ipv6');
reserved.addSubnet('3fff::', 20, 'ipv6');

function publicAddress(address: string): boolean {
  if (isIP(address) === 4) return !reserved.check(address);
  return isIP(address) === 6 && !address.includes('%')
    && unicast.check(address, 'ipv6') && !reserved.check(address, 'ipv6');
}

const hostname = (url: URL) => url.hostname.replace(/^\[|\]$/g, '');

function endpoint(raw: unknown): string {
  const invalid = () => refused('spec.url: expected a public HTTPS URL without credentials, query or fragment');
  if (typeof raw !== 'string' || raw.length > 2048 || !/^https:\/\/[^/@]+(?:\/|$)/i.test(raw)
    || /[\s\x00-\x1f\x7f\\?#]/.test(raw)) throw invalid();
  let url: URL;
  try { url = new URL(raw); } catch { throw invalid(); }
  const host = hostname(url);
  if (url.username || url.password || url.port === '0' || url.href.length > 2048) throw invalid();
  if (isIP(host)) {
    if (!publicAddress(host)) throw invalid();
  } else if (!host.includes('.') || host.length > 253 || /\.(?:localhost|local|lan|internal|home\.arpa|onion)$/.test(host)
    || !host.split('.').every(label => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))) throw invalid();
  return url.href;
}

export function checkPanelSource(input: unknown): PanelSourceSpec {
  if (input && typeof input === 'object' && !Array.isArray(input)) {
    const spec = input as Partial<PanelSourceSpec>;
    switch (spec.kind) {
      case 'thread': return { kind: 'thread' };
      case 'https': return { kind: 'https', url: endpoint(spec.url) };
      case 'file':
        if (!projectPath(spec.path)) throw refused('spec.path: expected a relative, non-sensitive project file path');
        return { kind: 'file', path: spec.path };
    }
  }
  throw refused('spec.kind: expected thread, file or https');
}

const unavailable = () => refused('Panel source unavailable');

function checkText(core: Core, text: string): void {
  if (secretText(text.replace(/\s+/g, ' ')) || core.secrets.maskAll(text) !== text
    || /\b(?:bearer\s+\S+|(?:authorization|cookie)\s*[:=])/i.test(text)
    || /\b(?:gh[pousr]_|github_pat_|sk-|xox[baprs]-)[\w-]{16,}/.test(text)) throw unavailable();
}

function decode(core: Core, bytes: Buffer, json: boolean): unknown {
  const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  if (/[\x00-\x08\x0b\x0c\x0e-\x1f]/.test(text)) throw unavailable();
  checkText(core, text);
  const first = text.trimStart()[0];
  if (!json && first !== '[' && first !== '{') return text;
  let value: unknown;
  try { value = JSON.parse(text); } catch {
    if (!json && maskBody(text) === text) return text;
    throw unavailable();
  }
  // Inspect decoded JSON too: escapes can hide a key or a known secret.
  const canonical = JSON.stringify(value);
  if (canonical !== text) checkText(core, canonical);
  if (maskBody(canonical, 'application/json') !== canonical) throw unavailable();
  return json ? value : text;
}

async function projectFile(root: string, path: string, signal: AbortSignal): Promise<Buffer> {
  // Resolve only the parent: the project directory itself must not be a link.
  const base = join(await realpath(dirname(root)), basename(root));
  if (!(await lstat(base)).isDirectory() || secretPath(base)) throw unavailable();
  const parts = path.split('/');
  let directory = base;
  for (const part of parts.slice(0, -1)) {
    signal.throwIfAborted();
    directory = join(directory, part);
    if (!(await lstat(directory)).isDirectory()) throw unavailable();
  }
  const file = join(base, path);
  const before = await lstat(file, { bigint: true });
  if (!before.isFile() || before.nlink !== 1n || before.size > LIMIT || await realpath(file) !== file) throw unavailable();
  const identity = policyIdentity(file, before);
  signal.throwIfAborted();
  const handle = await open(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    // Bind the read to the inspected inode even if a component was swapped.
    const unchanged = async () => policyIdentity(file, await handle.stat({ bigint: true })) === identity;
    if (!await unchanged() || (process.platform === 'linux' && await realpath(`/proc/self/fd/${handle.fd}`) !== file)) throw unavailable();
    const bytes = Buffer.alloc(Number(before.size) + 1);
    let size = 0;
    while (size < bytes.length) {
      signal.throwIfAborted();
      const { bytesRead } = await handle.read(bytes, size, bytes.length - size, size);
      if (!bytesRead) break;
      size += bytesRead;
    }
    if (size !== Number(before.size) || !await unchanged() || await realpath(file) !== file) throw unavailable();
    return bytes.subarray(0, size);
  } finally { await handle.close(); }
}

async function remoteJson(core: Core, url: URL, signal: AbortSignal): Promise<Buffer> {
  if (core.policy.remotePreviewResourcesOff()) throw unavailable();
  checkText(core, decodeURIComponent(url.href));
  const host = hostname(url);
  const { default: dns } = await import('node:dns/promises');
  const { default: https } = await import('node:https');
  const { checkServerIdentity } = await import('node:tls');
  signal.throwIfAborted();
  const answers = isIP(host) ? [{ address: host }] : await dns.lookup(host, { all: true, verbatim: true });
  const address = answers[0]?.address;
  if (!address || !answers.every(answer => publicAddress(answer.address)) || core.policy.remotePreviewResourcesOff()) throw unavailable();
  signal.throwIfAborted();
  // A fresh socket to the checked numeric address. Only TLS and Host use the
  // original name. node:https does not follow redirects or share cookies.
  return new Promise((resolve, reject) => {
    const request = https.request({
      method: 'GET', hostname: address, port: Number(url.port || 443), path: url.pathname, signal,
      agent: false, servername: isIP(host) ? '' : host, rejectUnauthorized: true,
      checkServerIdentity: (_, cert) => checkServerIdentity(host, cert),
      headers: { Host: url.host, Accept: 'application/json', 'Accept-Encoding': 'identity' },
    }, response => {
      const fail = () => { response.destroy(); reject(unavailable()); };
      response.on('error', fail);
      response.on('aborted', fail);
      const headers = response.headers;
      if (response.statusCode !== 200 || Number(headers['content-length']) > LIMIT
        || !/^application\/(?:[\w.+-]+\+)?json\s*(?:;|$)/i.test(headers['content-type'] ?? '')
        || (headers['content-encoding'] ?? 'identity') !== 'identity') return fail();
      const bytes = Buffer.alloc(LIMIT);
      let size = 0;
      response.on('data', (chunk: Buffer) => {
        if (size + chunk.length > LIMIT) return fail();
        size += chunk.copy(bytes, size);
      });
      response.on('end', () => resolve(bytes.subarray(0, size)));
    });
    request.on('error', reject);
    request.end();
  });
}

export async function readPanelSource(core: Core, threadId: string, spec: PanelSourceSpec, signal: AbortSignal): Promise<unknown> {
  const source = checkPanelSource(spec);
  try {
    signal.throwIfAborted();
    const thread = core.threads.require(threadId);
    if (source.kind === 'thread') {
      const { status, archived, runningSince, updatedAt } = thread;
      return { status, archived, runningSince: runningSince ?? null, updatedAt };
    }
    if (source.kind === 'file') {
      checkText(core, source.path);
      const bytes = await projectFile(core.projects.require(thread.projectId).path, source.path, signal);
      signal.throwIfAborted();
      return decode(core, bytes, /\.json$/i.test(source.path));
    }
    // The total budget includes DNS, which does not itself accept a signal.
    const deadline = AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT_MS)]);
    const bytes = await new Promise<Buffer>((resolve, reject) => {
      const abort = () => reject(unavailable());
      deadline.addEventListener('abort', abort, { once: true });
      remoteJson(core, new URL(source.url), deadline).then(resolve, reject)
        .finally(() => deadline.removeEventListener('abort', abort));
    });
    deadline.throwIfAborted();
    if (core.policy.remotePreviewResourcesOff()) throw unavailable();
    return decode(core, bytes, true);
  } catch {
    // Never expose a filesystem path, DNS answer, response text or abort reason.
    throw unavailable();
  }
}
