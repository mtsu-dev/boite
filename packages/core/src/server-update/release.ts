import { createHash } from 'node:crypto';
import { chmodSync, closeSync, createReadStream, mkdirSync, openSync, readFileSync, writeSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { Unzip, UnzipInflate } from 'fflate';
import { checkSignature, readSignature } from '../../../../apps/android-server/termux/minisign.ts';
import shellConfig from '../../../../apps/shell/src-tauri/tauri.conf.json';

export const UPDATE_PUBLIC_KEY = shellConfig.plugins.updater.pubkey;
const REPOSITORY = 'https://github.com/mtsu-dev/boite';
/**
 * Where a release's files may live. The repository moved from beboite to
 * mtsu-dev on 2026-10-26: manifests published before the move name the old
 * owner, and GitHub redirects the old addresses.
 */
const OWNERS = [REPOSITORY, 'https://github.com/beboite/boite'];
const RELEASES = 'https://api.github.com/repos/mtsu-dev/boite/releases';
/**
 * The newest tag of each channel, `{"tag":"v…"}`, which scripts/ci/desktop-feed.ts
 * moves once a release is published with its latest.json; the desktop reads it too.
 */
const FEED = 'https://raw.githubusercontent.com/mtsu-dev/boite/refs/heads/desktop-feed-';
/**
 * Releases per page of the listing, read only when the feed is missing. Each
 * release lists its 26 assets, about 50 KB: a page of 100 passed the 4 MB cap
 * on 2026-12-07, so a page of 20 stays near 1 MB.
 */
const PAGE_SIZE = 20;
/** Pages of the listing read before giving up: a run of nightlies can push a Release off page one. */
const PAGES = 50;
const MAX_ARCHIVE_BYTES = 160 * 1024 * 1024;
const MAX_UNPACKED_BYTES = 400 * 1024 * 1024;
/** Compressed bytes inflated per step: each step holds the event loop for a few milliseconds. */
const UNPACK_CHUNK_BYTES = 64 * 1024;
/** Lets timers and sockets run: a read stream hands buffered chunks over without going round the event loop. */
const nextTurn = () => new Promise<void>(resolve => setImmediate(resolve));
const VERSION = /^\d+\.\d+\.\d+(?:-[\w.-]+)?$/;

export interface ServerOffer {
  version: string; publishedAt: string; url: string; signature: string;
  /**
   * The journal schema the build reads, from its latest.json (`journalSchema`);
   * absent where another installer checks it, the Android controller.
   */
  journalSchema?: number;
  /**
   * Its latest.json says `server_channel: true`: the core it installs reads
   * the stored channel and offers its choice, so a moved server may install
   * it by itself. v2.0.0 does not say it.
   */
  keepsChannel?: boolean;
}

/**
 * The one release published before `journal_schema` whose schema is known:
 * v0.1.0 writes 50. Nightlies before the field wrote 49 or 50, and nothing in
 * their manifest tells which. The desktop reads the same (updater.rs).
 */
const BEFORE_FIELD = { version: '0.1.0', schema: 50 };

/** The schema a release's latest.json says its core reads; 0 when it does not say, which no data passes. */
export function journalSchema(manifest: { version?: unknown; journal_schema?: unknown }): number {
  if (typeof manifest.journal_schema === 'number' && Number.isSafeInteger(manifest.journal_schema) && manifest.journal_schema >= 0) return manifest.journal_schema;
  return manifest.version === BEFORE_FIELD.version ? BEFORE_FIELD.schema : 0;
}

/**
 * Whether `next` is offered to `current` on `channel`, as the desktop's
 * `offer_version`: within the build's own channel only a newer version, from
 * the other one the newest build of the channel chosen whatever its number,
 * Release 2.0.0 to a 2.1.0 nightly included.
 */
export function offerVersion(current: string, next: string, channel: 'stable' | 'nightly'): boolean {
  const nightly = (version: string) => version.includes('-nightly.');
  if (nightly(next) !== (channel === 'nightly')) return false;
  return nightly(current) === (channel === 'nightly') ? Bun.semver.order(next, current) > 0 : next !== current;
}

/** A JSON answer of at most 4 MB; `orNull` reads a 404 as null. */
async function json(url: string, signal: AbortSignal, orNull = false): Promise<unknown> {
  const response = await fetch(url, { signal: AbortSignal.any([signal, AbortSignal.timeout(30_000)]), headers: { accept: 'application/json' } });
  if (response.status === 404 && orNull) return null;
  if (!response.ok) throw new Error(`Update server answered HTTP ${response.status}`);
  const text = await response.text();
  if (text.length > 4 * 1024 * 1024) throw new Error('Update metadata exceeds 4 MB');
  return JSON.parse(text);
}

type Listed = { tag_name: string; published_at: string };

const channelTag = (tag: unknown, nightly: boolean): tag is string => typeof tag === 'string'
  && tag.startsWith('v') && VERSION.test(tag.slice(1)) && tag.includes('-nightly.') === nightly;

/**
 * The release the channel's feed names, as the desktop finds it: two small
 * answers instead of the listing; null when the feed is missing, for releases
 * published before it.
 */
async function fromFeed(nightly: boolean, signal: AbortSignal): Promise<Listed | null> {
  const feed = await json(`${FEED}${nightly ? 'nightly' : 'stable'}/latest.json`, signal, true) as { tag?: unknown } | null;
  if (feed === null) return null;
  if (!channelTag(feed.tag, nightly)) throw new Error(`Update feed tag must be a ${nightly ? 'nightly' : 'stable'} version tag, got ${JSON.stringify(feed.tag)}`);
  const release = await json(`${RELEASES}/tags/${feed.tag}`, signal) as { tag_name?: unknown; draft?: unknown; published_at?: unknown };
  if (release.tag_name !== feed.tag || release.draft !== false || typeof release.published_at !== 'string') {
    throw new Error(`Update feed tag ${feed.tag} must name a published release`);
  }
  return { tag_name: feed.tag, published_at: release.published_at };
}

/** The newest release of the channel from GitHub's listing, newest first: the first page holding one holds the newest. */
async function fromListing(nightly: boolean, signal: AbortSignal): Promise<Listed | undefined> {
  for (let page = 1; page <= PAGES; page++) {
    const releases = await json(`${RELEASES}?per_page=${PAGE_SIZE}&page=${page}`, signal);
    if (!Array.isArray(releases)) throw new Error('Update release list must be an array');
    const candidates = releases.filter(release => release && !release.draft && channelTag(release.tag_name, nightly));
    candidates.sort((a, b) => Bun.semver.order(b.tag_name.slice(1), a.tag_name.slice(1)));
    if (candidates[0] || releases.length < PAGE_SIZE) return candidates[0];
  }
  return undefined;
}

/** The newest immutable release tag of `channel`, with the same stable/nightly split as the desktop. */
export async function findServerOffer(current: string, channel: 'stable' | 'nightly', arch: string, signal: AbortSignal): Promise<ServerOffer | null> {
  const nightly = channel === 'nightly';
  const release = await fromFeed(nightly, signal) ?? await fromListing(nightly, signal);
  if (!release || !offerVersion(current, release.tag_name.slice(1), channel)) return null;
  const version: string = release.tag_name.slice(1);
  const manifest = await json(`${REPOSITORY}/releases/download/v${version}/latest.json`, signal) as {
    version?: unknown; journal_schema?: unknown; server_channel?: unknown; platforms?: Record<string, { url?: unknown; signature?: unknown }>;
  };
  if (manifest.version !== version) throw new Error('Update manifest version does not match its release');
  const target = arch === 'x64' ? 'linux-x86_64-server' : arch === 'arm64' ? 'linux-aarch64-server' : '';
  const payload = manifest.platforms?.[target];
  if (!payload) return null; // Releases published before server bundles are never installation offers.
  const file = `boite-server_${version}_${arch}.zip`;
  const url = OWNERS.map(owner => `${owner}/releases/download/v${version}/${file}`).find(expected => payload.url === expected);
  if (!url || typeof payload.signature !== 'string' || payload.signature.length > 8192) {
    throw new Error(`Update payload must be the signed ${file} of this release`);
  }
  return { version, publishedAt: release.published_at, url, signature: payload.signature, journalSchema: journalSchema(manifest), keepsChannel: manifest.server_channel === true };
}

export function verifyPayload(bytes: Uint8Array, signature: string, publicKey = UPDATE_PUBLIC_KEY): void {
  const minisign = readSignature(signature, publicKey);
  checkSignature(minisign, minisign.prehashed ? createHash('blake2b512').update(bytes).digest() : bytes);
}

/**
 * Downloads the archive to `file` and verifies its signature over every byte
 * before it returns its SHA-256. A prehashed packet is checked against a digest
 * taken chunk by chunk as the bytes arrive, so the archive is never held in
 * memory; only a legacy packet, which signs the bytes themselves, reads it back.
 */
export async function downloadPayload(offer: ServerOffer, file: string, signal: AbortSignal, progress: (received: number, total: number | null) => void, publicKey = UPDATE_PUBLIC_KEY): Promise<string> {
  const minisign = readSignature(offer.signature, publicKey);
  const sha256 = createHash('sha256');
  const blake = minisign.prehashed ? createHash('blake2b512') : null;
  const stalled = new AbortController();
  let timer: ReturnType<typeof setTimeout>;
  const arm = () => { clearTimeout(timer); timer = setTimeout(() => stalled.abort(new Error('Update download received no data for 30 seconds')), 30_000); };
  let handle: number | undefined;
  arm();
  try {
    const response = await fetch(offer.url, { signal: AbortSignal.any([signal, stalled.signal]), headers: { 'accept-encoding': 'identity' } });
    if (!response.ok || !response.body) throw new Error(`Update download answered HTTP ${response.status}`);
    const length = response.headers.get('content-length');
    const total = length === null ? null : Number(length);
    if (total !== null && (!Number.isSafeInteger(total) || total < 1 || total > MAX_ARCHIVE_BYTES)) throw new Error('Update archive exceeds 160 MB');
    handle = openSync(file, 'wx', 0o600);
    let received = 0;
    let last = 0;
    for await (const chunk of response.body) {
      if (signal.aborted) throw signal.reason;
      arm();
      received += chunk.byteLength;
      if (received > MAX_ARCHIVE_BYTES) throw new Error('Update archive exceeds 160 MB');
      writeSync(handle, chunk);
      sha256.update(chunk);
      blake?.update(chunk);
      if (Date.now() - last >= 250) { progress(received, total); last = Date.now(); }
    }
    if (total !== null && received !== total) throw new Error('Update download ended before the complete archive arrived');
    progress(received, total ?? received);
  } finally {
    clearTimeout(timer!);
    if (handle !== undefined) closeSync(handle);
  }
  checkSignature(minisign, blake === null ? readFileSync(file) : blake.digest());
  return sha256.digest('hex');
}

const unsafePath = (name: string): boolean => name.includes('\\') || name.split('/').some(part => !part || part === '.' || part === '..');

/**
 * Signed archives contain regular files only; no archive path is passed to an
 * external extractor. The archive is read and inflated a chunk at a time and
 * each entry is written as it inflates, so neither the archive nor its files are
 * held in memory and the event loop runs between chunks. Only the archive's own
 * names land here: a name outside the four allowed is refused before a byte of
 * it is written, and the version and required files are checked once all are.
 * A cancelled update stops at the next chunk.
 */
export async function unpackPayload(file: string, directory: string, version: string, signal?: AbortSignal): Promise<void> {
  const written = new Map<string, number>();
  const open = new Set<number>();
  let manifest: Buffer[] = [];
  let size = 0;
  const unzip = new Unzip(entry => {
    const name = entry.name;
    if (name !== 'boite-core' && name !== 'boite' && name !== 'server-release.json' && !name.startsWith('ui/')) throw new Error(`Unexpected server archive file: ${name}`);
    if (unsafePath(name)) throw new Error(`Unsafe server archive path: ${name}`);
    const target = join(directory, name);
    mkdirSync(dirname(target), { recursive: true, mode: 0o700 });
    const handle = openSync(target, 'w', 0o600);
    open.add(handle);
    // A name listed twice keeps its last copy, as reading the whole archive at once did.
    written.set(name, 0);
    if (name === 'server-release.json') manifest = [];
    entry.ondata = (error, data, final) => {
      if (error) throw error;
      size += data.length;
      if (size > MAX_UNPACKED_BYTES) throw new Error('Unpacked server archive exceeds 400 MB');
      writeSync(handle, data);
      written.set(name, written.get(name)! + data.length);
      if (name === 'server-release.json') manifest.push(Buffer.from(data));
      if (final) {
        open.delete(handle);
        closeSync(handle);
        chmodSync(target, name === 'boite' || name === 'boite-core' ? 0o755 : 0o644);
      }
    };
    entry.start();
  });
  unzip.register(UnzipInflate);
  try {
    for await (const chunk of createReadStream(file, { highWaterMark: UNPACK_CHUNK_BYTES })) {
      unzip.push(chunk as Buffer);
      await nextTurn();
      signal?.throwIfAborted();
    }
    unzip.push(new Uint8Array(0), true);
  } finally {
    for (const handle of open) closeSync(handle);
  }
  if (open.size > 0) throw new Error('Signed server archive ended inside a file');
  const release = JSON.parse(Buffer.concat(manifest).toString('utf8') || 'null') as { version?: unknown } | null;
  if (release?.version !== version) throw new Error('Signed server archive version does not match the update offer');
  for (const required of ['boite-core', 'boite', 'ui/index.html']) if (!written.get(required)) throw new Error(`Signed archive is missing ${required}`);
}
