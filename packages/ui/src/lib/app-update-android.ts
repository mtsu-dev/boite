/*
 * The Android app's updater, for the APK installed outside a store. This side
 * reads GitHub's release list and picks the build to offer, then opens its APK
 * in the browser, which downloads it and hands it to Android's installer. The
 * app installs nothing itself: Play Protect refused as harmful the build
 * that held REQUEST_INSTALL_PACKAGES and installed its own updates. `AppUpdates.kt` (`window.BoiteUpdater`)
 * only says which build is installed. docs/internals/android-native.md#updates.
 */
import type { AppUpdateBackend, MovedToRelease, UpdateChannel, UpdateSnapshot } from './app-update.svelte';
import { openExternal } from './links';
import { MOBILE_BUILD, tauriApp } from './shell-platform';

/** What `AppUpdates.kt` serves over the port below: the installed build. */
export interface AndroidUpdater {
  info(): Promise<{ version: string; code: number }>;
}

/**
 * What Android injects as `window.BoiteUpdater`: a message port, only in the
 * app's own page and only in its main frame, never in a framed HTML view.
 */
export interface AndroidUpdaterPort {
  postMessage(message: string): void;
  onmessage: ((event: { data: string }) => void) | null;
}

declare global {
  interface Window {
    BoiteUpdater?: AndroidUpdaterPort;
  }
}

export interface GithubRelease {
  tag_name: string;
  draft: boolean;
  published_at: string | null;
  body?: string | null;
  assets: { name: string; browser_download_url: string; size: number }[];
}

export interface Candidate {
  version: string;
  url: string;
  size: number;
  notes: string | null;
  publishedAt: string | null;
}

/** The APK a release publishes for this app (`.github/workflows/mobile.yml`). */
const APK = /^boite-mobile_(.+)_android\.apk$/;
const RELEASES = import.meta.env.VITE_APP_UPDATE_FEED || 'https://api.github.com/repos/mtsu-dev/boite/releases?per_page=100';
/** Pages of 100 releases read before saying none carries an APK. */
const PAGES = 3;
/** An answer this recent is reused unless the owner asks. */
const REUSE_MS = 5 * 60 * 1_000;
const CHANNEL_KEY = 'boite.app-update-channel';
/** What a Nightly check without the owner's consent is refused with, here and in the desktop shell. */
export const NIGHTLY_CONSENT_MISSING = 'Nightly needs your consent: choose Nightly in Settings, Machines and updates and confirm Switch to Nightly';
/** The desktop shell's `nightly-consent.json` and `moved-to-release.json`, kept by this app's page. */
const CONSENT_KEY = 'boite.app-update-nightly-consent';
const MOVED_KEY = 'boite.app-update-moved-to-release';
/**
 * Release builds number their version code in minutes since this instant
 * (`mobile.yml`), so a code is also the build's time. A build made by hand
 * keeps the code 1 of `tauri.conf.json`: every release is newer.
 */
const CODE_EPOCH = Date.UTC(2020, 0, 1);

/** Requests over the port, each answered by the reply that carries its id. */
export function portUpdater(port: AndroidUpdaterPort): AndroidUpdater {
  let next = 0;
  const pending = new Map<number, (result: unknown) => void>();
  port.onmessage = (event) => {
    let reply: { id?: unknown; result?: unknown };
    try { reply = JSON.parse(event.data) as typeof reply; } catch { return; }
    if (typeof reply.id !== 'number') return;
    pending.get(reply.id)?.(reply.result);
    pending.delete(reply.id);
  };
  const call = (cmd: string) => new Promise<unknown>((resolve) => {
    const id = next += 1;
    pending.set(id, resolve);
    port.postMessage(JSON.stringify({ id, cmd }));
  });
  return {
    info: async () => call('info') as Promise<{ version: string; code: number }>
  };
}

let bridge: { port: AndroidUpdaterPort; updater: AndroidUpdater } | null = null;

/** The bridge, only in the Android app built for itself. */
export function androidUpdater(): AndroidUpdater | null {
  const port = MOBILE_BUILD && tauriApp() && typeof window !== 'undefined' ? window.BoiteUpdater : undefined;
  if (!port) return null;
  if (bridge?.port !== port) bridge = { port, updater: portUpdater(port) };
  return bridge.updater;
}

function trackOf(version: string): UpdateChannel {
  return version.includes('-nightly.') ? 'nightly' : 'stable';
}

type Parsed = { core: number[]; pre: string[] };

