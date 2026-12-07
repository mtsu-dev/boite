import { ACTIVE_THREAD_STATUSES, type HarnessUpdate, type OsProfile, type ProviderDescriptor, type ProviderId, type ProviderInstall, type ProviderSelfUpdate, type ThreadId } from '@boite/contracts';
import { join, resolve } from 'node:path';
import type { Core } from '../core.ts';
import { forgetReleaseCatalogs } from './saved-catalogs.ts';
import { notFound, refused } from '../errors.ts';
import { providerAgentDir } from '../paths.ts';
import type { InstallOutcome } from './install.ts';
import { npmCli, type NpmCommand } from './npm.ts';
import { UpdateUndone, installKeepingStart, npmLatest, npmUpdate, runNpmUpdate, type NpmUpdate } from './update-npm.ts';
import { profileFor, programBehindWrappers, resolveCommand, type ResolvedCommand } from './resolve.ts';
import { BACKGROUND_LIMIT_MS, backgroundHolders, resumeCut, withCut } from './update-background.ts';
import { copyOf, keptReadings, readFrom, readReadings, readSkips, writeReadings, writeSkips, type Entry } from './update-readings.ts';
import { resumeAfterUpdate, resumePostponed, resumeUnwaited, type Resume } from './update-resume.ts';
import { AptPackages, prefixPackageOf, type Via } from './termux.ts';
import { readVersion, recheckVersions } from './versions.ts';
import { forgetWhich } from './which.ts';
import { compareVersions, INSTALL_LATEST_MAX_AGE_MS, upToDate } from './install-latest.ts';
import { logUpdate } from './install-log.ts';
import { capture, failureSummary, stuckReason } from './update-output.ts';
import { NPM_REGISTRY, replaceStandalone, STANDALONE_IDLE_MS, STANDALONE_WAIT_MS, standaloneRelease, type StandaloneRelease } from './update-standalone.ts';
import { assertNpmWritable, assertOneCopy, goneDuring, inside, programAt, readingHere, readingNow, sameCopy, startOf, updaterEnv, versionArgs, whoRuns } from './update-program.ts';

export { inside, readVersion };

/**
 * The earliest automatic check after the core is up, so nothing spawns or
 * reaches the network while the app starts. A reading kept from the last run
 * pushes it back to six hours after that reading.
 */
const FIRST_CHECK_MS = 10 * 60 * 1000;
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
/** An automatic check that found a turn in flight looks again this often. */
const BUSY_RETRY_MS = 10 * 60 * 1000;
/**
 * How long a paused turn waits for the other turns of its agent to pause. Past
 * it the paused turns go on, on the version they started with, and the update
 * waits for a moment when none of the agent's turns runs: a turn that waits on
 * another one through a tool call would otherwise never let it go.
 */
const PAUSE_LIMIT_MS = 15 * 60 * 1000;
const VERSION_TIMEOUT_MS = 20_000;
/** How long a timed-out run's pipes may stay open once its tree was killed, for a descendant killTree cannot reach. */
const PIPE_GRACE_MS = 2_000;
/** Agents read at once by a check, so an old machine never starts all of them together. */
const CHECK_PARALLEL = 2;
/** An agent's own updater. A managed update has no such limit: its download stops by itself on a dead connection. */
const UPDATE_TIMEOUT_MS = 15 * 60 * 1000;

/** The synthetic thread an update's processes are traced under. */
function updateThreadId(providerId: ProviderId): string {
  return `update:${providerId}`;
}


/**
 * An update asked for while agents of its provider work. `background`: an
 * automatic update waits for the work agents at rest still run in the
 * background, turns going on meanwhile. `pause`: each running turn pauses at
 * its next tool boundary. `idle`: the pause limit passed, the paused turns
 * went on, and the update waits for none to run. `run`: the updater runs,
 * and the scheduler holds the agent's queued turns until it is done.
 */
interface Drain {
  target: Target;
  before: Entry;
  phase: 'background' | 'pause' | 'idle' | 'run';
  limit: ReturnType<typeof setTimeout> | null;
  resume: ReturnType<typeof Promise.withResolvers<Resume | null>>;
  waitingFor: number;
  /** Set once background work no longer holds the update: asked by hand, or past the background limit. */
  forced: boolean;
  bound: ReturnType<typeof setTimeout> | null;
  /** The agents released with background work still running, and that work, resumed after the update. */
  cut: Map<ThreadId, string>;
}

interface Target {
  descriptor: ProviderDescriptor;
  profile: OsProfile;
  route: HarnessUpdate['route'];
  /** The copy the route runs now, links followed: on the self route, the one behind a wrapper first on PATH. */
  program: string;
  /** `program` as PATH reaches it, links kept: the link npm wrote names its prefix when `lib/node_modules` is itself a link. */
  found: string;
  /** What PATH resolves, a launcher in front of `found` included. */
  shown: string;
  /** The npm prefix `found` named when the target was read ({@link programAt}). */
  prefix: string | null;
}

/**
 * Keeps the agents of this machine current. Each core looks after its own:
 * a client connected to three machines hears three lists and asks the machine
 * that owns the agent to update it, and a server with `autoUpdateHarnesses`
 * on does it with nobody connected.
 */
export class HarnessUpdates {
  readonly #core: Core;

  readonly #entries = new Map<ProviderId, Entry>();
  #skips: Record<string, string> = {};
  #checking: Promise<HarnessUpdate[]> | null = null;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #closed = false;
  readonly #drains = new Map<ProviderId, Drain>();
  /** When the last whole check finished, kept across restarts. */
  #lastCheckAt: number | null = null;
  /** Test seams: the registry read, npm's own CLI, the only providers a check may touch, how long a version read, an updater, a pause and background work may take. */
  npmLatest: (name: string) => Promise<string> = (name) => npmLatest(name, VERSION_TIMEOUT_MS);
  /** Test seams: the registry a standalone copy's release comes from, and how long its swap waits for the agent's processes. */
  npmRegistry = NPM_REGISTRY;
  standaloneWaitMs = STANDALONE_WAIT_MS;
  /** Ends a standalone download in flight when the core closes. */
  readonly #stop = new AbortController();
  npmCli: () => NpmCommand | null = npmCli;
  only: ReadonlySet<ProviderId> | null = null;
  versionTimeoutMs = VERSION_TIMEOUT_MS;
  updateTimeoutMs = UPDATE_TIMEOUT_MS;
  readonly #apt = new AptPackages();
  pauseLimitMs = PAUSE_LIMIT_MS;
  backgroundLimitMs = BACKGROUND_LIMIT_MS;

