import { errorText } from './errors';
import { strings } from './strings';
import { updateStale } from './update-freshness';
import { desktopShell, MOBILE_BUILD } from './shell-platform';
import { writeChoices, writeChoicesBeforeEnd } from './choices-file';
import { androidBackend, androidUpdater, NIGHTLY_CONSENT_MISSING } from './app-update-android';

export { NIGHTLY_CONSENT_MISSING };

export type UpdateChannel = 'stable' | 'nightly';

export type UpdatePhase =
  | 'idle'
  | 'checking'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'waiting'
  | 'installing'
  | 'current'
  /** A release was found that cannot read the data this build wrote: it is not offered. */
  | 'blocked'
  | 'error';

/**
 * The automatic move of an app that followed Nightly without consent to
 * Release (`moved-to-release.json`). It stays once seen, so a list of
 * messages can show it as read.
 */
export interface MovedToRelease {
  /** When the move happened, ISO 8601. */
  at: string;
  /** The build that moved. */
  from: string;
  seen: boolean;
}

export interface UpdateSnapshot {
  phase: UpdatePhase;
  currentVersion: string;
  currentChannel: UpdateChannel;
  channel: UpdateChannel;
  version: string | null;
  notes: string | null;
  publishedAt: string | null;
  received: number;
  total: number | null;
  error: string | null;
  supported: boolean;
  /** Absent from shells older than the move, which is the same as null. */
  movedToRelease?: MovedToRelease | null;
}

export interface AppUpdateBackend {
  status(): Promise<UpdateSnapshot>;
  /**
   * `force` is the owner asking: the shell otherwise reuses an answer of the
   * last few minutes and waits out GitHub's rate limit. `consent` is the
   * owner's confirmation of Switch to Nightly?: a Nightly check without it,
   * before any was recorded, is refused.
   */
  check(channel: UpdateChannel, force?: boolean, consent?: boolean): Promise<UpdateSnapshot>;
  download(): Promise<UpdateSnapshot>;
  install(): Promise<void>;
  /**
   * The automatic install: only while the window is in the tray and the core
   * grants an idle stop. False when it is not the moment; the release stays ready.
   */
  installQuietly?(): Promise<boolean>;
  cancelInstall?(): Promise<boolean>;
  /** Marks the notice of the move to Release as seen; the marker stays. */
  markMovedSeen?(): Promise<UpdateSnapshot>;
  /** `install` only opens a package the owner installs by hand (Android): nothing installs by itself. */
  opensPackage?: boolean;
  listen(handler: (snapshot: UpdateSnapshot) => void): Promise<() => void>;
}

export interface UpdateClock {
  setTimeout(callback: () => void, delay: number): unknown;
  clearTimeout(handle: unknown): void;
  setInterval(callback: () => void, delay: number): unknown;
  clearInterval(handle: unknown): void;
}

export interface AppUpdateTestFixture {
  snapshot: UpdateSnapshot;
  checks?: Partial<Record<UpdateChannel, UpdateSnapshot>>;
  download?: UpdateSnapshot;
  waitForIdle?: boolean;
  /** Whether the owner already confirmed Nightly; a Nightly check without consent is refused otherwise. */
  nightlyConsent?: boolean;
}

const FIRST_CHECK_MS = 8_000;
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1_000;
const DISMISSED_UPDATE_KEY = 'boite.app-update-dismissed';

function readDismissedUpdate(): string | null {
  try { return window.localStorage.getItem(DISMISSED_UPDATE_KEY); }
  catch { return null; }
}

const idleSnapshot: UpdateSnapshot = {
  phase: 'idle',
  currentVersion: '',
  currentChannel: 'stable',
  channel: 'stable',
  version: null,
  notes: null,
  publishedAt: null,
  received: 0,
  total: null,
  error: null,
  supported: false
};

const systemClock: UpdateClock = {
  setTimeout: (callback, delay) => window.setTimeout(callback, delay),
  clearTimeout: (handle) => window.clearTimeout(handle as number),
  setInterval: (callback, delay) => window.setInterval(callback, delay),
  clearInterval: (handle) => window.clearInterval(handle as number)
};