function parse(version: string): Parsed | null {
  const match = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(version);
  if (!match) return null;
  return { core: [Number(match[1]), Number(match[2]), Number(match[3])], pre: match[4]?.split('.') ?? [] };
}

/** Semantic version order; an unparsable version sorts below every other. */
export function compareVersions(a: string, b: string): number {
  const left = parse(a);
  const right = parse(b);
  if (!left || !right) return left ? 1 : right ? -1 : 0;
  for (let i = 0; i < 3; i += 1) if (left.core[i] !== right.core[i]) return left.core[i]! - right.core[i]!;
  if (!left.pre.length || !right.pre.length) return right.pre.length - left.pre.length;
  for (let i = 0; i < Math.max(left.pre.length, right.pre.length); i += 1) {
    const x = left.pre[i];
    const y = right.pre[i];
    if (x === undefined || y === undefined) return x === undefined ? -1 : 1;
    if (x === y) continue;
    const xn = /^\d+$/.test(x);
    const yn = /^\d+$/.test(y);
    if (xn && yn) return Number(x) - Number(y);
    if (xn !== yn) return xn ? -1 : 1;
    return x < y ? -1 : 1;
  }
  return 0;
}

/** The newest published release of `channel` that carries the app's APK. */
export function candidateOf(releases: readonly GithubRelease[], channel: UpdateChannel): Candidate | null {
  let best: Candidate | null = null;
  for (const release of releases) {
    if (release.draft) continue;
    for (const asset of release.assets) {
      const version = APK.exec(asset.name)?.[1];
      if (!version || trackOf(version) !== channel || !parse(version)) continue;
      if (best && compareVersions(version, best.version) <= 0) continue;
      best = { version, url: asset.browser_download_url, size: asset.size, notes: release.body ?? null, publishedAt: release.published_at };
    }
  }
  return best;
}

/** When this build was made, from its version code; 0 for a build made by hand. */
export function builtAt(code: number): number {
  return code > 1 ? CODE_EPOCH + code * 60_000 : 0;
}

/**
 * Within its channel only a higher version is offered. Switching channel
 * offers the other one's newest build, but only one published after this
 * build: Android refuses a lower version code, and codes follow build time.
 */
export function offers(current: string, code: number, candidate: Candidate, channel: UpdateChannel): boolean {
  if (candidate.version === current) return false;
  if (trackOf(current) === channel) return compareVersions(candidate.version, current) > 0;
  const published = candidate.publishedAt ? Date.parse(candidate.publishedAt) : NaN;
  return Number.isFinite(published) && published > builtAt(code);
}

function readChannel(fallback: UpdateChannel): UpdateChannel {
  try {
    const stored = window.localStorage.getItem(CHANNEL_KEY);
    return stored === 'nightly' || stored === 'stable' ? stored : fallback;
  } catch {
    return fallback;
  }
}

function saveChannel(channel: UpdateChannel): void {
  try { window.localStorage.setItem(CHANNEL_KEY, channel); } catch { /* the choice lasts this run */ }
}

function read(key: string): unknown {
  try { return JSON.parse(window.localStorage.getItem(key) ?? 'null'); } catch { return null; }
}

function write(key: string, value: unknown): void {
  try {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, JSON.stringify(value));
  } catch { /* lasts this run */ }
}

/** Whether the owner confirmed Switch to Nightly?: a date and the build that recorded it. */
function consented(): boolean {
  const value = read(CONSENT_KEY) as { at?: unknown; version?: unknown } | null;
  return typeof value?.at === 'string' && value.at !== '' && typeof value.version === 'string' && value.version !== '';
}

function readMoved(): MovedToRelease | null {
  const value = read(MOVED_KEY) as Partial<MovedToRelease> | null;
  return typeof value?.at === 'string' && typeof value.from === 'string' && typeof value.seen === 'boolean'
    ? { at: value.at, from: value.from, seen: value.seen } : null;
}

/**
 * The desktop shell's rule (docs/internals/updates.md#consent-to-nightly):
 * Nightly in force without consent becomes Release, and the move is written
 * once, never replaced.
 */
export function settleChannel(inForce: UpdateChannel, version: string, now = new Date()): { channel: UpdateChannel; moved: MovedToRelease | null } {
  if (inForce !== 'nightly' || consented()) return { channel: inForce, moved: readMoved() };
  saveChannel('stable');
  if (!readMoved()) write(MOVED_KEY, { at: now.toISOString(), from: version, seen: false });
  return { channel: 'stable', moved: readMoved() };
}