  constructor(core: Core) {
    this.#core = core;
    const log = (level: 'warn', message: string): void => core.log(level, message);
    this.#skips = readSkips(core.dataDir, log);
    this.#lastCheckAt = readReadings(core.dataDir, this.#entries, log);
    core.providers.installs.onSettled((outcome) => this.#installSettled(outcome));
    // A turn that ends, or background work that ends, may be the last thing an update waits for.
    core.bus.onAny((name) => {
      if ((name === 'turn.finished' || name === 'thread.background') && this.#drains.size > 0) setTimeout(() => this.#advanceAll(), 0);
    });
  }

  /**
   * Arms the periodic check. The core's entry point calls it, an e2e core
   * included; `BOITE_HOST_AGENTS=0`, which that suite sets, leaves it no agent
   * to read, so it runs no CLI and asks no registry. A unit test core never arms it.
   */
  start(): void {
    this.refreshRestored();
    this.#schedule(this.firstDelay());
  }

  /**
   * Brings the readings kept from the last run up to this build without
   * spawning anything. A managed row is read again at once, since its read is
   * the release on disk and the version this Boite pins, and a new build may
   * pin a newer one. A row whose provider lost its route, took another, or now
   * resolves to another copy (program or prefix) is dropped. A 'self' row keeps its reading
   * until the scheduled check, which has to run the agent to read it. A 'self'
   * row dropped because its program moved leaves nothing to show for that
   * agent, so the last check stops counting: the first one comes at the usual
   * ten minutes rather than up to six hours later.
   */
  refreshRestored(): void {
    let changed = false;
    let moved = false;
    for (const [id, entry] of [...this.#entries]) {
      if (entry.state === 'updating' || entry.state === 'checking') continue;
      const target = this.#targetOf(id);
      if (target?.route !== entry.route) {
        this.#entries.delete(id);
        changed = true;
      } else if (!readFrom(entry, target)) {
        this.#entries.delete(id);
        changed = true;
        moved ||= entry.route === 'self';
      }
    }
    for (const summary of this.#core.providers.list().loaded) {
      const id = summary.id;
      if (this.#core.providers.installs.installedVersion(id) === null) continue;
      const target = this.#targetOf(id);
      const previous = this.#entries.get(id);
      if (target?.route !== 'managed' || previous?.state === 'updating' || previous?.state === 'checking') continue;
      const read = this.#readManaged(target);
      if (previous !== undefined && previous.current === read.current && previous.latest === read.latest) continue;
      this.#entries.set(id, { route: 'managed', ...read, state: 'idle', message: null, checkedAt: Date.now(), ...copyOf(target) });
      changed = true;
    }
    if (moved) this.#lastCheckAt = null;
    if (!changed) return;
    this.#writeReadings();
    this.#emit();
  }

  /** How long after start the first automatic check waits: ten minutes, or until the kept reading is six hours old. */
  firstDelay(now = Date.now()): number {
    const due = this.#lastCheckAt === null ? 0 : this.#lastCheckAt + CHECK_EVERY_MS - now;
    return Math.min(CHECK_EVERY_MS, Math.max(FIRST_CHECK_MS, due));
  }

  close(): void {
    this.#closed = true;
    this.#stop.abort();
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    for (const id of this.#entries.keys()) this.#core.procs.killTree(updateThreadId(id));
    for (const drain of this.#drains.values()) {
      if (drain.limit !== null) clearTimeout(drain.limit);
      if (drain.bound !== null) clearTimeout(drain.bound);
      drain.resume.resolve(null);
    }
    this.#drains.clear();
  }

  /**
   * What the last check read. Only `refresh` runs the agents: a client that
   * connects is answered from memory, and the scheduled check pushes its
   * reading as `providers.updatesChanged`.
   */
  async list(refresh = false): Promise<HarnessUpdate[]> {
    return refresh ? this.check() : this.#snapshot();
  }

  check(): Promise<HarnessUpdate[]> {
    if (this.#closed || this.#core.stopping) return Promise.reject(refused('the core is stopping; agent updates are closed'));
    if (this.#core.policy.update('agents') === 'off') return Promise.reject(this.#core.policy.refusal('updates.agents', 'the version check'));
    this.#checking ??= this.#runCheck().finally(() => {
      this.#checking = null;
    });
    return this.#checking;
  }

  /**
   * `automatic`: the periodic check asked, not the owner. Such an update also
   * waits, up to the background limit, for the work agents of the provider
   * still run in the background; one asked by hand goes on at once.
   */
  async update(providerId: ProviderId, automatic = false): Promise<HarnessUpdate> {
    this.#assertOpen();
    this.#core.policy.assert(this.#core.policy.update('agents') === 'off', 'updates.agents', providerId);
    const target = await this.#core.providers.betweenReloads(() => this.#targetOf(providerId));
    if (target === null) throw refused(`${providerId} has no update Boite can run on this machine`, { providerId });
    // A check in flight writes its reading when it lands: an update started under it
    // would be written over as idle, and a second updater could then start.
    if (this.#checking !== null) await this.#checking.catch(() => {});
    let entry = this.#entries.get(providerId);
    // A reading kept from before a restart may name a route this machine no longer
    // takes, or a copy (program and prefix) PATH no longer finds.
    if (entry === undefined || entry.route !== target.route || !readFrom(entry, target)) {
      await this.check();
      entry = this.#entries.get(providerId);
    }
    this.#assertOpen();
    if (entry === undefined) throw notFound('provider update', providerId);
    // Asked by hand while an automatic update waits on background work: it goes on now.
    if (!automatic && this.#drains.get(providerId)?.forced === false) {
      this.#force(providerId, true);
      return this.#describe(providerId)!;
    }
    if (entry.state === 'updating') throw refused(`${target.descriptor.name} is already updating`, { providerId });
    // A failed row keeps what was read before it failed: the program may have reached the newest release since, by hand or
    // by its own updater. It is read again ({@link readingHere}), kept while that copy runs, and one there calms down.
    if (entry.state === 'failed' && target.route === 'self') {
      const landed = await readingHere(this.#core.providers, () => this.#targetOf(providerId), (at) => this.#read(at).catch(() => null));
      const read = landed !== null && sameCopy(target, landed[1]) && await this.#core.providers.betweenReloads(() => sameCopy(target, this.#targetOf(providerId))) ? landed[0] : null;
      this.#assertOpen();
      const now = this.#entries.get(providerId);
      if (now?.state === 'updating') throw refused(`${target.descriptor.name} is already updating`, { providerId });
      if (read !== null && now?.state === 'failed') {
        entry = { route: target.route, ...read, state: 'idle', message: null, checkedAt: Date.now(), ...copyOf(target) };
        this.#put(providerId, entry);
        this.#writeReadings();
        if (entry.latest !== null && !this.#newer(entry)) return this.#describe(providerId)!;
      } else if (now !== undefined) entry = now;
    }
    // An agent with no way to name its newest release is still updated on request:
    // its updater checks by itself, and what it installed is read afterwards.
    const blind = target.route === 'self' && entry.latest === null && entry.current !== null;
    if (!blind && !this.#newer(entry)) {
      throw refused(`${target.descriptor.name} is already on its newest known version`, { providerId, current: entry.current, latest: entry.latest });
    }
    // Turns of this agent in flight pause between two tool calls rather than refuse the update.
    const held = automatic && backgroundHolders(this.#core, providerId).size > 0;
    const drain: Drain = { target, before: entry, phase: held ? 'background' : 'pause', limit: null, resume: Promise.withResolvers(), waitingFor: 0, forced: !automatic, bound: null, cut: new Map() };
    this.#drains.set(providerId, drain);
    this.#entries.set(providerId, { ...entry, state: 'updating', message: null });
    // Work an agent starts in the background later holds it too, never past the limit.
    if (automatic) {
      drain.bound = setTimeout(() => this.#force(providerId), this.backgroundLimitMs);
      drain.bound.unref?.();
    }
    if (!held) for (const threadId of this.#runningThreads(providerId)) this.#core.threads.runner.requestPause(threadId, providerId);
    drain.waitingFor = this.#waitingFor(providerId, drain);
    // `advance` logs only a change of this count: the first wait is said here.
    if (drain.waitingFor > 0) logUpdate(this.#core, providerId, 'waiting', { running: drain.waitingFor });
    this.#emit();
    this.#advance(providerId);
    return this.#describe(providerId)!;
  }

  /** The version last read from this provider's program, null before the first check. */
  current(providerId: ProviderId): string | null {
    return this.#entries.get(providerId)?.current ?? null;
  }

  /** True while this provider's update is asked for and not done. */
  updating(providerId: ProviderId): boolean { return this.#entries.get(providerId)?.state === 'updating'; }

  /** Any update asked for and not done, its pause included: an idle restart must not land inside one. */
  get busy(): boolean { return [...this.#entries.values()].some((entry) => entry.state === 'updating'); }

  /** True while this provider's turns should pause at their next tool boundary. */
  wantsPause(providerId: ProviderId): boolean {
    return this.#drains.get(providerId)?.phase === 'pause';
  }

  /** True while the updater runs: the scheduler starts none of this provider's turns. */
  holds(providerId: ProviderId | undefined): boolean {
    return providerId !== undefined && this.#drains.get(providerId)?.phase === 'run';
  }

  /** What a turn of that thread paused for this provider's update waits on, told when the release ended its background work. */
  resumeOf(providerId: ProviderId, threadId?: ThreadId): Promise<Resume | null> {
    const drain = this.#drains.get(providerId);
    if (drain !== undefined) {
      return drain.resume.promise.then((resume) => resume === null || threadId === undefined ? resume : withCut(resume, drain.target.descriptor.name, drain.cut.get(threadId)));
    }
    return Promise.resolve(resumeUnwaited(this.#core.providers.get(providerId)?.name ?? providerId));
  }

  /** A turn paused: the update may start, and the pause limit runs from the first one. */
  turnPaused(providerId: ProviderId): void {
    const drain = this.#drains.get(providerId);
    if (drain === undefined) return;
    if (drain.limit === null && drain.phase === 'pause') {
      drain.limit = setTimeout(() => this.#postpone(providerId), this.pauseLimitMs);
      drain.limit.unref?.();
    }
    this.#advance(providerId);
  }

  skip(providerId: ProviderId, version: string | null): HarnessUpdate {
    const current = this.#describe(providerId);
    if (current === null) throw notFound('provider update', providerId);
    if (version === null) delete this.#skips[providerId];
    else this.#skips[providerId] = version;
    writeSkips(this.#core.dataDir, this.#skips);
    this.#emit();
    return this.#describe(providerId)!;
  }

  // ---------------------------------------------------------------------

  #schedule(delay: number): void {
    if (this.#closed) return;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.#timer = null;
      void this.#tick();
    }, delay);
    this.#timer.unref?.();
  }

  async #tick(): Promise<void> {
    try {
      // Checks turned off by the admin policy: the timer keeps its pace and reads nothing.
      if (this.#core.policy.update('agents') === 'off') { this.#schedule(CHECK_EVERY_MS); return; }
      // A check started by hand since the timer was armed already counts.
      const recent = this.#lastCheckAt !== null && Date.now() - this.#lastCheckAt < CHECK_EVERY_MS - BUSY_RETRY_MS;
      if (!recent) {
        // Reading every agent while a turn runs competes with it: wait for a quiet moment.
        if (this.#anyBusy()) {
          this.#schedule(BUSY_RETRY_MS);
          return;
        }
        await this.check();
      }
      if (this.#closed || this.#core.stopping) return;
      if (this.#core.settings.get().autoUpdateHarnesses) {
        for (const update of this.#snapshot()) {
          if (!update.pending) continue;
          // A turn in flight pauses at its next tool boundary for it, and goes on after.
          await this.update(update.providerId, true).catch((error: unknown) => {
            this.#core.log('warn', `automatic update of ${update.providerId}: ${error instanceof Error ? error.message : String(error)}`);
          });
        }
      }
    } catch (error) {
      if (this.#closed || this.#core.stopping) return;
      this.#core.log('warn', `checking agent updates: ${error instanceof Error ? error.message : String(error)}`);
    }
    this.#schedule(CHECK_EVERY_MS);
  }

  /** The route this provider updates by on this machine, null when there is none. */
  #targetOf(providerId: ProviderId): Target | null {
    const descriptor = this.#core.providers.get(providerId);
    const summary = this.#core.providers.summary(providerId);
    // A provider turned off is never asked its version and never updated.
    if (descriptor === undefined || summary === undefined || !summary.available || summary.enabled === false) return null;
    if (this.only !== null && !this.only.has(providerId)) return null;
    const profile = profileFor(descriptor);
    if (profile === undefined) return null;
    const command = resolveCommand(profile);
    const managedDir = resolve(this.#core.providers.installs.currentDir(providerId));
    // A release on disk under `current` is what makes the route managed, whatever
    // the install card is doing: an update under way or a failed one still leave it there.
    const runsManaged =
      this.#core.providers.installs.installedVersion(providerId) !== null &&
      command !== null &&
      inside(managedDir, resolve(command.executable));
    if (runsManaged && profile.install !== undefined) return { descriptor, profile, route: 'managed', ...programAt(command.shown, command.shown) };
    // A download in flight belongs to the install card, not to this list.
    if (profile.update !== undefined && command !== null) return { descriptor, profile, route: 'self', ...programAt(programBehindWrappers(command.shown), command.shown) };
    return null;
  }

  async #runCheck(): Promise<HarnessUpdate[]> {
    // Named, read and recorded with no reload under way: one that fails puts back a PATH its provisional copy never ran under.
    const targets = await this.#core.providers.betweenReloads(() => this.#core.providers.list().loaded.map((summary) => this.#targetOf(summary.id))
      .filter((target): target is Target => target !== null));
    for (const id of [...this.#entries.keys()]) {
      // An update under way may have the program gone for a moment: its row stays.
      if (!targets.some((target) => target.descriptor.id === id) && this.#entries.get(id)?.state !== 'updating') this.#entries.delete(id);
    }
    for (const target of targets) {
      const previous = this.#entries.get(target.descriptor.id);
      if (previous?.state === 'updating') continue;
      this.#entries.set(target.descriptor.id, {
        route: target.route,
        ...keptReadings(previous, target),
        state: 'checking',
        message: null,
        checkedAt: previous?.checkedAt ?? null,
        ...copyOf(target),
      });
    }
    this.#emit();
    const queue = [...targets];
    const readNext = async (): Promise<void> => {
      for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
        const id = next.descriptor.id;
        if (this.#entries.get(id)?.state === 'updating') continue;
        const landed = await readingHere(this.#core.providers, () => this.#targetOf(id), (at) => this.#read(at).then((read) => ({ read }), (error: unknown) => ({ error })));
        // The row goes out only while that copy still runs; another reading comes with the next check.
        await this.#core.providers.betweenReloads(() => {
          const previous = this.#entries.get(id);
          if (previous?.state === 'updating') return;
          if (landed === null || !sameCopy(landed[1], this.#targetOf(id))) return void this.#entries.delete(id);
          const [outcome, target] = landed;
          if ('read' in outcome) return void this.#entries.set(id, { route: target.route, ...outcome.read, state: 'idle', message: null, checkedAt: Date.now(), ...copyOf(target) });
          this.#entries.set(id, {
            route: target.route,
            ...keptReadings(previous, target),
            state: 'failed',
            failedPhase: 'check',
            message: outcome.error instanceof Error ? outcome.error.message : String(outcome.error),
            checkedAt: Date.now(),
            ...copyOf(target),
          });
        });
      }
    };
    await Promise.all(Array.from({ length: Math.min(CHECK_PARALLEL, queue.length) }, readNext));
    this.#lastCheckAt = Date.now();
    this.#writeReadings();
    this.#emit();
    return this.#snapshot();
  }

  /** The version the agent prints, throwing when it does not start: the program PATH resolves, `program` run by its path, or that command, asked with the version arguments of `profile` (the one that named it), else of the profile it runs by. */
  async #current(target: Target, program?: string | ResolvedCommand, profile?: OsProfile, holds?: () => boolean): Promise<string> {
    const command = typeof program === 'string' ? { executable: program, prefix: [], shown: program, updateEnv: {} } : program;
    const via = command === undefined ? undefined : { command, label: 'version', holds };
    const current = readVersion(await this.#run(target, profile === undefined ? versionArgs : versionArgs(profile), this.versionTimeoutMs, via));
    if (current === null) throw new Error(`${target.descriptor.name} printed no version`);
    return current;
  }

  /** `maxAgeMs` is how old a publisher's answer may be: a check asks again, a read right after an install need not. */
  async #read(target: Target, maxAgeMs = 0): Promise<{ current: string | null; latest: string | null }> {
    if (target.route === 'managed') {
      // A release that follows its publisher reads it, and nothing runs.
      await this.#freshInstall(target, maxAgeMs);
      return this.#readManaged(target);
    }
    const spec = target.profile.update as ProviderSelfUpdate;
    const current = await this.#current(target);
    let latest: string | null = null;
    // A copy a prefix package manager installed gets that manager's release, whatever the descriptor reads.
    const pkg = prefixPackageOf(target.program);
    if (pkg !== null) latest = await this.#apt.latest(pkg, target.program, maxAgeMs, this.versionTimeoutMs, (...run) => this.#run(target, ...run));
    else if (spec.latestNpm !== undefined) latest = await this.npmLatest(spec.latestNpm);
    else if (spec.latestArgs !== undefined) {
      const output = await this.#run(target, spec.latestArgs, this.versionTimeoutMs);
      const start = output.indexOf('{');
      const end = output.lastIndexOf('}');
      try {
        const parsed = JSON.parse(output.slice(start, end + 1)) as { latestVersion?: unknown };
        if (typeof parsed.latestVersion === 'string') latest = parsed.latestVersion;
      } catch {
        // fall through to the refusal below
      }
      if (latest === null) throw new Error(`${target.descriptor.name} named no latestVersion when asked for updates`);
    }
    return { current, latest };
  }

  /**
   * A managed release is read off disk and the install block: the pin, or the
   * newest release its publisher named. Nothing runs. A release that follows
   * its publisher never offers an older one than it has, which the pin is
   * after a restart until the publisher is read again.
   */
  #readManaged(target: Target): { current: string | null; latest: string | null } {
    const id = target.descriptor.id;
    const current = this.#core.providers.installs.installedVersion(id);
    const install = this.#core.providers.installBlock(id);
    const latest = install?.version ?? null;
    return { current, latest: install !== undefined && upToDate(current, install) ? current : latest };
  }

  /** Runs the agent's program with `args` (or those of the profile it runs by), or with `via` another program in its name (npm installing it): what it printed. */
  async #run(target: Target, args: string[] | ((profile: OsProfile) => string[]), timeoutMs: number, via?: Via, asked = via === undefined): Promise<string> {
    this.#assertOpen();
    // An updater just rewrote the program, or it was never asked its version: a
    // candidate that names a major resolves once the program has answered.
    // The program as installed, a launcher included: an updater reads its install method from what the launcher sets.
    if (via === undefined && resolveCommand(target.profile, true, true) === null) await this.#core.providers.settle(this.versionTimeoutMs).then(() => this.#core.providers.betweenReloads(() => null));
    let label = via?.label ?? (typeof args === 'function' ? '' : args.join(' '));
    // Named and started in one step with no reload under way. `asked` (a program named again, npm's first install): the agent
    // still on and that copy what its descriptor names now, the program started included.
    const spawned = await this.#core.providers.betweenReloads(() => {
      const now = asked ? this.#targetOf(target.descriptor.id) : null, moved = (): Error => new Error(`${target.descriptor.name} no longer runs from the ${target.found} it was asked for: check again`);
      if (asked && !sameCopy(target, now)) throw this.#core.providers.summary(target.descriptor.id)?.enabled === false ? new Error(`${target.descriptor.name} was turned off while the update waited`) : moved();
      const command = via?.command ?? resolveCommand((now ?? target).profile, true, true);
      if (command === null) throw new Error(`${target.descriptor.name} is not on this machine any more`);
      if (via?.holds?.() === false) throw new Error(`${command.shown} no longer leads where it was named for`);
      if (via === undefined && !sameCopy(target, { route: target.route, ...programAt(programBehindWrappers(command.shown), command.shown) })) throw moved();
      const argv = typeof args === 'function' ? args((now ?? target).profile) : args;
      label ||= argv.join(' ');
      return this.#core.procs.spawnPiped(updateThreadId(target.descriptor.id), command.executable, [...command.prefix, ...argv], {
        cwd: this.#core.dataDir,
        env: updaterEnv(programBehindWrappers(command.shown), command.updateEnv, via !== undefined && 'install' in via ? (via as NpmUpdate).install.prefix : undefined),
      });
    });
    spawned.proc.stdin.end();
    const readers = [spawned.proc.stdout.getReader(), spawned.proc.stderr.getReader()] as const;
    let timedOut = false;
    let grace: ReturnType<typeof setTimeout> | undefined;
    const { promise: late, resolve: giveUp } = Promise.withResolvers<'late'>();
    const timer = setTimeout(() => {
      timedOut = true;
      // The whole tree: a launcher's child that inherited the pipes would hold them open.
      // A check and an update of one agent never overlap, so nothing else runs under this id.
      this.#core.procs.killTree(updateThreadId(target.descriptor.id));
      grace = setTimeout(() => giveUp('late'), PIPE_GRACE_MS);
    }, timeoutMs);
    try {
      const ran = await Promise.race([Promise.all([capture(readers[0]), capture(readers[1]), spawned.exited]), late]);
      if (ran === 'late' || timedOut) throw new Error(`${target.descriptor.name} did not answer \`${label}\` within ${Math.round(timeoutMs / 1000)} s`);
      const [stdout, stderr, code] = ran;
      if (code !== 0) {
        const last = failureSummary(stdout, stderr);
        throw new Error(`\`${label}\` exited with ${code}${last === undefined ? '' : `: ${last.slice(0, 300)}`}`);
      }
      return `${stdout}\n${stderr}`;
    } finally {
      clearTimeout(timer);
      clearTimeout(grace);
      // A descendant that outlived the kill keeps the pipe; stop reading it rather than wait on it.
      if (timedOut) for (const reader of readers) void reader.cancel().catch(() => {});
    }
  }

  async #runUpdate(target: Target, before: Entry): Promise<void> {
    const id = target.descriptor.id;
    let said = '', ran = false;
    try {
      // What was asked for may have moved while the update waited (a reload followed a Node manager's new default); read
      // with no reload under way, whose PATH may still be put back. A program that names a major waits for its version.
      const targetNow = (): Promise<Target | null> => this.#core.providers.betweenReloads(() => this.#targetOf(id));
      const now = (await targetNow()) ?? (await this.#core.providers.settle(this.versionTimeoutMs).then(targetNow));
      if (now === null) throw new Error(this.#core.providers.summary(id)?.enabled === false ? `${target.descriptor.name} was turned off while the update waited` : `${target.descriptor.name} is no longer found where the update was asked for (${target.program}): check again`);
      if (!sameCopy(target, now)) throw new Error(`${target.descriptor.name} now runs from ${now.found}, not the ${target.found} the update was asked for: check again`);
      assertOneCopy(target.descriptor.name, now);
      // The same copy, maybe reached by another path now (a link of the user's repointed): what runs is built from now's.
      target = now;
      const pkg = target.route === 'self' ? prefixPackageOf(target.program) : null;
      if (target.route === 'managed') await this.#runManaged(target);
      else if (pkg !== null) said = await this.#apt.upgrade(pkg, target.program, this.versionTimeoutMs, this.updateTimeoutMs, (...run) => this.#run(target, ...run));
      else {
        const spec = target.profile.update as ProviderSelfUpdate;
        const standalone = standaloneRelease(target.found, target.profile);
        if (standalone !== null) said = await this.#runStandalone(target, before, standalone);
        else {
          assertNpmWritable(target.descriptor.name, target.found);
          const npm = npmUpdate(target.found, spec.latestNpm, before.latest, this.npmCli());
          said = npm === null ? await this.#run(target, spec.args, this.updateTimeoutMs) : await this.#runNpm(target, before, npm);
        }
      }
      // The new release may list other models: its lists go before anything waits on a registry (a managed one's as it landed).
      ran = true;
      if (target.route !== 'managed') forgetReleaseCatalogs(this.#core, id);
      // What runs now (an updater may have moved it, a reload replaced the agent), read and named as one ({@link readingNow}),
      // nothing started when no copy runs any more (turned off, removed); another copy's reading goes in with no failure.
      const landed = await readingNow(this.#core.providers, this.versionTimeoutMs, () => this.#targetOf(id), (at) => this.#read(at, INSTALL_LATEST_MAX_AGE_MS));
      if (landed === null) throw new Error(goneDuring(target.descriptor.name, this.#core.providers.summary(id)?.enabled));
      const [read, after] = landed;
      if (this.#closed || this.#core.stopping) return;
      const same = sameCopy(target, after);
      const stuck = same && target.route === 'self' && before.current !== null && read.current === before.current && this.#newer({ ...before, ...read });
      const reason = stuck ? stuckReason(said) : undefined;
      // An updater that checks by itself and exits cleanly has just named its newest release: the one it now reports.
      // Without this the row would offer the same run again, as if nothing had happened.
      const confirmed = same && target.route === 'self' && read.latest === null ? { ...read, latest: read.current } : read;
      // Recorded in the step that checks that copy still runs, as a check's reading is: a reload since may have named another.
      const recorded = await this.#core.providers.betweenReloads(() => sameCopy(after, this.#targetOf(id)) && Boolean(this.#entries.set(id, {
        route: after.route,
        ...confirmed,
        state: stuck ? 'failed' : 'idle',
        ...(stuck ? { failedPhase: 'install' as const } : {}),
        message: stuck ? `${target.descriptor.name} ran its updater and still reports ${read.current}${reason === undefined ? '' : `: ${reason}`}` : null,
        checkedAt: Date.now(),
        ...copyOf(after),
      })));
      if (!recorded) throw new Error(`${target.descriptor.name} was updated, but another copy runs now: check again`);
      forgetWhich(); recheckVersions();
      // The list that goes out names the program as it stands after the update, under the setup the clients were told of.
      await this.#core.providers.settle(this.versionTimeoutMs);
      if (this.#closed || this.#core.stopping) return;
      await this.#core.providers.betweenReloads(() => this.#core.bus.emit('providers.updated', this.#core.providers.list()));
    } catch (error) {
      const undone = error instanceof UpdateUndone ? { current: error.current } : {};
      // A failed updater may still have replaced the program; an npm release undone dropped them as it settled, a managed one as it landed.
      if (!ran && target.route !== 'managed' && !(error instanceof UpdateUndone)) forgetReleaseCatalogs(this.#core, id);
      this.#entries.set(id, { ...before, ...undone, state: 'failed', failedPhase: 'install', message: error instanceof Error ? error.message : String(error), checkedAt: Date.now(), ...copyOf(target) });
    }
    this.#writeReadings();
    this.#emit();
  }

  /** npm's install, the release that ran before put back when the new one no longer starts ({@link installKeepingStart}). */
  async #runNpm(target: Target, before: Entry, npm: NpmUpdate): Promise<string> {
    const id = target.descriptor.id;
    const install = (via: NpmUpdate): Promise<string> => runNpmUpdate(via, () => this.#run(target, via.args, this.updateTimeoutMs, via, via === npm), () => this.#core.procs.waitForExit(updateThreadId(id), undefined, { native: true, stops: true }));
    return installKeepingStart(npm, before.current, target.descriptor.name, {
      starts: (command, profile, holds) => this.#current(target, command, profile, holds),
      profile: target.profile, now: () => { const now = this.#core.providers.get(id); return (now && profileFor(now)) ?? target.profile; }, install, betweenReloads: (read) => this.#core.providers.betweenReloads(read), gone: () => (this.#core.providers.summary(id)?.enabled !== true ? goneDuring(target.descriptor.name, this.#core.providers.summary(id)?.enabled) : null),
      broken: () => this.#skipBroken(id, npm.version), settled: () => this.#settleUndone(id),
    });
  }

  /** The newest release put in place of a copy no installer owns ({@link replaceStandalone}), skipped once it does not start here. */
  async #runStandalone(target: Target, before: Entry, release: StandaloneRelease): Promise<string> {
    const id = target.descriptor.id;
    const installs = this.#core.providers.installs;
    // An update asked for with no reading of the newest release reads it now.
    const version = before.latest ?? await this.npmLatest(release.latestNpm);
    return replaceStandalone({
      name: target.descriptor.name, program: target.program, version, pkg: release.pkg, member: release.member, registry: this.npmRegistry,
      stageDir: join(providerAgentDir(this.#core.dataDir, id), 'standalone'), dataDir: this.#core.dataDir, user: whoRuns(),
      signal: AbortSignal.any([this.#stop.signal, AbortSignal.timeout(this.updateTimeoutMs)]), idleMs: STANDALONE_IDLE_MS,
      // The file under the program's path changed: what was read of it before no longer counts.
      starts: () => this.#core.providers.betweenReloads(() => { forgetWhich(); recheckVersions(); return this.#current(target, startOf(target.program, target.profile)); }),
      unleased: (timeoutMs) => installs.whenUnleased(id, timeoutMs), leases: () => installs.leaseCount(id), leaseWaitMs: this.standaloneWaitMs,
      broken: () => this.#skipBroken(id, version), settled: () => this.#settleUndone(id), log: (level, message) => this.#core.log(level, message),
    });
  }

  /** A release that did not start here is skipped until a newer one. */
  #skipBroken(id: ProviderId, version: string): void {
    this.#skips[id] = version;
    writeSkips(this.#core.dataDir, this.#skips);
  }

  /** A release undone left the program back or gone for good: clients list it as it stands. */
  async #settleUndone(id: ProviderId): Promise<void> {
    forgetReleaseCatalogs(this.#core, id);
    await this.#core.providers.settle(this.versionTimeoutMs);
    if (this.#closed || this.#core.stopping) return;
    await this.#core.providers.betweenReloads(() => this.#core.bus.emit('providers.updated', this.#core.providers.list()));
  }

  /**
   * The install block's own download, waited on for as long as it takes: its
   * card shows the progress meanwhile, and the download fails by itself once
   * the connection stays dead. A download the install card already started is
   * joined rather than refused as already running; when it lands an older
   * release than the publisher now names, that one is fetched after it.
   */
  async #runManaged(target: Target): Promise<void> {
    const id = target.descriptor.id;
    const installs = this.#core.providers.installs;
    const settled = async (done: ReturnType<typeof installs.whenDone>): Promise<void> => {
      const result = await done;
      if (result === null || result.outcome === 'cancelled') throw new Error('the download was cancelled');
      if (result.state.state === 'failed') throw new Error(result.state.message);
    };
    const joined = installs.whenDone(id);
    if (joined !== null) await settled(joined);
    const install = await this.#freshInstall(target, INSTALL_LATEST_MAX_AGE_MS);
    if (install === undefined) throw new Error(`${target.descriptor.name} has nothing for Boite to install on this platform`);
    // Nothing to fetch: the joined download landed it, or the publisher names what is on disk.
    if (upToDate(installs.installedVersion(id), install)) return;
    if (installs.whenDone(id) === null) installs.start(id, install);
    await settled(installs.whenDone(id));
  }

  #freshInstall(target: Target, maxAgeMs: number): Promise<ProviderInstall | undefined> {
    return this.#core.providers.freshInstallBlock(target.descriptor.id, (level, message) => this.#core.log(level, message), maxAgeMs);
  }

  /**
   * An install that lands from the install card moves the managed release
   * too: the row is read again at once rather than offering, until the next
   * check, an update that is already on disk.
   */
  #installSettled(outcome: InstallOutcome): void {
    const entry = this.#entries.get(outcome.providerId);
    if (this.#closed || outcome.outcome !== 'installed' || entry?.route !== 'managed' || entry.state === 'updating') return;
    const target = this.#targetOf(outcome.providerId);
    if (target?.route !== 'managed') return;
    void this.#read(target, INSTALL_LATEST_MAX_AGE_MS).then((read) => {
      if (this.#entries.get(outcome.providerId)?.state === 'updating') return;
      this.#put(outcome.providerId, { ...entry, ...read, state: 'idle', message: null, checkedAt: Date.now() });
      this.#writeReadings();
    }).catch((error: unknown) => {
      this.#core.log('warn', `reading ${outcome.providerId} after its install: ${error instanceof Error ? error.message : String(error)}`);
    });
  }

  /** The threads whose turn of this provider is running, a paused one included. */
  #runningThreads(providerId: ProviderId): ThreadId[] {
    const threads = new Set<ThreadId>();
    for (const turn of this.#core.journal.unfinishedTurns()) {
      if (turn.status !== 'running') continue;
      const owner = turn.execution?.providerId ?? this.#core.journal.getThread(turn.threadId)?.providerId;
      if (owner === providerId) threads.add(turn.threadId);
    }
    return [...threads];
  }

  /**
   * What the updater waits for: the running turns of this provider that have
   * not paused, and, until the update is forced, the agents at rest whose
   * background work still runs.
   */
  #waitingFor(providerId: ProviderId, drain: Drain): number {
    const turns = this.#runningThreads(providerId).filter((threadId) => !this.#core.threads.runner.isPaused(threadId)).length;
    return turns + (drain.forced ? 0 : backgroundHolders(this.#core, providerId).size);
  }

  #advanceAll(): void {
    for (const id of [...this.#drains.keys()]) this.#advance(id);
  }

  /** Starts the updater once no turn of the provider runs unpaused and no background work holds it, or says how many it still waits for. */
  #advance(providerId: ProviderId): void {
    const drain = this.#drains.get(providerId);
    if (drain === undefined || drain.phase === 'run' || this.#closed) return;
    // The background work ended or stopped holding the update: the turns in flight pause for it now.
    if (drain.phase === 'background' && (drain.forced || backgroundHolders(this.#core, providerId).size === 0)) {
      drain.phase = 'pause';
      for (const threadId of this.#runningThreads(providerId)) this.#core.threads.runner.requestPause(threadId, providerId);
    }
    const waiting = this.#waitingFor(providerId, drain);
    if (waiting > 0) {
      if (waiting !== drain.waitingFor) {
        logUpdate(this.#core, providerId, 'waiting', { running: waiting });
        drain.waitingFor = waiting;
        this.#emit();
      }
      return;
    }
    drain.phase = 'run';
    drain.waitingFor = 0;
    if (drain.limit !== null) clearTimeout(drain.limit);
    if (drain.bound !== null) clearTimeout(drain.bound);
    drain.limit = null;
    drain.bound = null;
    // What the release below ends in the background, and whose agents are resumed on the new version.
    drain.cut = backgroundHolders(this.#core, providerId);
    // A running program cannot be replaced, and a warm session is one: a paused turn's included.
    for (const thread of this.#core.journal.listThreads()) {
      if (thread.providerId === providerId) this.#core.threads.releaseAgent(thread.id);
    }
    // Planned now rather than after the updater, so a Stop meanwhile cancels the resume and a crash keeps it.
    resumeCut(this.#core, drain.cut, drain.target.descriptor.name);
    this.#emit();
    const updateAt = logUpdate(this.#core, providerId, 'started', { from: drain.before.current });
    void this.#runUpdate(drain.target, drain.before)
      // A shutdown leaves the entry mid-update: no finish happened to log.
      .then(() => {
        if (this.#closed || this.#core.stopping) return;
        const entry = this.#entries.get(providerId);
        // A failure says why in the log too: the row's message is gone at the next check.
        logUpdate(this.#core, providerId, 'finished', { from: drain.before.current, to: entry?.current ?? null, state: entry?.state ?? null, ...(entry?.state === 'failed' ? { reason: entry.message } : {}) }, updateAt);
      })
      .catch((error: unknown) => {
        this.#core.log('error', `updating ${providerId}: ${error instanceof Error ? error.message : String(error)}`);
      })
      .finally(() => {
        if (this.#drains.get(providerId) !== drain) return;
        this.#drains.delete(providerId);
        const entry = this.#entries.get(providerId);
        drain.resume.resolve(this.#closed || this.#core.stopping ? null
          : resumeAfterUpdate(drain.target.descriptor.name, drain.before.current, entry?.current ?? null, entry?.state === 'failed'));
        // The turns queued while the updater ran start now, on the new version.
        if (!this.#closed && !this.#core.stopping) this.#core.scheduler.retry();
      });
  }

  /**
   * The background limit passed, or the owner asked by hand: work still
   * running stops holding the update, and its agents are resumed after it.
   */
  #force(providerId: ProviderId, byHand = false): void {
    const drain = this.#drains.get(providerId);
    if (drain === undefined || drain.phase === 'run') return;
    if (drain.bound !== null) clearTimeout(drain.bound);
    drain.bound = null;
    drain.forced = true;
    const why = byHand ? 'asked by hand' : `background work still running after ${Math.round(this.backgroundLimitMs / 60000)} min`;
    this.#core.log('info', `${drain.target.descriptor.name}: ${why}; the update goes on and resumes those agents after it`);
    this.#advance(providerId);
  }

  /**
   * The pause limit passed with turns still inside a tool call: the paused
   * ones go on, and the update waits for none of the agent's turns to run.
   */
  #postpone(providerId: ProviderId): void {
    const drain = this.#drains.get(providerId);
    if (drain === undefined || drain.phase !== 'pause') return;
    drain.limit = null;
    drain.phase = 'idle';
    for (const threadId of this.#runningThreads(providerId)) this.#core.threads.runner.cancelPause(threadId);
    const name = drain.target.descriptor.name;
    const waiting = drain.resume;
    drain.resume = Promise.withResolvers();
    this.#core.log('info', `${name}: turns still in a tool call after ${Math.round(this.pauseLimitMs / 60000)} min; the paused ones go on and the update waits for an idle moment`);
    waiting.resolve(resumePostponed(name));
    this.#advance(providerId);
  }

  /** True while any turn of any agent is queued, running or waiting. */
  #anyBusy(): boolean {
    return this.#core.journal.unfinishedTurns().length > 0 ||
      this.#core.journal.hasThreadsWithStatus(ACTIVE_THREAD_STATUSES);
  }

  #newer(entry: Pick<Entry, 'route' | 'current' | 'latest'>): boolean {
    if (entry.current === null || entry.latest === null) return false;
    // A managed release is whatever this Boite pins, newer or not.
    return entry.route === 'managed' ? entry.current !== entry.latest : compareVersions(entry.latest, entry.current) > 0;
  }

  #put(providerId: ProviderId, entry: Entry): void {
    this.#entries.set(providerId, entry);
    this.#emit();
  }

  #describe(providerId: ProviderId): HarnessUpdate | null {
    const entry = this.#entries.get(providerId);
    const descriptor = this.#core.providers.get(providerId);
    if (entry === undefined || descriptor === undefined) return null;
    const skipped = this.#skips[providerId] ?? null;
    return {
      providerId,
      name: descriptor.name,
      route: entry.route,
      current: entry.current,
      latest: entry.latest,
      pending: entry.state !== 'updating' && entry.state !== 'checking' && this.#newer(entry) && skipped !== entry.latest,
      skipped,
      state: entry.state,
      message: entry.message,
      ...(entry.state === 'failed' && entry.failedPhase ? { failedPhase: entry.failedPhase } : {}),
      checkedAt: entry.checkedAt,
      ...(entry.state === 'updating' ? { waitingFor: this.#drains.get(providerId)?.waitingFor ?? 0 } : {}),
    };
  }

  #snapshot(): HarnessUpdate[] {
    return [...this.#entries.keys()]
      .map((id) => this.#describe(id))
      .filter((update): update is HarnessUpdate => update !== null)
      .sort((a, b) => a.name.localeCompare(b.name));
  }

  #emit(): void {
    if (this.#closed || this.#core.stopping) return;
    this.#core.bus.emit('providers.updatesChanged', this.#snapshot());
  }

  #assertOpen(): void {
    if (this.#closed || this.#core.stopping) throw refused('the core is stopping; agent updates are closed');
  }

  #writeReadings(): void {
    if (this.#closed || this.#core.stopping) return;
    writeReadings(this.#core.dataDir, this.#entries, this.#lastCheckAt, (level, message) => this.#core.log(level, message));
  }
}