function tauriBackend(): AppUpdateBackend {
  const invoke = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
    const api = await import('@tauri-apps/api/core');
    return api.invoke<T>(command, args);
  };
  // The version that starts next may be the one that reads the copy.
  let copied = Promise.resolve();
  const afterCopy = <T>(command: string): Promise<T> => (copied = writeChoicesBeforeEnd()).then(() => invoke<T>(command));
  return {
    status: () => invoke<UpdateSnapshot>('app_update_status'),
    check: (channel, force = false, consent = false) => invoke<UpdateSnapshot>('app_update_check', { channel, force, consent }),
    download: () => invoke<UpdateSnapshot>('app_update_download'),
    install: () => afterCopy<void>('app_update_install'),
    installQuietly: () => afterCopy<boolean>('app_update_install_quietly'),
    // Pressed during the copy, it follows the install that it stops: alone, it would find nothing to stop.
    cancelInstall: () => copied.then(() => invoke<boolean>('app_update_cancel_install')),
    markMovedSeen: () => invoke<UpdateSnapshot>('app_update_moved_seen'),
    listen: async (handler) => {
      const { listen } = await import('@tauri-apps/api/event');
      return listen<UpdateSnapshot>('app-update', (event) => {
        // It may have waited for a long time since: what was chosen meanwhile goes too.
        if (event.payload.phase === 'installing') void writeChoices();
        handler(event.payload);
      });
    }
  };
}

function testBackend(fixture: AppUpdateTestFixture): AppUpdateBackend {
  let current = fixture.snapshot;
  let consented = fixture.nightlyConsent ?? fixture.snapshot.channel === 'nightly';
  let finishInstall: (() => void) | undefined;
  const handlers = new Set<(snapshot: UpdateSnapshot) => void>();
  const publish = (snapshot: UpdateSnapshot): UpdateSnapshot => {
    current = snapshot;
    for (const handler of handlers) handler(snapshot);
    return snapshot;
  };
  return {
    status: async () => current,
    // The shell's rule: Nightly once confirmed, and Release withdraws the confirmation.
    check: async (channel, _force, consent = false) => {
      if (channel === 'nightly' && !consent && !consented) throw new Error(NIGHTLY_CONSENT_MISSING);
      consented = channel === 'nightly';
      return publish({ ...(fixture.checks?.[channel] ?? { ...current, phase: 'current', channel, version: null, notes: null, publishedAt: null, error: null }),
        movedToRelease: current.movedToRelease ?? null });
    },
    download: async () => publish(fixture.download ?? {
      ...current,
      phase: 'ready',
      received: current.total ?? current.received,
      error: null
    }),
    install: async () => {
      if (fixture.waitForIdle || fixture.snapshot.phase === 'waiting') {
        publish({ ...current, phase: 'waiting', error: null });
        await new Promise<void>((resolve) => { finishInstall = resolve; });
      } else {
        publish({ ...current, phase: 'installing', error: null });
      }
    },
    installQuietly: async () => {
      if (fixture.waitForIdle) return false;
      publish({ ...current, phase: 'installing', error: null });
      return true;
    },
    cancelInstall: async () => {
      if (current.phase !== 'waiting') return false;
      publish({ ...current, phase: 'ready', error: null });
      finishInstall?.();
      finishInstall = undefined;
      return true;
    },
    markMovedSeen: async () => (current = { ...current, movedToRelease: current.movedToRelease ? { ...current.movedToRelease, seen: true } : null }),
    listen: async (handler) => {
      handlers.add(handler);
      return () => handlers.delete(handler);
    }
  };
}

