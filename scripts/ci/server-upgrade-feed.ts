/**
 * GitHub, for a server under check: the feed, the release and the archives of a version, signed with a key of this file.
 *
 *     bun scripts/ci/server-upgrade-feed.ts key <file>...
 *
 * puts that key where these files have the one of the releases: the sources before a build, or a published program. It
 * is as long, so a program stays what it is. Only a program that was given it takes what is signed here.
 */
import { createHash, createPrivateKey, createPublicKey, sign } from 'node:crypto';
import { appendFileSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import shell from '../../apps/shell/src-tauri/tauri.conf.json';
import { rustJournal } from './core-kind.ts';
import { targetOf } from './updater-manifest.ts';

/** Known to all: it signs for nobody. */
const seed = createHash('sha256').update('a server under check').digest();
const secret = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8' });
const raw = createPublicKey(secret).export({ format: 'der', type: 'spki' }).subarray(-32);
const name = createHash('sha256').update(raw).digest().subarray(0, 8);
const PUBLIC = Buffer.from(`untrusted comment: minisign public key: ${name.toString('hex').toUpperCase()}\n${Buffer.concat([Buffer.from('Ed'), name, raw]).toString('base64')}\n`).toString('base64');

function signature(bytes: Uint8Array, file: string): string {
  const signed = sign(null, createHash('blake2b512').update(bytes).digest(), secret), comment = `timestamp:0\tfile:${file}`;
  const packet = Buffer.concat([Buffer.from('ED'), name, signed]).toString('base64');
  const seal = sign(null, Buffer.concat([signed, Buffer.from(comment)]), secret).toString('base64');
  return Buffer.from(`untrusted comment: signature\n${packet}\ntrusted comment: ${comment}\n${seal}\n`).toString('base64');
}

/** How many times the key of the releases was in `file`, and is this one now. */
export function rekey(file: string): number {
  const bytes = readFileSync(file), from = Buffer.from(shell.plugins.updater.pubkey), to = Buffer.from(PUBLIC);
  if (from.length !== to.length) throw new Error('The two keys are not of one length');
  let count = 0;
  for (let at = bytes.indexOf(from); at >= 0; at = bytes.indexOf(from, at)) { to.copy(bytes, at); count += 1; }
  if (count > 0) writeFileSync(file, bytes);
  return count;
}

const DOWNLOADS = 'https://github.com/mtsu-dev/boite/releases/download';
/** What the other channel has: an old one, that nothing of these versions goes back to. */
const RELEASE = 'v2.1.1';
export const HOSTS = ['raw.githubusercontent.com', 'api.github.com', 'github.com'];

/** The release that a folder offers. `spoils` is what goes wrong with an archive on its way. */
export interface Offer { files: string[]; journal: number; spoils?: 'signature' | 'short' | 'slow' }

/** From now on `folder` offers this, and what was asked before is forgotten. */
export function offer(folder: string, files: string[], spoils?: Offer['spoils'], journal = rustJournal()): void {
  writeFileSync(join(folder, 'offer.json'), JSON.stringify({ files, journal, spoils } satisfies Offer));
  writeFileSync(join(folder, 'asked'), '');
}

/** What GitHub answers while the release of that folder is the newest of the channel. */
export function answer(folder: string, request: Request): Response {
  const { host, pathname, searchParams } = new URL(request.url), wanted = basename(pathname);
  const { files, journal, spoils } = JSON.parse(readFileSync(join(folder, 'offer.json'), 'utf8')) as Offer;
  const version = /^boite-server_(.+)_\w+\.zip$/.exec(basename(files[0] ?? ''))?.[1], tag = `v${version}`;
  appendFileSync(join(folder, 'asked'), `${request.method} ${host}${pathname}\n`);
  const release = { tag_name: tag, draft: false, published_at: new Date().toISOString(), assets: [...files.map(file => basename(file)), 'latest.json'].map(name => ({ name })) };
  if (/\/desktop-feed-\w+\/latest\.json$/.test(pathname)) return Response.json({ tag: pathname.includes('feed-nightly') ? tag : RELEASE });
  if (pathname.endsWith(`/${RELEASE}/latest.json`)) return Response.json({ version: RELEASE.slice(1), journal_schema: 1, platforms: {} });
  if (pathname.endsWith(`/releases/tags/${RELEASE}`)) return Response.json({ ...release, tag_name: RELEASE, assets: [{ name: 'latest.json' }] });
  if (pathname.endsWith(`/releases/tags/${tag}`)) return Response.json(release);
  if (pathname.endsWith('/releases')) return Response.json(Number(searchParams.get('page') ?? 1) === 1 ? [release] : []);
  if (pathname.endsWith(`/${tag}/latest.json`)) {
    const platforms = Object.fromEntries(files.map(file => {
      const bytes = readFileSync(file), name = basename(file);
      return [targetOf(name)!, { url: `${DOWNLOADS}/${tag}/${name}`, signature: signature(spoils === 'signature' ? bytes.subarray(1) : bytes, name) }];
    }));
    return Response.json({ version, pub_date: release.published_at, journal_schema: journal, server_channel: true, platforms });
  }
  const file = files.find(file => basename(file) === wanted);
  if (!file || !pathname.includes(`/${tag}/`)) return new Response('Not found', { status: 404 });
  const bytes = readFileSync(file);
  if (spoils === 'slow') return new Response(request.method === 'HEAD' ? null : slowly(bytes), { headers: { 'content-length': String(bytes.length) } });
  return new Response(spoils === 'short' ? bytes.subarray(0, bytes.length - 1000) : bytes);
}

/** A megabyte a second. */
function slowly(bytes: Uint8Array): ReadableStream<Uint8Array> {
  let at = 0;
  return new ReadableStream({
    async pull(stream) {
      await Bun.sleep(100);
      stream.enqueue(bytes.subarray(at, at += 100_000));
      if (at >= bytes.length) stream.close();
    },
  });
}

/** The account whose program has this port of the machine at its end of a connection. */
function accountOf(port: number): number | undefined {
  const at = `:${port.toString(16).toUpperCase().padStart(4, '0')}`;
  const rows = ['/proc/net/tcp', '/proc/net/tcp6'].flatMap(file => readFileSync(file, 'utf8').split('\n').slice(1)).map(row => row.trim().split(/\s+/));
  const row = rows.find(([, local, remote]) => local?.endsWith(at) && remote?.endsWith(':01BB'));
  return row && Number(row[7]);
}

/**
 * Serves at the names of GitHub, with a certificate of an authority of its own that is written to `folder`. Each account
 * of this machine has the offers of the folder that `offersOf` names, so that servers are told different things at once.
 * At one address only, since a runner has programs of its own at others.
 */
export async function serve(offersOf: (account: number | undefined) => string, folder: string, hostname = '127.0.0.1'): Promise<{ authority: string; stop: () => void }> {
  const at = (file: string): string => join(folder, file);
  writeFileSync(at('names'), `subjectAltName=${HOSTS.map(host => `DNS:${host}`).join(',')}`);
  for (const args of [
    ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=A server under check', '-keyout', at('ca.key'), '-out', at('ca.crt')],
    ['req', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=github.com', '-keyout', at('tls.key'), '-out', at('tls.csr')],
    ['x509', '-req', '-days', '2', '-in', at('tls.csr'), '-CA', at('ca.crt'), '-CAkey', at('ca.key'), '-CAcreateserial', '-extfile', at('names'), '-out', at('tls.crt')],
  ]) {
    const made = Bun.spawnSync(['openssl', ...args]);
    if (made.exitCode !== 0) throw new Error(`openssl ${args[0]}: ${made.stderr.toString()}`);
  }
  const running = Bun.serve({
    port: 443, hostname, idleTimeout: 120, tls: { key: Bun.file(at('tls.key')), cert: Bun.file(at('tls.crt')) },
    fetch: (request, self) => answer(offersOf(accountOf(self.requestIP(request)?.port ?? 0)), request),
  });
  return { authority: at('ca.crt'), stop: () => void running.stop(true) };
}

if (import.meta.main) {
  const [what, ...files] = process.argv.slice(2);
  if (what !== 'key' || files.length === 0) throw new Error('usage: server-upgrade-feed.ts key <file>...');
  for (const file of files) {
    const count = rekey(file);
    if (count === 0) throw new Error(`${file} does not have the key of the releases`);
    console.log(`${file}: the key of the check, ${count} times`);
  }
}
