import { createHmac, randomBytes } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, join, relative, resolve, sep } from 'node:path';
import { npmInstallOf } from './npm.ts';
import { nodeManagerState, realpathOr, refreshNodeManagers, restoreNodeManagerState, sameNodeManagerState } from './node-managers.ts';
import { forgetWhich } from './which.ts';
import {
  acpSteeringKind,
  threadActive,
  type Account,
  type PolicyRefusalData,
  type ProviderDescriptor,
  type ProviderId,
  type ProviderInstall,
  type ProviderLogin,
  type ProviderRejected,
  type ProviderSummary,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { releaseMoved, writesTitles } from '../drivers/index.ts';
import { InstallManager } from './install.ts';
import { compareVersions, INSTALL_LATEST_MAX_AGE_MS, LATEST_MAX_AGE_MS, resolveLatestInstall } from './install-latest.ts';
import { detectResolves, HOST_CANDIDATES, hostAgentsEnabled, launcherScriptOnly, pendingCommandVersion, profileFor, programBehindWrappers, resolveCommand, setProbeDirectory } from './resolve.ts';
import { Rejection, validateDescriptor } from './validate.ts';
import { attachVersions, loadVersions, readVersion, versionsSettled } from './versions.ts';
import { programName } from '../threads/provider-process-log.ts';
import { invalidParams, notFound, refused } from '../errors.ts';
import antigravityShipped from './shipped/antigravity.json';
import claudeShipped from './shipped/claude.json';
import codexShipped from './shipped/codex.json';
import grokShipped from './shipped/grok.json';
import hermesShipped from './shipped/hermes.json';
import museShipped from './shipped/muse.json';
import opencodeShipped from './shipped/opencode.json';
import opencodeV2Shipped from './shipped/opencode-v2.json';
import piShipped from './shipped/pi.json';
import vibeShipped from './shipped/vibe.json';
import echoShipped from './shipped/echo.json';
import { detectionLogger, installLogger } from './install-log.ts';
import { registerLocalCommands } from './local-command.ts';
import { settleRemovals } from './removals.ts';
import { forgetReleaseCatalogs } from './saved-catalogs.ts';
import { homePath } from '../paths.ts';
import { ISOLATION_DEFAULTS, variableHome } from '../profile-share.ts';
import { addSessionFilePaths, below, providerLoginHome, providerSessionFiles } from './session-paths.ts';

/**
 * Echo is the fake agent the tests and the bench drive: no CLI, it repeats the
 * prompt and obeys `[permission]`, `[tool]` and `[spawn:...]` directives. A
 * user never picks it, so it ships only when `BOITE_ECHO=1` is in the
 * environment, which the test harness, the e2e suite and the bench set.
 */
function echoEnabled(): boolean {
  return process.env['BOITE_ECHO'] === '1';
}

const SHIPPED_SOURCES: { file: string; raw: unknown; when?: () => boolean }[] = [
  { file: 'shipped/antigravity.json', raw: antigravityShipped },
  { file: 'shipped/claude.json', raw: claudeShipped },
  { file: 'shipped/codex.json', raw: codexShipped },
  { file: 'shipped/grok.json', raw: grokShipped },
  { file: 'shipped/hermes.json', raw: hermesShipped },
  { file: 'shipped/muse.json', raw: museShipped },
  { file: 'shipped/opencode.json', raw: opencodeShipped },
  { file: 'shipped/opencode-v2.json', raw: opencodeV2Shipped },
  { file: 'shipped/pi.json', raw: piShipped },
  { file: 'shipped/vibe.json', raw: vibeShipped },
  { file: 'shipped/echo.json', raw: echoShipped, when: echoEnabled },
];

export interface LoadedProvider {
  descriptor: ProviderDescriptor;
  source: 'shipped' | 'user';
  file: string;
}

export interface ProviderLoadResult {
  loaded: ProviderSummary[];
  rejected: ProviderRejected[];
}

/** How a client starts this provider's login, if it can. */
function loginSummary(login: ProviderLogin | undefined, protocol?: ProviderDescriptor['protocol']): ProviderSummary['login'] {
  if (login === undefined) return false;
  if (protocol === 'codex-appserver') return { kind: 'device' };
  if (login.acp !== undefined) return { kind: 'acp' };
  return { kind: login.terminal === true ? 'terminal' : 'command' };
}

/**
 * A provider whose files Boite has to download is unavailable until they are
 * there, and its summary says so through `install` rather than through a bare
 * `available: false`: that is what lets the picker offer the download instead
 * of a dead row.
 */
export function summarize(
  entry: LoadedProvider,
  installs: InstallManager,
  dataDir: string,
  enabled = true,
  install: ProviderInstall | undefined = profileFor(entry.descriptor)?.install,
  policy?: PolicyRefusalData,
  descriptorRevision?: string,
): ProviderSummary {
  const profile = profileFor(entry.descriptor);
  // A provider that is turned off is listed from what is already known: asking its program its version would start it.
  const executable = profile === undefined ? null : (resolveCommand(profile, enabled)?.shown ?? null);
  const current = installs.currentDir(entry.descriptor.id);
  // A program found in the managed release counts once that release is whole: an update cut off and not yet settled leaves its files without the record.
  const inRelease = (path: string): boolean => {
    const rest = relative(current, path);
    return rest !== '' && rest !== '..' && !rest.startsWith(`..${sep}`) && !isAbsolute(rest);
  };
  const fromRelease = install !== undefined && profile !== undefined &&
    (profile.detect.file?.includes('{agentsDir}') === true || (executable !== null && inRelease(executable)));
  const available =
    profile !== undefined &&
    (!fromRelease || installs.installedVersion(entry.descriptor.id) !== null) &&
    detectResolves(profile, current, dataDir) &&
    (profile.executable.length === 0 || executable !== null);
  return {
    id: entry.descriptor.id,
    name: entry.descriptor.name,
    shortName: entry.descriptor.shortName,
    protocol: entry.descriptor.protocol,
    source: entry.source,
    available,
    executable,
    login: loginSummary(entry.descriptor.login, entry.descriptor.protocol),
    alwaysIsolated: entry.descriptor.isolation?.alwaysIsolated === true,
    models: entry.descriptor.models,
    capabilities: entry.descriptor.capabilities,
    ...(acpSteeringKind(entry.descriptor) !== null ? { acpSteering: true } : {}),
    install: installs.stateOf(entry.descriptor.id, install),
    titles: writesTitles(entry.descriptor.protocol),
    enabled,
    ...(policy !== undefined ? { policy } : {}),
    ...(entry.descriptor.experimental === true ? { experimental: true } : {}),
    ...(entry.descriptor.deprecated === undefined ? {} : { deprecated: entry.descriptor.deprecated }),
    ...(descriptorRevision === undefined ? {} : { descriptorRevision }),
  };
}

/** The key `descriptorRevision` is computed with, kept across restarts so a client's cached lists outlive one. */
const REVISION_KEY_FILE = 'descriptor-revision.key';

/** The versions read from the programs a candidate names with a `major`, kept across restarts. */
const VERSIONS_FILE = 'executable-versions.json';
/** A program that has not printed its version by then is not one of ours. */
const VERSION_TIMEOUT_MS = 20_000;
/** How long `providers.list` and `providers.reload` wait for version reads in flight. OpenCode 1 answers in about one second. */
const LIST_WAIT_MS = 5_000;
/** How long a version read whose program was killed may still wait for its pipes. */
const VERSION_PIPE_GRACE_MS = 2_000;
let versionRuns = 0;

/** One short run of a program to read its version, traced like every agent process. */
async function programOutput(core: Core, program: string, args: string[]): Promise<string> {
  // An id of its own: the timeout ends this run's tree and no other read's.
  const threadId = `version:${(versionRuns += 1)}`;
  const spawned = core.procs.spawnPiped(threadId, program, args, { cwd: core.dataDir });
  spawned.proc.stdin.end();
  let grace: ReturnType<typeof setTimeout> | undefined;
  // A launcher's child can inherit the pipes and outlive the kill, where only
  // direct children are tracked: the read then ends on its own, a moment after
  // the kill, instead of waiting on pipes that never close.
  const timeoutMs = core.providers.versionTimeoutMs;
  const late = new Promise<never>((_resolve, reject) => {
    grace = setTimeout(() => reject(new Error(`${program} did not print its version in ${timeoutMs / 1000} s`)), timeoutMs + VERSION_PIPE_GRACE_MS);
  });
  let killed = false;
  const timer = setTimeout(() => {
    killed = true;
    core.procs.killTree(threadId);
  }, timeoutMs);
  const readers = [spawned.proc.stdout, spawned.proc.stderr] as const;
  try {
    const [stdout, stderr] = await Promise.race([
      Promise.all([new Response(readers[0]).text(), new Response(readers[1]).text(), spawned.exited]),
      late,
    ]);
    // Killed at its deadline, whatever it had printed is no answer: kept as one,
    // "no version" would pass the program over until the core restarts.
    if (killed) throw new Error(`${program} did not print its version in ${timeoutMs / 1000} s`);
    return `${stdout}\n${stderr}`;
  } finally {
    clearTimeout(timer);
    clearTimeout(grace);
  }
}

/** The journal setting that holds the user's own choices, `{ "<provider id>": true | false }`. */
export const PROVIDER_SWITCHES = 'provider-switches';

export class ProviderRegistry {
  private entries = new Map<ProviderId, LoadedProvider>();
  private rejected: ProviderRejected[] = [];
  /**
   * The providers the user turned on or off themselves. One they never touched
   * is absent and follows its descriptor: on, or off for an experimental one.
   */
  #switches = new Map<ProviderId, boolean>();
  /** Managed installs: the state of each, the leases held on them, and the download itself. */
  readonly installs: InstallManager;
  /** The newest release each `latest` block's publisher named, and when it was read. Memory only: a restart reads it again. */
  private latest = new Map<ProviderId, { pinned: ProviderInstall; resolved: ProviderInstall; at: number }>();
  /** A read in flight, joined only by a call for the same install block: a reload may have changed the publisher. */
  #latestReads = new Map<ProviderId, { pinned: ProviderInstall; reading: Promise<ProviderInstall> }>();
  /** Test seam: the publisher read. */
  resolveLatest: (install: ProviderInstall) => Promise<ProviderInstall> = (install) => resolveLatestInstall(install);

  /** Leaves the version readings this core joined, set once it can run a program. */
  #leaveVersions: () => void = () => undefined;
  /** How long a program gets to print its version before it is stopped. A test shortens it. */
  versionTimeoutMs = VERSION_TIMEOUT_MS;

  readonly #dataDir: string;
  #revisionKey: Buffer | null = null;
  /** Each descriptor read, keyed-hashed once: the same content as the probe cache compares (`sameSetupAs`). */
  readonly #revisions = new WeakMap<ProviderDescriptor, string>();

  /** Told when the revision key cannot be saved: every start then makes another, and clients drop their lists each time. */
  readonly #warn: (message: string) => void;

  constructor(dataDir: string, warn: (message: string) => void = () => {}) {
    this.#dataDir = dataDir;
    this.#warn = warn;
    // Version reads and updates start there (`core.dataDir`): the copy behind a launcher is read from the same place.
    setProbeDirectory(dataDir);
    this.installs = new InstallManager(dataDir);
    // Before the first resolution: a candidate that names a major resolves at once from what the last run read.
    loadVersions(join(dataDir, VERSIONS_FILE));
    this.load();
    // Nothing of an agent runs yet at start: releases an update left behind, and
    // downloads of a version no longer pinned, go now.
    // A provider that follows its publisher may have been downloading a newer
    // release than the pin, so its downloads stay until one lands.
    for (const id of this.entries.keys()) {
      const install = this.installBlock(id);
      if (install !== undefined) this.installs.prune(id, install.latest === undefined ? install.version : undefined);
    }
  }

  /**
   * A descriptor's revision for clients. Keyed with a random value of this installation: a descriptor may hold values
   * only the owner reads (its environment), and a plain digest of it, sent to every paired device, would let one test
   * guesses of them.
   */
  #revision(descriptor: ProviderDescriptor): string {
    let revision = this.#revisions.get(descriptor);
    if (revision === undefined) {
      revision = createHmac('sha256', this.#key()).update(JSON.stringify(descriptor)).digest('base64url').slice(0, 16);
      this.#revisions.set(descriptor, revision);
    }
    return revision;
  }

  #key(): Buffer {
    if (this.#revisionKey !== null) return this.#revisionKey;
    const file = join(this.#dataDir, REVISION_KEY_FILE);
    let text = '';
    try { text = readFileSync(file, 'utf8').trim(); } catch { /* the first start, or a key to replace */ }
    if (/^[0-9a-f]{64}$/.test(text)) return this.#revisionKey = Buffer.from(text, 'hex');
    const key = randomBytes(32);
    // A key that cannot be saved still serves this run; the next one makes another, and clients drop their lists again.
    try {
      mkdirSync(this.#dataDir, { recursive: true });
      writeFileSync(file, `${key.toString('hex')}\n`, { mode: 0o600 });
      if (process.platform !== 'win32') chmodSync(file, 0o600);
    } catch (error) {
      this.#warn(`the descriptor revision key could not be saved, so clients drop their model lists at every start: ${error instanceof Error ? error.message : String(error)}`);
    }
    return this.#revisionKey = key;
  }

  /**
   * The install block of this provider's profile for the OS the core runs on:
   * the newest release its publisher named when one was read and is not older
   * than the pin, the pin otherwise.
   */
  installBlock(id: ProviderId): ProviderInstall | undefined {
    const descriptor = this.get(id);
    if (descriptor === undefined) return undefined;
    const pinned = profileFor(descriptor)?.install;
    const known = this.latest.get(id);
    if (pinned === undefined || known === undefined || known.pinned !== pinned) return pinned;
    return compareVersions(known.resolved.version, pinned.version) >= 0 ? known.resolved : pinned;
  }

  /**
   * The install block with its publisher read again when the last read is
   * older than `maxAgeMs`. A publisher that cannot be reached leaves the last
   * known release, or the pin, and says why in the core log: the install still
   * goes ahead, on a release that is checked by its pinned digest.
   */
  async freshInstallBlock(
    id: ProviderId,
    log: (level: 'warn', message: string) => void,
    maxAgeMs = LATEST_MAX_AGE_MS,
  ): Promise<ProviderInstall | undefined> {
    const descriptor = this.get(id);
    const pinned = descriptor === undefined ? undefined : profileFor(descriptor)?.install;
    if (pinned?.latest === undefined) return this.installBlock(id);
    const known = this.latest.get(id);
    if (known !== undefined && known.pinned === pinned && Date.now() - known.at < maxAgeMs) return this.installBlock(id);
    let inFlight = this.#latestReads.get(id);
    if (inFlight?.pinned !== pinned) {
      const reading: Promise<ProviderInstall> = this.resolveLatest(pinned).finally(() => {
        if (this.#latestReads.get(id)?.reading === reading) this.#latestReads.delete(id);
      });
      inFlight = { pinned, reading };
      this.#latestReads.set(id, inFlight);
    }
    try {
      const resolved = await inFlight.reading;
      // A reload while the read ran may have replaced or removed the descriptor.
      const now = this.get(id);
      if (now !== undefined && profileFor(now)?.install === pinned) {
        this.latest.set(id, { pinned, resolved, at: Date.now() });
        // Downloads of a release the publisher no longer names go; the one it names may resume.
        this.installs.prune(id, resolved.version);
      }
    } catch (error) {
      log('warn', `${id}: the newest release could not be read (${error instanceof Error ? error.message : String(error)}); keeping ${this.installBlock(id)?.version ?? pinned.version}`);
    }
    return this.installBlock(id);
  }

  /** The providers following a publisher whose last read is older than `maxAgeMs`, or was never made. */
  latestStale(maxAgeMs = LATEST_MAX_AGE_MS): ProviderId[] {
    const stale: ProviderId[] = [];
    for (const [id, entry] of this.entries) {
      const pinned = profileFor(entry.descriptor)?.install;
      if (pinned?.latest === undefined) continue;
      const known = this.latest.get(id);
      if (known === undefined || known.pinned !== pinned || Date.now() - known.at >= maxAgeMs) stale.push(id);
    }
    return stale;
  }

  /** What `restore` puts back: the providers loaded, the rejections and the PATH they were found on (a load reads the Node managers again). */
  snapshot(): { entries: Map<ProviderId, LoadedProvider>; rejected: ProviderRejected[]; paths: ReturnType<typeof nodeManagerState> } {
    return { entries: this.entries, rejected: this.rejected, paths: nodeManagerState() };
  }

  restore(snapshot: { entries: Map<ProviderId, LoadedProvider>; rejected: ProviderRejected[]; paths?: ReturnType<typeof nodeManagerState> }): void {
    this.entries = snapshot.entries;
    this.rejected = snapshot.rejected;
    if (snapshot.paths !== undefined && !sameNodeManagerState(nodeManagerState(), snapshot.paths)) {
      restoreNodeManagerState(snapshot.paths);
      forgetWhich();
      this.#pathsPutBack += 1;
    }
  }

  #pathsPutBack = 0;
  readonly #moved = new Map<ProviderId, number>();

  /** How many times a reload that failed put back the PATH it had changed. */
  pathsPutBack(): number {
    return this.#pathsPutBack;
  }

  /**
   * How many times a reload moved the copy agent `id` starts from: one that failed put back the PATH it had changed, or
   * one that succeeded named another copy or PATH for it. An agent started across one may run a copy no client is told of.
   */
  copiesMoved(id: ProviderId): number {
    return this.#pathsPutBack + (this.#moved.get(id) ?? 0);
  }

  noteCopiesMoved(ids: Iterable<ProviderId>): void {
    for (const id of ids) this.#moved.set(id, (this.#moved.get(id) ?? 0) + 1);
  }

  /** What the clients were told of while a reload holds a setup it has not announced (`reloadNow`), else null. */
  #announced: Map<ProviderId, LoadedProvider> | null = null;

  holdAnnounced(entries: Map<ProviderId, LoadedProvider> | null): void {
    this.#announced = entries;
  }

  /** The descriptor the clients were last told of: one a running reload read and may yet undo does not count. */
  announcedDescriptor(id: ProviderId): ProviderDescriptor | undefined {
    return (this.#announced ?? this.entries).get(id)?.descriptor;
  }

  load(): ProviderLoadResult {
    // A reload is also how a program installed or moved outside Boite is found at once.
    refreshNodeManagers();
    forgetWhich();
    const entries = new Map<ProviderId, LoadedProvider>();
    const rejected: ProviderRejected[] = [];

    for (const shipped of SHIPPED_SOURCES) {
      if (shipped.when !== undefined && !shipped.when()) continue;
      try {
        const descriptor = validateDescriptor(shipped.raw, shipped.file, new Set(), this.#dataDir);
        if (!hostAgentsEnabled() && descriptor.id !== 'echo') {
          for (const profile of Object.values(descriptor.profiles)) if (profile !== undefined) HOST_CANDIDATES.add(profile.executable);
        }
        entries.set(descriptor.id, { descriptor, source: 'shipped', file: shipped.file });
      } catch (error) {
        if (error instanceof Rejection) rejected.push(error.rejected);
        else throw error;
      }
    }

    const shippedIds = new Set(entries.keys());
    for (const file of this.#userFiles()) {
      try {
        const raw: unknown = JSON.parse(readFileSync(file, 'utf8'));
        const descriptor = validateDescriptor(raw, file, shippedIds, this.#dataDir);
        if (entries.has(descriptor.id)) {
          rejected.push({
            file,
            field: 'id',
            expected: 'an id no other descriptor uses',
            message: `the id ${descriptor.id} is already loaded`,
          });
          continue;
        }
        entries.set(descriptor.id, { descriptor, source: 'user', file });
      } catch (error) {
        if (error instanceof Rejection) rejected.push(error.rejected);
        else
          rejected.push({
            file,
            field: 'file',
            expected: 'valid JSON',
            message: error instanceof Error ? error.message : String(error),
          });
      }
    }

    this.entries = entries;
    this.rejected = rejected;
    return this.list();
  }

  list(): ProviderLoadResult {
    return {
      loaded: [...this.entries.values()].map((entry) =>
        summarize(entry, this.installs, this.#dataDir, this.#enabledEntry(entry), this.installBlock(entry.descriptor.id), this.#policyOf(entry.descriptor.id), this.#revision(entry.descriptor))),
      rejected: [...this.rejected],
    };
  }

  #published: () => Promise<void> = () => Promise.resolve();
  #isPublished: () => boolean = () => true;

  /**
   * `wait` settles once no reload is about to announce another setup, `now` says whether none is
   * (`registerProviderMethods`).
   */
  attachPublished(wait: () => Promise<void>, now: () => boolean): void {
    this.#published = wait;
    this.#isPublished = now;
  }

  /**
   * Settles once the setup held here is one the clients were told of: a reload replaces it before it announces it, and
   * a model read asked meanwhile would answer under a setup no list shows yet.
   */
  published(): Promise<void> {
    return this.#published();
  }

  /** True when no reload runs or waits: what is held here is what the clients were told of. */
  isPublished(): boolean {
    return this.#isPublished();
  }

  /** Runs `write` with no reload running or waiting, at once when none is: it never reads a setup no client was told of. */
  async betweenReloads<T>(write: () => T): Promise<Awaited<T>> {
    while (!this.isPublished()) await this.published();
    return await write();
  }

  /** The core can run programs now: candidates waiting on a version get theirs, and `changed` hears each one. */
  attachVersions(run: (program: string, args: string[]) => Promise<string>, changed: () => void): void {
    this.#leaveVersions();
    this.#leaveVersions = attachVersions({ file: join(this.#dataDir, VERSIONS_FILE), run, changed });
  }

  close(): void {
    this.#leaveVersions();
    this.#leaveVersions = () => undefined;
  }

  /**
   * Resolves once every program a candidate asks its version has answered, or
   * `waitMs` later: listing starts those reads, and whoever needs to know what
   * is installed right now (a client's first list, a turn handed over by a
   * restart) would otherwise miss a provider for the second its program takes.
   * A program that hangs must not hold them: past the wait they go on without
   * it, and `providers.updated` follows the reading.
   */
  async settle(waitMs: number = LIST_WAIT_MS): Promise<void> {
    this.list();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const waited = new Promise<void>((resolve) => { timer = setTimeout(resolve, waitMs); });
    try { await Promise.race([versionsSettled(), waited]); }
    finally { clearTimeout(timer); }
  }

  /** A version read still needed to resolve this enabled provider's executable. */
  pendingVersion(id: ProviderId): Promise<void> | undefined {
    const entry = this.entries.get(id);
    if (entry === undefined || !this.#enabledEntry(entry)) return undefined;
    const profile = profileFor(entry.descriptor);
    return profile === undefined ? undefined : pendingCommandVersion(profile);
  }

  /** What the journal kept of the user's choices. Anything that is not a boolean is dropped. */
  loadSwitches(stored: unknown): void {
    this.#switches.clear();
    if (typeof stored !== 'object' || stored === null || Array.isArray(stored)) return;
    for (const [id, value] of Object.entries(stored)) if (typeof value === 'boolean') this.#switches.set(id, value);
  }

  /** Records the user's choice and returns every choice, as the journal stores them. */
  setSwitch(id: ProviderId, enabled: boolean): Record<string, boolean> {
    this.#switches.set(id, enabled);
    return Object.fromEntries(this.#switches);
  }

  /** Turned on: the user's choice when they made one, else on unless the descriptor is experimental. False for an unknown id. */
  enabled(id: ProviderId): boolean {
    const entry = this.entries.get(id);
    return entry !== undefined && this.#enabledEntry(entry);
  }

  #enabledEntry(entry: LoadedProvider): boolean {
    if (this.#policyOf(entry.descriptor.id) !== undefined) return false;
    return this.#switches.get(entry.descriptor.id) ?? entry.descriptor.experimental !== true;
  }

  /** The admin policy's verdict on a provider; the core sets it once its policy is read. */
  policyBlock: (id: ProviderId) => PolicyRefusalData | null = () => null;

  #policyOf(id: ProviderId): PolicyRefusalData | undefined {
    return this.policyBlock(id) ?? undefined;
  }

  get(id: ProviderId): ProviderDescriptor | undefined {
    return this.entries.get(id)?.descriptor;
  }

  /** Dedicated login subtrees and exact paths, including session leaves outside those subtrees. */
  credentialPaths(accounts: readonly Account[], forProjectRoot = false): { roots: Set<string>; exact: Set<string> } {
    const protectedRoots = new Set<string>();
    const exact = new Set<string>();
    for (const { descriptor } of this.entries.values()) {
      const roots = descriptor.roots.filter(root => isAbsolute(root) && !root.includes('{isolationDir}'));
      for (const root of roots) protectedRoots.add(root);
      if (descriptor.auth.kind === 'none') continue;
      const profile = profileFor(descriptor);
      const login = providerLoginHome(descriptor, profile);
      const loginRoot = resolve(login.path);
      const shared = login.variable?.startsWith('XDG_') === true;
      if (!shared) protectedRoots.add(loginRoot);
      addSessionFilePaths(exact, loginRoot, providerSessionFiles(descriptor, profile), shared && forProjectRoot);
      for (const key of Object.keys(profile?.isolation ?? {})) {
        const location = variableHome(key, profile);
        if (location === null || !isAbsolute(location)) continue;
        if (!key.startsWith('XDG_')) {
          protectedRoots.add(location);
          continue;
        }
        const segments = ISOLATION_DEFAULTS[key];
        if (segments === undefined) continue;
        const base = join(homePath(), ...segments);
        // XDG homes are shared by applications. Only relocate the provider's own subtrees.
        for (const root of roots) {
          if (below(base, root)) protectedRoots.add(join(location, relative(base, root)));
        }
      }
    }
    for (const { isolationDir, providerId } of accounts) {
      if (isolationDir === null) continue;
      protectedRoots.add(isolationDir);
      const descriptor = this.get(providerId);
      if (descriptor !== undefined) addSessionFilePaths(exact, isolationDir, providerSessionFiles(descriptor));
    }
    return { roots: protectedRoots, exact };
  }

  require(id: ProviderId): ProviderDescriptor {
    const descriptor = this.get(id);
    if (descriptor === undefined) throw notFound(`unknown provider ${id}`, { providerId: id });
    return descriptor;
  }

  summary(id: ProviderId): ProviderSummary | undefined {
    const entry = this.entries.get(id);
    return entry === undefined ? undefined : summarize(entry, this.installs, this.#dataDir, this.#enabledEntry(entry), this.installBlock(id), this.#policyOf(id), this.#revision(entry.descriptor));
  }

  /** The file a user descriptor was read from; undefined for a shipped or unknown provider. */
  userFile(id: ProviderId): string | undefined {
    const entry = this.entries.get(id);
    return entry?.source === 'user' ? entry.file : undefined;
  }

  /** The launcher script on PATH that stands where this provider's program should be, if that is why it is missing. */
  launcherScriptOnly(id: ProviderId): string | null {
    const descriptor = this.entries.get(id)?.descriptor;
    const profile = descriptor === undefined ? undefined : profileFor(descriptor);
    return profile === undefined ? null : launcherScriptOnly(profile);
  }

  /** The providers Boite may start something of: installed here and turned on. */
  available(): ProviderSummary[] {
    return this.list().loaded.filter((provider) => provider.available && provider.enabled !== false);
  }

  #userFiles(): string[] {
    const dir = join(this.#dataDir, 'providers');
    if (!existsSync(dir)) return [];
    return readdirSync(dir)
      .filter((name) => name.endsWith('.json'))
      .sort()
      .map((name) => join(dir, name));
  }
}

export function registerUpdateMethods(core: Core): void {
  core.router.register('providers.updates', (params) => core.updates.list(params.refresh === true));
  core.router.register('providers.update', (params) => core.updates.update(core.providers.require(params.providerId).id));
  core.router.register('providers.updateSkip', (params) => core.updates.skip(core.providers.require(params.providerId).id, params.version));
}

export function registerProviderMethods(core: Core): void {
  const logInstall = installLogger(core);
  // The loaded descriptors in full, what each resolves to and the rejections:
  // a reload that changes none of it leaves every client and cached model list alone.
  const fingerprint = (result: ProviderLoadResult): string =>
    JSON.stringify([result, result.loaded.map((summary) => core.providers.get(summary.id))]);
  let shown = core.providers.list();
  let listed = fingerprint(shown);
  /** True when the list differs from the last one announced. */
  const noteListed = (result: ProviderLoadResult): boolean => {
    const now = fingerprint(result);
    if (now === listed) return false;
    listed = now;
    shown = result;
    return true;
  };
  core.providers.installs.attach({
    emit: (payload) => {
      // The installer would take a throw here for a failed install.
      try { logInstall(payload); } catch { /* Logging must not break installs. */ }
      core.bus.emit('providers.installProgress', payload);
    },
    updated: (providerId) => {
      // The descriptor stays as it was: only this says the lists the old release read went with it.
      forgetReleaseCatalogs(core, providerId);
      // A reload that runs or waits holds a registry its strict announce has not stored the accounts of yet: storing
      // them here leniently would take a refusal that must fail that reload. The list goes out once the queue is empty.
      // The installer waits for it before it reports the release installed.
      if (reloading > 0) {
        return core.providers.published().then(() => { if (!core.stopping && !core.journal.isClosed()) publishInstall(); }).catch((error: unknown) => {
          core.log('error', `announcing an install: ${error instanceof Error ? error.message : String(error)}`);
        });
      }
      publishInstall();
      return undefined;
    },
    log: (level, message) => {
      core.log(level, message);
    },
  });
  /** An install's end, told to the clients with the default accounts it may bring. */
  function publishInstall(): void {
    // A provider that just landed may already be logged in through the user's
    // own CLI: its default account has to exist before the clients hear of it,
    // or they start a sign-in nobody needs. A failure here must not reach the
    // installer, which would take it for a failed install and delete the release.
    try { core.accounts.ensureDefaults(); }
    catch (error) { core.log('error', `default accounts after an install: ${error instanceof Error ? error.message : String(error)}`); }
    // The announce fingerprint follows, so the next version read does not announce this list again.
    const list = core.providers.list();
    noteListed(list);
    core.bus.emit('providers.updated', list);
  }

  // A client is answered once every program a candidate asks its version has
  // answered: listing starts those reads, and without the wait the first list
  // after an install would miss a provider for the second its program takes.
  const settledReads = async (): Promise<void> => {
    // The install card has to name the release Install would fetch: the
    // publisher is read behind the answer when a client lists, never at startup.
    // The shipped agents are hidden from a test core (BOITE_HOST_AGENTS=0), which reaches no publisher either.
    const stale = hostAgentsEnabled() ? core.providers.latestStale() : [];
    if (stale.length > 0) {
      void Promise.all(stale.map((id) => core.providers.freshInstallBlock(id, (level, message) => core.log(level, message))))
        .then(() => announce('a publisher read'))
        .catch((error: unknown) => core.log('warn', `reading the newest releases: ${error instanceof Error ? error.message : String(error)}`));
    }
    await core.providers.settle();
  };
  // Reloads run one after the other, each storing the default accounts of the registry it loaded, with the descriptor
  // writes that lead to them (`exclusive`); this counts the ones running or waiting, which announce their change themselves.
  let reloadsDone: Promise<unknown> = Promise.resolve();
  let reloading = 0;
  const exclusive = <T>(work: () => Promise<T>): Promise<T> => {
    reloading++;
    // No removal runs between two turns: a file one set aside and could not put back returns before the next load.
    const run = reloadsDone.then(() => {
      settleRemovals(join(core.dataDir, 'providers'), core.journal, (level, message) => core.log(level, message));
      return work();
    });
    const done = (): void => { reloading--; };
    reloadsDone = run.then(done, done);
    return run;
  };
  // Until the queue is empty: a reload that joins it while a read waits replaces the registry before that read resumes.
  core.providers.attachPublished(async () => { while (reloading > 0) await reloadsDone; }, () => reloading === 0);
  const settledList = async (): Promise<ProviderLoadResult> => {
    await settledReads();
    // A list overlapping a reload answers what was last announced: the reload's
    // setup shows only once it stored its accounts, through its own announce.
    if (reloading > 0) return shown;
    // A change no client has heard of yet is announced before this answer
    // shows it: a client that read the new setup first would keep model lists
    // answered under the old one.
    announce('a list');
    return core.providers.list();
  };
  core.router.register('providers.list', settledList);
  // A program that just reported its version may be what a provider was
  // waiting for: it is listed as installed from now on, and a login it already
  // has is adopted before the clients hear of it.
  // Every list the clients hear of is logged where it changed, whichever path emitted it
  // (a reload, an install, an agent update); the first one once the version reads settle,
  // so a program not read yet is not logged missing before it is found.
  const logDetection = detectionLogger(core);
  // Lists announced while the first reads land are partial: the settled one below comes first.
  let settledOnce = false;
  core.bus.onAny((name, payload) => {
    if (name !== 'providers.updated' || !settledOnce) return;
    const result = payload as ProviderLoadResult;
    // Runs inside every emit, the installer's `updated` callback included, where a throw reads as a failed install.
    try { logDetection(result.loaded, result.rejected.length); } catch { /* Logging must not break installs or announces. */ }
  });
  // One fingerprint for every change found behind a list, so the next one is not announced twice.
  // A reload's own announce is strict: default accounts it cannot store fail it, and nothing is announced.
  // `commit` is a reload's last step that may fail: in the default accounts' transaction, before any client hears of them.
  const announce = (after: string, strict = false, commit?: () => void): void => {
    if (core.stopping || core.journal.isClosed()) { commit?.(); return; }
    // A running reload announces at its end what changed until then.
    if (!strict && reloading > 0) return;
    if (strict) core.accounts.ensureDefaults(commit);
    if (!noteListed(core.providers.list())) return;
    if (!strict) {
      try { core.accounts.ensureDefaults(); }
      catch (error) { core.log('error', `default accounts after ${after}: ${error instanceof Error ? error.message : String(error)}`); }
    }
    core.bus.emit('providers.updated', core.providers.list());
  };
  core.providers.attachVersions(
    (program, args) => {
      const at = performance.now();
      const name = programName(program);
      return programOutput(core, program, args).then((output) => {
        // A log that throws must not turn a good read into a failed one.
        try {
          const version = readVersion(output);
          core.logs.record(version === null ? 'warn' : 'debug', version === null ? `${name} answered its version question with no version in ${Math.round(performance.now() - at)} ms` : `${name} reports version ${version}`, {
            source: 'providers', event: 'provider.version-read', durationMs: performance.now() - at, data: { program: name, version },
          });
        } catch { /* the read stands */ }
        return output;
      }, (error: unknown) => {
        // The message names the program by its full path; the log names only the file.
        try { core.logs.warn(`Reading the version of ${name} failed: ${(error instanceof Error ? error.message : String(error)).split(program).join(name)}`, { source: 'providers', event: 'provider.version-failed', durationMs: performance.now() - at, data: { program: name } }); }
        catch { /* the original error is what the caller sees */ }
        throw error;
      });
    },
    () => announce('a version read'),
  );
  // After attachVersions, so the wait covers the reads it starts: a program not read yet is not logged missing.
  void core.providers.settle().then(() => {
    settledOnce = true;
    if (core.stopping || core.journal.isClosed()) return;
    // An unhandled rejection here would stop the core: neither reading the programs nor logging may break startup.
    try { known ??= copies(); } catch { /* the first reload compares with the programs as it starts */ }
    try {
      const first = core.providers.list();
      logDetection(first.loaded, first.rejected.length);
    } catch { /* the next list is logged */ }
  }, () => { settledOnce = true; });
  // The reload announces what the load changed, once, before any client is answered with it.
  // A reload that fails puts back the registry last announced: nothing may read a setup no client was told of.
  // Each provider's program as known, read with no start, by its path and what that path leads to now (a link of the
  // user's repointed, the copy behind a launcher, the npm prefix it reaches, which tells apart two Node versions sharing
  // one `lib/node_modules`): what a warm agent of that provider was started as.
  const copies = (): Map<ProviderId, string> => new Map([...core.providers.snapshot().entries].map(([id, entry]) => {
    const profile = profileFor(entry.descriptor), command = profile === undefined ? null : resolveCommand(profile, false);
    if (command === null) return [id, 'null'];
    const behind = programBehindWrappers(command.shown), prefix = npmInstallOf(behind)?.prefix;
    return [id, JSON.stringify([command.executable, command.prefix, realpathOr(command.executable), realpathOr(behind), prefix === undefined ? null : realpathOr(prefix)])];
  }));
  // The programs as of the last setup announced (startup's, then each reload's): a link repointed since then counts as a
  // move at the next reload, even when it moved before that reload began.
  let known: Map<ProviderId, string> | null = null;
  // A warm agent of `moved` may run a copy the clients no longer see: an idle one goes now, and the next turn starts the
  // copy now found; a turn under way lets its own go before it starts the agent, or when it ends, one being warmed once
  // warmed (`threads/`).
  const letMovedGo = (moved: (providerId: ProviderId) => boolean): void => {
    for (const thread of core.journal.listThreads()) {
      if (!moved(thread.providerId)) continue;
      if (threadActive(thread.status)) core.threads.focus.markStale(thread.id);
      else releaseMoved(thread.id);
    }
  };
  const reloadNow = async (commit?: () => void): Promise<ProviderLoadResult> => {
    const announced = core.providers.snapshot(), before = known ?? copies();
    core.providers.holdAnnounced(announced.entries);
    try {
      core.providers.load();
      await settledReads();
      core.providers.holdAnnounced(null);
      announce('a reload', true, commit);
    } catch (error) {
      const putBack = core.providers.pathsPutBack();
      core.providers.restore(announced);
      // A warm agent may have started under the PATH just put back.
      if (core.providers.pathsPutBack() !== putBack) letMovedGo(() => true);
      throw error;
    } finally {
      core.providers.holdAnnounced(null);
    }
    // Announced, so never put back from here. One that succeeds may name another copy, or the same under another PATH (a
    // manager's default moved): the agents warm on the old one go, as after a put-back, and a warm-up under way too.
    try {
      const after = copies(), pathMoved = !sameNodeManagerState(nodeManagerState(), announced.paths);
      const moved = (id: ProviderId): boolean => pathMoved || before.get(id) !== after.get(id);
      known = after;
      core.providers.noteCopiesMoved([...new Set([...before.keys(), ...after.keys()])].filter(moved));
      letMovedGo(moved);
    } catch (error) {
      core.log('warn', `letting go of agents a reload moved: ${error instanceof Error ? error.message : String(error)}`);
    }
    return core.providers.list();
  };
  core.router.register('providers.reload', () => exclusive(reloadNow));
  registerLocalCommands(core, reloadNow, exclusive);
  core.router.register('providers.install', async (params) => {
    const id = core.providers.require(params.providerId).id;
    // An install fetches the newest release, read again unless it was read in the last minute.
    const install = await core.providers.freshInstallBlock(id, (level, message) => core.log(level, message), INSTALL_LATEST_MAX_AGE_MS);
    if (install === undefined) {
      throw refused(`${params.providerId} has nothing for Boite to install on this platform`, {
        providerId: params.providerId,
      });
    }
    return core.providers.installs.start(params.providerId, install);
  });
  core.router.register('providers.installCancel', (params) =>
    core.providers.installs.cancel(params.providerId, params.operationId),
  );
  core.router.register('providers.uninstall', (params) => {
    const provider = core.providers.require(params.providerId);
    return core.providers.installs.uninstall(provider.id, core.providers.installBlock(provider.id));
  });
  // A switch takes its turn in the reload queue: it announces the registry it finds, which must be one a reload stored.
  core.router.register('providers.setEnabled', (params) => exclusive(async () => {
    const provider = core.providers.require(params.providerId);
    if (typeof params.enabled !== 'boolean') {
      throw invalidParams('enabled must be true or false', { field: 'enabled', expected: 'a boolean' });
    }
    if (core.providers.enabled(provider.id) === params.enabled) return core.providers.list();
    core.journal.setSetting(PROVIDER_SWITCHES, core.providers.setSwitch(provider.id, params.enabled));
    if (params.enabled) {
      // Off, its program was never asked its version: it is now, before the
      // answer says whether it is installed. A login the user already has is
      // adopted then, as it is when a provider is installed.
      await core.providers.settle();
      core.accounts.ensureDefaults();
    } else {
      // A warm process is something of this provider still running. A turn in
      // flight, queued or running, is left to end by itself: the switch refuses the next one.
      for (const thread of core.journal.listThreads()) {
        if (thread.providerId === provider.id && !threadActive(thread.status)) core.threads.releaseAgent(thread.id);
      }
    }
    const result = core.providers.list();
    noteListed(result);
    core.bus.emit('providers.updated', result);
    return result;
  }));
}