function queryFixture(): AppUpdateTestFixture | undefined {
  const query = new URLSearchParams(window.location.search);
  if (!import.meta.env.DEV || query.get('fake') !== '1') return undefined;
  if (window.__BOITE_APP_UPDATE_TEST__) return window.__BOITE_APP_UPDATE_TEST__;
  const phase = query.get('appUpdate');
  if (!['checking', 'available', 'ready', 'waiting', 'downloading', 'error', 'current', 'blocked'].includes(phase ?? '')) return undefined;
  const channel: UpdateChannel = query.get('appUpdateChannel') === 'nightly' ? 'nightly' : 'stable';
  const currentChannel: UpdateChannel = query.get('appUpdateCurrentChannel') === 'nightly' ? 'nightly' : 'stable';
  // A running check has found nothing yet: the shell clears the offer when it starts one.
  const offered = phase !== 'checking' && phase !== 'current';
  // `appUpdateMoved=1`: this app was moved from Nightly to Release, and the notice is not seen yet.
  const movedToRelease = query.get('appUpdateMoved') === '1'
    ? { at: '2026-12-03T09:00:00Z', from: '2.0.0-nightly.7', seen: false } : null;
  const snapshot: UpdateSnapshot = {
    phase: phase as UpdatePhase,
    currentVersion: currentChannel === 'nightly' ? '2.0.0-nightly.7' : '2.0.0-beta.1',
    currentChannel,
    channel,
    version: !offered ? null : channel === 'nightly' ? '2.0.0-nightly.8' : '2.0.0-beta.2',
    notes: offered ? '## What changed\n\n- Faster startup\n- More reliable desktop updates' : null,
    publishedAt: offered ? '2026-09-22T12:00:00Z' : null,
    received: phase === 'downloading' ? 38_000_000 : 0,
    total: phase === 'downloading' ? 100_000_000 : null,
    error: phase === 'error' ? 'The release server did not answer.' : null,
    supported: true,
    movedToRelease
  };
  // From a nightly, Release finds an older stable build; `appUpdateRelease=blocked`
  // makes it one that cannot read this nightly's data.
  const release = query.get('appUpdateRelease') === 'blocked' ? 'blocked' : 'available';
  const checks = currentChannel === 'nightly' ? { stable: {
    ...snapshot, phase: release, channel: 'stable', version: '2.0.0-beta.2', received: 0, total: null, error: null,
    notes: '## What changed\n\n- The first stable release', publishedAt: '2026-09-22T12:00:00Z'
  } satisfies UpdateSnapshot } : undefined;
  // `appUpdateConsent=1`: the owner already confirmed Nightly once.
  return { snapshot, checks, nightlyConsent: query.get('appUpdateConsent') === '1' || channel === 'nightly' };
}

const fixture = queryFixture();

/** True for the native window, plus the explicit fake harness used by visual tests. */
export function showAppUpdateUi(): boolean {
  return desktopShell() || androidApp() || fixture !== undefined;
}

/** The native updater of this app: the desktop shell's, or the Android app's own. */
function nativeBackend(): AppUpdateBackend {
  // `MOBILE_BUILD` is constant: the desktop and web builds leave the Android updater out.
  const android = MOBILE_BUILD ? androidUpdater() : null;
  return MOBILE_BUILD && android ? androidBackend(android) : tauriBackend();
}

/** The Android app with its updater; always false outside the mobile build. */
export function androidApp(): boolean {
  return MOBILE_BUILD && androidUpdater() !== null;
}

/**
 * Window update state is separate from the active core Store. The desktop can
 * be looking at another machine while its own shell downloads an update.
 */