async function releasePages(fetcher: typeof fetch, channel: UpdateChannel): Promise<GithubRelease[]> {
  const all: GithubRelease[] = [];
  for (let page = 1; page <= PAGES; page += 1) {
    const url = new URL(RELEASES, window.location.href);
    if (page > 1) url.searchParams.set('page', String(page));
    const response = await fetcher(url, { headers: { Accept: 'application/vnd.github+json' } });
    if (!response.ok) throw new Error(`${url.host}: the release list answered ${response.status}`);
    const releases = await response.json() as GithubRelease[];
    if (!Array.isArray(releases)) throw new Error(`${url.host}: expected a list of releases`);
    all.push(...releases);
    // Newest first: a page with this channel's APK holds its newest build.
    if (releases.length < 100 || candidateOf(releases, channel)) break;
  }
  return all;
}

/**
 * Nothing downloads in the app: "ready" follows the click at once, and
 * installing opens the APK in the browser. Once the owner comes back without
 * the new build, the release is offered again, so a download that failed
 * there can start over; it never waits as "ready", which the cards word as a
 * restart.
 */
export function androidBackend(
  bridge: AndroidUpdater,
  fetcher: typeof fetch = (...args) => fetch(...args),
  open: (url: string) => Promise<void> = openExternal
): AppUpdateBackend {
  let installed = { version: '', code: 0 };
  let snapshot: UpdateSnapshot = {
    phase: 'idle', currentVersion: '', currentChannel: 'stable', channel: 'stable',
    version: null, notes: null, publishedAt: null, received: 0, total: null, error: null, supported: true
  };
  // Every request waits for the installed version, which the port answers first.
  const known = bridge.info().then((info) => {
    installed = info;
    const currentChannel = trackOf(info.version);
    const { channel, moved } = settleChannel(readChannel(currentChannel), info.version);
    snapshot = { ...snapshot, currentVersion: info.version, currentChannel, channel, movedToRelease: moved };
  });
  let candidate: Candidate | null = null;
  let checkedAt = 0;
  const handlers = new Set<(snapshot: UpdateSnapshot) => void>();
  const publish = (next: UpdateSnapshot): UpdateSnapshot => {
    snapshot = next;
    for (const handler of handlers) handler(next);
    return next;
  };
  // Android stops the app to replace it: still running on the way back means not installed.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && snapshot.phase === 'installing') publish({ ...snapshot, phase: 'available' });
  });

  return {
    opensPackage: true,
    status: async () => {
      await known;
      return snapshot;
    },
    check: async (channel, force = false, consent = false) => {
      await known;
      if (channel === 'nightly' && !consented()) {
        if (!consent) throw new Error(NIGHTLY_CONSENT_MISSING);
        window.localStorage.setItem(CONSENT_KEY, JSON.stringify({ at: new Date().toISOString(), version: installed.version }));
      }
      if (channel !== snapshot.channel) saveChannel(channel);
      if (channel === 'stable') write(CONSENT_KEY, null);
      // Only a list just read is reused, never the state of an install.
      if (!force && channel === snapshot.channel && ['available', 'current'].includes(snapshot.phase) && Date.now() - checkedAt < REUSE_MS) return snapshot;
      publish({ ...snapshot, phase: 'checking', channel, error: null });
      const found = candidateOf(await releasePages(fetcher, channel), channel);
      checkedAt = Date.now();
      candidate = found && offers(installed.version, installed.code, found, channel) ? found : null;
      return publish({
        ...snapshot, phase: candidate ? 'available' : 'current', channel,
        version: candidate?.version ?? null, notes: candidate?.notes ?? null, publishedAt: candidate?.publishedAt ?? null,
        received: 0, total: candidate?.size || null, error: null
      });
    },
    download: async () => {
      if (!candidate) return snapshot;
      return publish({ ...snapshot, phase: 'ready', received: snapshot.total ?? 0, error: null });
    },
    install: async () => {
      if (!candidate || candidate.version !== snapshot.version) throw new Error(`${snapshot.version ?? 'update'}: no APK to open`);
      await open(candidate.url);
      publish({ ...snapshot, phase: 'installing', error: null });
    },
    markMovedSeen: async () => {
      await known;
      const moved = readMoved();
      if (moved && !moved.seen) write(MOVED_KEY, { ...moved, seen: true });
      snapshot = { ...snapshot, movedToRelease: readMoved() };
      return snapshot;
    },
    listen: async (handler) => {
      handlers.add(handler);
      return () => handlers.delete(handler);
    }
  };
}