export class AppUpdater {
  snapshot = $state.raw<UpdateSnapshot>({ ...idleSnapshot });
  lastCheckedAt = $state<number | null>(null);
  cancelling = $state(false);
  /** The failure behind the words this window put in `snapshot.error`, read again in `errorShown`. */
  #failure = $state.raw<{ raw: unknown; text: string } | null>(null);
  /**
   * `snapshot.error` in the language the page speaks now: a failure this
   * window worded is worded again, so a language switch reaches it, and the
   * desktop app's own English refusal is worded at render too.
   */
  get errorShown(): string | null {
    const failure = this.#failure;
    if (failure && this.snapshot.error === failure.text) return errorText(failure.raw);
    return this.snapshot.error === null ? null : errorText(this.snapshot.error);
  }
  #worded(error: unknown): string {
    const text = errorText(error);
    this.#failure = { raw: error, text };
    return text;
  }
  /** This computer's `autoInstallUpdates`, kept current by App: the timer's release installs by itself. */
  autoInstall = $state(false);
  #dismissedUpdate = $state<string | null>(readDismissedUpdate());

  #backend: AppUpdateBackend;
  #clock: UpdateClock;
  #isShell: () => boolean;
  #started = false;
  #generation = 0;
  #unlisten: (() => void) | null = null;
  #firstCheck: unknown = null;
  #interval: unknown = null;
  #active: Promise<void> | null = null;
  /** The next check, whether the owner asked for it (`checkNow`) and confirmed Nightly (`switchChannel`). */
  #pendingCheck: { channel: UpdateChannel; force: boolean; consent: boolean } | null = null;
  /** The notice of the move was dismissed here: a snapshot sent before the shell saved it cannot bring it back. */
  #movedSeen = $state(false);
  #downloadRequested = false;
  /** `finishMove` under way: the start and the timer never run two at once. */
  #moveRun: Promise<boolean> | null = null;

  constructor(
    backend: AppUpdateBackend = tauriBackend(),
    clock: UpdateClock = systemClock,
    isShell: () => boolean = () => desktopShell() || androidApp()
  ) {
    this.#backend = backend;
    this.#clock = clock;
    this.#isShell = isShell;
  }

  get ready(): boolean {
    return this.snapshot.supported && this.snapshot.phase === 'ready';
  }
  get hasUpdate(): boolean {
    return this.snapshot.supported && this.snapshot.version !== null
      && ['available', 'downloading', 'ready', 'waiting', 'installing', 'error'].includes(this.snapshot.phase);
  }

  get announceReady(): boolean {
    return this.ready && this.#dismissedUpdate !== this.#offerKey;
  }

  get #offerKey(): string {
    return `${this.snapshot.channel}:${this.snapshot.version}`;
  }

  dismiss(): void {
    if (!this.ready) return;
    this.#dismissedUpdate = this.#offerKey;
    try { window.localStorage.setItem(DISMISSED_UPDATE_KEY, this.#dismissedUpdate); }
    catch { /* Keep the dismissal for this session when storage is unavailable. */ }
  }

  /**
   * The move from Nightly to Release, while its notice is not seen: the
   * updates card shows it and opens for it once. Another component can read
   * `snapshot.movedToRelease` for the move itself, seen or not.
   */
  get movedNotice(): MovedToRelease | null {
    const moved = this.snapshot.movedToRelease ?? null;
    return moved && !moved.seen && !this.#movedSeen ? moved : null;
  }

  /** The owner dismissed the notice or acted on the card that showed it. */
  async markMovedSeen(): Promise<void> {
    if (!this.movedNotice) return;
    this.#movedSeen = true;
    const generation = this.#generation;
    try {
      const next = await this.#backend.markMovedSeen?.();
      if (next && generation === this.#generation) this.snapshot = { ...this.snapshot, movedToRelease: next.movedToRelease ?? null };
    } catch {
      // The shell shows it again at the next start; dismissed here it stays dismissed.
    }
  }

  get busy(): boolean {
    return ['checking', 'downloading', 'waiting', 'installing'].includes(this.snapshot.phase);
  }

  /** Start once from App after mount. The returned function owns every timer and listener. */
  start(): () => void {
    if (this.#started || !this.#isShell()) return () => undefined;
    this.#started = true;
    const generation = ++this.#generation;

    void this.#backend.listen((snapshot) => {
      if (generation !== this.#generation) return;
      this.#apply(snapshot);
    }).then((unlisten) => {
      if (generation !== this.#generation) unlisten();
      else this.#unlisten = unlisten;
    }).catch((error) => this.#fail(error, generation));

    this.#run(generation, () => this.#backend.status(), false);
    void this.finishMove();
    this.#firstCheck = this.#clock.setTimeout(() => {
      this.#firstCheck = null;
      this.#scheduledCheck();
      this.#interval = this.#clock.setInterval(() => this.#scheduledCheck(), CHECK_INTERVAL_MS);
    }, FIRST_CHECK_MS);

    return () => this.stop();
  }

  stop(): void {
    if (!this.#started) return;
    this.#started = false;
    this.#generation += 1;
    this.#unlisten?.();
    this.#unlisten = null;
    if (this.#firstCheck !== null) this.#clock.clearTimeout(this.#firstCheck);
    if (this.#interval !== null) this.#clock.clearInterval(this.#interval);
    this.#firstCheck = null;
    this.#interval = null;
    this.#pendingCheck = null;
    this.#downloadRequested = false;
    this.#active = null;
    this.cancelling = false;
  }

  check(channel: UpdateChannel = this.snapshot.channel): void {
    this.#queueCheck(channel, false);
  }

  /** The owner's Check for updates or channel choice: asks GitHub even right after another check. */
  checkNow(channel: UpdateChannel = this.snapshot.channel): void {
    this.#queueCheck(channel, true);
  }

  /**
   * The owner picked a channel. Checks it now and, when that brings a build of
   * the other channel, downloads it at once: the card's next button restarts
   * into it. The Android app has nothing to download ahead: its Update button
   * opens the APK. Nightly needs `consent`, the confirmed Switch to Nightly?
   * dialog, unless the owner already gave it; Release asks nothing.
   */
  async switchChannel(channel: UpdateChannel, consent = false): Promise<void> {
    if (channel === this.snapshot.channel) return;
    this.#queueCheck(channel, true, consent && channel === 'nightly');
    await this.settled();
    const { phase, channel: checked, currentChannel } = this.snapshot;
    if (phase === 'available' && checked === channel && currentChannel !== channel && !androidApp()) this.download();
  }

  #queueCheck(channel: UpdateChannel, force: boolean, consent = false): void {
    if (!this.snapshot.supported || ['waiting', 'installing'].includes(this.snapshot.phase)) return;
    const queued = this.#pendingCheck;
    this.#pendingCheck = { channel, force: force || queued?.force === true, consent: consent || (queued?.consent === true && queued.channel === channel) };
    this.#pump(this.#generation);
  }

  /**
   * The window is shown again: checks now when the last check is stale,
   * rather than waiting up to six hours for the timer. Before the first
   * check the startup timer still decides.
   */
  checkIfStale(now = Date.now()): void {
    if (!this.#started || this.#firstCheck !== null || this.lastCheckedAt === null || !updateStale(this.lastCheckedAt, now)) return;
    this.#scheduledCheck();
  }

  download(): void {
    if (!this.snapshot.supported || this.snapshot.phase !== 'available') return;
    this.#downloadRequested = true;
    this.#pump(this.#generation);
  }

  install(): void {
    if (!this.ready || this.#active) return;
    const generation = this.#generation;
    const offered = this.snapshot;
    this.#pendingCheck = null;
    this.#downloadRequested = false;
    this.snapshot = { ...this.snapshot, phase: 'waiting', error: null };
    this.#active = this.#backend.install()
      .catch((error) => this.#installFailed(error, generation, offered))
      .finally(() => {
        if (generation !== this.#generation) return;
        this.#active = null;
        this.#pump(generation);
      });
  }

  /**
   * Brings the offered release to `ready`: checks again after a failure,
   * downloads it when it is only available, and waits for both. Resolves
   * whether it is ready to install.
   */
  async prepare(): Promise<boolean> {
    if (!this.snapshot.supported || ['waiting', 'installing'].includes(this.snapshot.phase)) return false;
    if (['idle', 'current', 'error'].includes(this.snapshot.phase)) {
      this.check();
      await this.settled();
    }
    // A check the timer started is still on its way: what it finds decides.
    await this.settled();
    if (this.snapshot.phase === 'available') this.download();
    await this.settled();
    return this.ready;
  }

  /**
   * Installs `version` without asking here: the owner asked from another
   * machine of the group, where nobody here can answer a dialog. Nothing
   * happens unless it is the release this window offers. Resolves whether the
   * install started.
   */
  async installRequested(version: string): Promise<boolean> {
    if (!this.snapshot.supported || this.snapshot.version !== version) return false;
    if (['waiting', 'installing'].includes(this.snapshot.phase)) return true;
    if (!await this.prepare() || this.snapshot.version !== version) return false;
    this.install();
    return true;
  }

  /** Cancellation must reach native code while the install invocation is pending. */
  async cancelInstall(): Promise<boolean> {
    if (this.snapshot.phase !== 'waiting' || this.cancelling || !this.#backend.cancelInstall) return false;
    const generation = this.#generation;
    this.cancelling = true;
    try {
      return await this.#backend.cancelInstall();
    } catch (error) {
      if (generation === this.#generation) this.snapshot = { ...this.snapshot, error: this.#worded(error) };
      return false;
    } finally {
      if (generation === this.#generation) this.cancelling = false;
    }
  }

  /** Test and integration hook for waiting until the serialized native work drains. */
  async settled(): Promise<void> {
    for (;;) {
      const active = this.#active;
      if (active) await active;
      await Promise.resolve();
      if (!this.#active && this.#pendingCheck === null && !this.#downloadRequested) return;
    }
  }

  #scheduledCheck(): void {
    if (!this.snapshot.supported) return;
    if (this.#moveUnfinished) {
      void this.finishMove();
      return;
    }
    // A release already found, or kept ready by a busy machine, is tried again on each tick.
    if (this.autoInstall && ['available', 'ready'].includes(this.snapshot.phase)) {
      void this.installByItself();
      return;
    }
    if (['checking', 'downloading', 'ready', 'waiting', 'installing'].includes(this.snapshot.phase)) return;
    this.check(this.snapshot.channel);
    if (this.autoInstall) void this.installByItself();
  }

  /** The shell moved this app to Release and the build it runs is still a nightly. */
  get #moveUnfinished(): boolean {
    const { supported, movedToRelease, currentChannel, channel } = this.snapshot;
    return supported && !!movedToRelease && currentChannel === 'nightly' && channel === 'stable' && !this.#backend.opensPackage;
  }

  /**
   * Ends the move to Release without asking: checks Release at once, downloads
   * what it finds and installs it, so the owner lands on the Release instead
   * of being offered it. Runs at start and on each tick of the timer while the
   * build is still a nightly; a Release that is absent or `blocked` installs
   * nothing. The notice stays unseen: the Release that starts shows it. An
   * owner back on Nightly by choice follows Nightly again, so nothing here
   * applies. Resolves whether the install started.
   */
  finishMove(): Promise<boolean> {
    this.#moveRun ??= this.#finishMove().finally(() => { this.#moveRun = null; });
    return this.#moveRun;
  }

  /** Waits for a `finishMove` under way, the one `start` launches included. */
  async moveSettled(): Promise<void> {
    while (this.#moveRun) await this.#moveRun;
  }

  async #finishMove(): Promise<boolean> {
    const generation = this.#generation;
    const due = () => generation === this.#generation && this.#moveUnfinished;
    const found = () => ['available', 'ready'].includes(this.snapshot.phase);
    await this.settled();
    if (!due() || ['waiting', 'installing'].includes(this.snapshot.phase)) return false;
    if (!found()) {
      this.checkNow('stable');
      await this.settled();
    }
    if (!due() || !found() || !await this.prepare() || !due()) return false;
    this.install();
    return this.snapshot.phase === 'waiting';
  }

  /**
   * With `autoInstall`, what the timer does after its check: downloads the
   * release found and installs it quietly. Nothing happens unless the window
   * is in the tray and the core is idle; the next tick tries again. Resolves
   * whether the install started.
   */
  async installByItself(): Promise<boolean> {
    const generation = this.#generation;
    const still = () => this.autoInstall && generation === this.#generation;
    await this.settled();
    if (!still() || !['available', 'ready'].includes(this.snapshot.phase)) return false;
    if (!await this.prepare() || !still() || !this.ready || this.#active || !this.#backend.installQuietly) return false;
    let started = false;
    const offered = this.snapshot;
    const active = this.#backend.installQuietly()
      .then((value) => { started = value; }, (error) => this.#installFailed(error, generation, offered))
      .finally(() => {
        if (generation !== this.#generation) return;
        this.#active = null;
        this.#pump(generation);
      });
    this.#active = active;
    await active;
    return started;
  }

  async #installFailed(error: unknown, generation: number, offered: UpdateSnapshot): Promise<void> {
    if (generation !== this.#generation) return;
    // The command can fail while native code still holds the verified payload.
    // Read its state in case the ready event and the rejection arrived out of order.
    const current = await this.#backend.status().catch(() => null);
    if (generation !== this.#generation) return;
    if (current?.phase === 'ready' && current.version === offered.version && current.channel === offered.channel) {
      this.#apply({ ...current, error: current.error ?? this.#worded(error) });
      return;
    }
    this.#fail(error, generation);
  }

  /**
   * A release found is announced at once and downloaded only when asked
   * (`download`, `prepare`): downloading by itself first would hold the
   * announcement back for the whole download.
   */
  #apply(snapshot: UpdateSnapshot): void {
    this.snapshot = snapshot;
    if (['ready', 'waiting', 'installing'].includes(snapshot.phase)) this.#downloadRequested = false;
    if (['waiting', 'installing'].includes(snapshot.phase)) this.#pendingCheck = null;
    queueMicrotask(() => this.#pump(this.#generation));
  }

  #fail(error: unknown, generation: number): void {
    if (generation !== this.#generation) return;
    this.snapshot = { ...this.snapshot, phase: 'error', error: this.#worded(error), supported: this.snapshot.supported || this.#isShell() };
  }

  #pump(generation: number): void {
    if (!this.#started || generation !== this.#generation || this.#active) return;

    if (this.#pendingCheck !== null) {
      const { channel, force, consent } = this.#pendingCheck;
      if (['waiting', 'installing', 'checking'].includes(this.snapshot.phase)) return;
      if (this.snapshot.phase === 'downloading') {
        if (channel === this.snapshot.channel) this.#pendingCheck = null;
        return;
      }
      if (this.snapshot.phase === 'ready' && channel === this.snapshot.channel) {
        this.#pendingCheck = null;
        return;
      }
      this.#pendingCheck = null;
      this.#downloadRequested = false;
      this.#run(generation, () => this.#backend.check(channel, force, consent), true);
      return;
    }

    if (this.#downloadRequested && this.snapshot.phase === 'available') {
      this.#downloadRequested = false;
      this.#run(generation, () => this.#backend.download(), false);
    }
  }

  #run(generation: number, request: () => Promise<UpdateSnapshot>, checked: boolean): void {
    this.#active = request()
      .then((snapshot) => {
        if (generation !== this.#generation) return;
        if (checked) this.lastCheckedAt = Date.now();
        this.#apply(snapshot);
      })
      .catch((error) => {
        if (checked && generation === this.#generation) this.lastCheckedAt = Date.now();
        this.#fail(error, generation);
      })
      .finally(() => {
        if (generation !== this.#generation) return;
        this.#active = null;
        this.#pump(generation);
      });
  }
}

export const appUpdater = new AppUpdater(
  fixture ? testBackend(fixture) : nativeBackend(),
  systemClock,
  showAppUpdateUi
);

/**
 * The name the app goes by: a nightly build is "boite (de nuit)" wherever it
 * says its own name, like the shell's window title and tray. The update card
 * still names the track Boite Nightly.
 */
export function appName(): string {
  return appUpdater.snapshot.currentChannel === 'nightly' ? strings.app.nightlyName : strings.app.name;
}

/** The mark that goes with that name: a nightly shows the night icon, as its launcher does. */
export function appMark(): string {
  return appUpdater.snapshot.currentChannel === 'nightly' ? './icons/icon-nightly.svg' : './icons/icon.svg';
}
