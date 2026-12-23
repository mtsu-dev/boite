import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { randomUUID } from 'node:crypto';
import type { ServerUpdateStatus } from '@boite/contracts';
import type { Core } from './core.ts';
import { invalidParams, messageOf, refused } from './errors.ts';
import { SCHEMA_VERSION } from './journal/schema.ts';
import { processPlatform } from './platform/index.ts';
import type { AndroidServerInstallation, AndroidServerUpdatePlatform, ServerInstallation, ServerUpdatePlatform, ServerUpdatePlan } from './server-update/types.ts';
import type { ServerOffer } from './server-update/release.ts';
import { buildChannel, saveChannel, settleChannel, type Moved, type ServerChannel } from './server-update/channel.ts';

export interface ServerUpdateOptions {
  platform?: ServerUpdatePlatform;
  androidPlatform?: AndroidServerUpdatePlatform;
  findOffer?: (current: string, channel: ServerChannel, arch: string, signal: AbortSignal) => Promise<ServerOffer | null>;
  prepare?: (offer: ServerOffer, directory: string, signal: AbortSignal, progress: (received: number, total: number | null) => void) => Promise<string>;
  pollMs?: number;
  /** The first check after `start`, eight seconds by default. */
  firstCheckMs?: number;
  /** How long a check's answer is recent enough to install without asking again, `FRESH_MS` by default. */
  freshMs?: number;
  /** How long an install waits for that second answer, `RECHECK_MS` by default. */
  recheckMs?: number;
}

/** `boite server update` and a client's own check come right before their install: one lookup serves both. */
const FRESH_MS = 60_000;
/** A lookup is two or three small answers; past this, the offer in hand installs. */
const RECHECK_MS = 10_000;
/** How long a worker may take to say it is ready: it adds up the data directory first, which a cold or network disk answers slowly. */
const READY_MS = 15 * 60_000;

/** One updater per core, shared by all its owner clients; a desktop update remains the shell's. */
export class ServerUpdates {
  readonly #core: Core;
  readonly #options: ServerUpdateOptions;

  #state: ServerUpdateStatus;
  #installation: ServerInstallation | null = null;
  #androidInstallation: AndroidServerInstallation | null = null;
  #inspected = false;
  #inspection: Promise<void> | null = null;
  #workerLaunched = false;
  #offer: ServerOffer | null = null;
  #check: Promise<ServerUpdateStatus> | null = null;
  #abort: AbortController | null = null;
  #directory: string | null = null;
  #poll: ReturnType<typeof setTimeout> | null = null;
  #first: ReturnType<typeof setTimeout> | null = null;
  #interval: ReturnType<typeof setInterval> | null = null;
  #closed = false;
  #resultText: string | null = null;
  /** The last worker's failure and the version it failed to install: a check that offers that version again still shows why. */
  #failed: { version: string | null; error: string } | null = null;
  /** The newest build of the channel when it cannot read this server's data: nothing installs it. */
  #blocked: { version: string; schema: number } | null = null;
  /** The channel `#offer` was found on: an offer is published and installed only on the channel in force. */
  #offerChannel: ServerChannel | null = null;
  /** The version the request under way named, which a newer build may have replaced: asking for it again is that same request. */
  #asked: string | null = null;
  /** The move under way, as settled at start; any choice of channel ends it. */
  #moving: Moved | null = null;

  constructor(core: Core, options: ServerUpdateOptions = {}) {
    this.#core = core;
    this.#options = options;
    this.#state = { mode: existsSync('/.dockerenv') ? 'docker' : 'manual', phase: 'idle', currentVersion: core.version,
      version: null, channel: buildChannel(core.version), publishedAt: null,
      checkedAt: null, received: 0, total: null, error: null, choosesChannel: false, movedToRelease: null, pendingMove: null, blocked: null };
    try {
      this.#resultText = readFileSync(join(core.dataDir, 'server-update-result.json'), 'utf8');
      this.#takeResult(JSON.parse(this.#resultText));
    } catch { /* No previous update. */ }
  }

  /** Shows a finished worker's result: its failure stays on record, and in the log, until an update succeeds. */
  #takeResult(result: { version?: unknown; error?: unknown }): void {
    if (typeof result.error === 'string') {
      this.#failed = { version: typeof result.version === 'string' ? result.version : null, error: result.error };
      this.#move({ phase: 'error', error: result.error });
    } else if (result.error === null) {
      this.#failed = null;
      if (this.#state.phase === 'error') this.#move({ phase: 'idle', error: null });
    }
  }

  get #platform(): ServerUpdatePlatform | undefined { return this.#options.platform ?? processPlatform.serverUpdates; }
  get #androidPlatform(): AndroidServerUpdatePlatform | undefined { return this.#options.androidPlatform ?? processPlatform.androidServerUpdates; }
  snapshot(): ServerUpdateStatus { return { ...this.#state }; }
  #move(patch: Partial<ServerUpdateStatus>): ServerUpdateStatus {
    const was = this.#state.phase;
    this.#state = { ...this.#state, ...patch };
    if (this.#state.phase !== 'blocked') this.#state.blocked = null;
    this.#state.pendingMove = this.#pendingMove();
    // Each phase once, not each download tick; checking and current are the routine poll.
    if (this.#state.phase !== was && !['checking', 'current'].includes(this.#state.phase)) {
      // The version comes from the network and the error can hold a command's stderr: one line each, so neither forges a record.
      const line = (value: string, max: number): string => value.replace(/[\r\n\u2028\u2029]+/g, ' | ').replace(/[\p{C}]/gu, '').trim().slice(0, max);
      this.#core.logs.record(this.#state.phase === 'error' ? 'warn' : 'info', `Server update ${was} -> ${this.#state.phase}: ${this.#state.currentVersion} to ${this.#state.version ? line(this.#state.version, 80) : 'unknown'} (${this.#state.mode}, ${this.#state.channel})${this.#state.error ? `: ${line(this.#state.error, 500)}` : ''}`, {
        source: 'updates', event: `server-update.${this.#state.phase}`, data: { from: was, phase: this.#state.phase, mode: this.#state.mode, current: this.#state.currentVersion, version: this.#state.version, channel: this.#state.channel, totalBytes: this.#state.total, error: this.#state.error ?? null },
      });
    }
    this.#core.bus.emit('core.updateChanged', this.snapshot());
    return this.snapshot();
  }
  /** What the move under way waits for, from the offer in hand: see `ServerUpdateStatus.pendingMove`. */
  #pendingMove(): ServerUpdateStatus['pendingMove'] {
    const moving = this.#moving;
    if (!moving || !this.#installation || this.#state.channel !== 'stable' || buildChannel(this.#core.version) !== 'nightly') return null;
    const ready = this.#state.phase === 'available' && this.#offer?.keepsChannel === true && this.#offerChannel === 'stable';
    return { ...moving, install: !ready ? 'waits' : this.#core.policy.update('server') === 'check' ? 'held' : 'auto' };
  }

  /** `signal` ends this command with what it started, through its own `stop`: `killTree` would take a worker's launch, in the same scope, with it. */
  async #run(command: string, args: string[], signal?: AbortSignal): Promise<string> {
    signal?.throwIfAborted();
    const child = this.#core.procs.spawn('system:server-update', command, args, { agentRoot: false });
    const stop = async () => { try { await child.stop(); } catch { /* Already gone. */ } };
    signal?.addEventListener('abort', stop, { once: true });
    const [out, error, code] = await Promise.all([new Response(child.proc.stdout).text(), new Response(child.proc.stderr).text(), child.exited])
      .finally(() => signal?.removeEventListener('abort', stop));
    // One that answered while it was being stopped is still stopped: nobody waits for that answer.
    signal?.throwIfAborted();
    if (code !== 0) {
      let detail = error.trim();
      // The Termux controller's --json failures are on stdout, not stderr.
      if (!detail) {
        try { const result = JSON.parse(out) as { error?: unknown }; if (typeof result.error === 'string') detail = result.error; }
        catch { /* Non-JSON service command output. */ }
      }
      throw new Error(`${command}: ${detail || `exit ${code}`}`);
    }
    return out.trim();
  }
  async #inspect(): Promise<void> {
    if (this.#inspected) return;
    if (this.#inspection) return this.#inspection;
    this.#inspection = (async () => {
      this.#androidInstallation = await this.#androidPlatform?.inspect(this.#core.dataDir) ?? null;
      if (this.#androidInstallation) {
        this.#inspected = true;
        this.#move({ mode: 'android', channel: this.#androidInstallation.channel });
        return;
      }
      this.#installation = await this.#platform?.inspect((cmd, args) => this.#run(cmd, args)) ?? null;
      this.#inspected = true;
      if (!this.#installation) return;
      // Only a managed server keeps a channel of its own: Docker follows its image tag, Android its app's setting.
      const settled = settleChannel(this.#core.dataDir, this.#core.version);
      if (settled.message) {
        this.#core.logs.record(settled.failed ? 'warn' : 'info', settled.message,
          { source: 'updates', event: settled.channel === 'nightly' ? 'server-update.consent' : 'server-update.moved', data: { from: this.#core.version, channel: settled.channel } });
      }
      this.#moving = settled.moving;
      this.#move({ mode: 'systemd', channel: settled.channel, choosesChannel: true, movedToRelease: settled.moved });
    })().finally(() => { this.#inspection = null; });
    return this.#inspection;
  }

  async status(refresh = false): Promise<ServerUpdateStatus> {
    if (typeof refresh !== 'boolean') throw refused('core.updateStatus.refresh must be a boolean');
    this.#core.policy.assert(refresh && this.#core.policy.update('server') === 'off', 'updates.server', 'the release check');
    // A detached Android worker learns the rollback outcome after the restored core has started.
    if (!['downloading', 'waiting', 'installing'].includes(this.#state.phase)) {
      try {
        const text = readFileSync(join(this.#core.dataDir, 'server-update-result.json'), 'utf8');
        if (text !== this.#resultText) {
          const result = JSON.parse(text) as { version?: unknown; error?: unknown };
          this.#resultText = text;
          this.#takeResult(result);
        }
      } catch { /* No completed worker result yet. */ }
    }
    if (this.#check) return this.#check;
    try { await this.#inspect(); }
    catch (error) { return this.#move({ phase: 'error', error: messageOf(error), checkedAt: Date.now() }); }
    if (this.#check) return this.#check;
    if (!refresh || (!this.#installation && !this.#androidInstallation) || ['downloading', 'waiting', 'installing'].includes(this.#state.phase)) return this.snapshot();
    this.#abort = new AbortController();
    const signal = this.#abort.signal;
    this.#move({ phase: 'checking', error: null });
    this.#check = (async () => {
      try {
        const android = this.#androidInstallation;
        const channel = this.#state.channel;
        const offer = await this.#lookup(channel, signal);
        if (this.#closed) return this.snapshot();
        // The channel changed while the lookup ran: its answer is for the previous one, and the next check asks again.
        if (!android && this.#state.channel !== channel) {
          this.#offer = null;
          this.#offerChannel = null;
          return this.#move({ phase: 'idle', error: null, version: null, publishedAt: null, received: 0, total: null });
        }
        const schema = offer && this.#unreadable(offer, channel);
        if (offer && schema !== null) {
          this.#offer = null;
          this.#offerChannel = null;
          this.#blocked = { version: offer.version, schema };
          return this.#move({ phase: 'blocked', error: null, version: offer.version, publishedAt: offer.publishedAt || null, checkedAt: Date.now(), received: 0, total: null,
            blocked: { schema, data: SCHEMA_VERSION } });
        }
        this.#blocked = null;
        this.#offer = offer;
        this.#offerChannel = android ? null : channel;
        // The version a worker just failed to install is offered again: the card keeps its reason, and Update retries it.
        const failed = offer && this.#failed?.version === offer.version ? this.#failed.error : null;
        return this.#move({ phase: failed ? 'error' : offer ? 'available' : 'current', error: failed, version: offer?.version ?? null,
          channel: android?.channel ?? this.#state.channel, publishedAt: offer?.publishedAt || null, checkedAt: Date.now(), received: 0, total: null });
      } catch (error) {
        if (this.#closed) return this.snapshot();
        // A failed check confirms no release: the previous offer goes, so nothing installs it and an error with a version always means a confirmed one.
        this.#offer = null;
        this.#offerChannel = null;
        this.#blocked = null;
        return this.#move({ phase: 'error', error: messageOf(error), version: null, publishedAt: null, checkedAt: Date.now() });
      } finally { this.#check = null; this.#abort = null; }
    })();
    return this.#check;
  }

  /** The newest build of `channel` for this core; an Android server's controller answers for the channel its app is set to. */
  async #lookup(channel: ServerChannel, signal: AbortSignal): Promise<ServerOffer | null> {
    const android = this.#androidInstallation;
    if (android) {
      const managed = await this.#androidPlatform!.check((cmd, args) => this.#run(cmd, args, signal), android, this.#core.version);
      return managed && { version: managed.version, publishedAt: '', url: '', signature: '' };
    }
    const find = this.#options.findOffer ?? (await import('./server-update/release.ts')).findServerOffer;
    return find(this.#core.version, channel, process.arch, signal);
  }

  /**
   * The journal schema `offer` reads when it is older than this data's, null when it can open it. A core refuses a
   * journal newer than it knows and exits, so such a build is never installed. Going back from Nightly waits for a
   * Release that reads what Nightly wrote.
   */
  #unreadable(offer: ServerOffer, channel: ServerChannel): number | null {
    const schema = offer.journalSchema;
    if (schema === undefined || schema >= SCHEMA_VERSION) return null;
    this.#core.logs.record('info', `Server update ${offer.version} on the ${channel} channel reads journal schema ${schema}, and this server's data holds ${SCHEMA_VERSION}: that build is not installed, a later one that reads it can be`,
      { source: 'updates', event: 'server-update.blocked-schema', data: { version: offer.version, channel, schema, data: SCHEMA_VERSION } });
    return schema;
  }

  /**
   * The build an install downloads: the channel's newest when `held`, the offer in hand, was found a while ago.
   * Installing `held` then only to offer the next build at the restart stopped a server twice in two minutes, each
   * time with a whole copy of its data. `held` passed every test when it was found, so it stands whenever the channel
   * gives nothing better in time: no answer, a build this data is too new for, an older one or none. The channel's
   * feed only moves forward, so an older answer is a cache behind it; a withdrawn release has no archive left, and
   * its download fails with the server running.
   */
  async #newest(held: ServerOffer, abort: AbortController): Promise<ServerOffer> {
    const { channel, checkedAt } = this.#state;
    const age = Date.now() - (checkedAt ?? 0);
    // A clock set back makes the age negative: the reading is then as good as old.
    if (age >= 0 && age < (this.#options.freshMs ?? FRESH_MS)) return held;
    const limit = this.#options.recheckMs ?? RECHECK_MS;
    const late = new AbortController();
    const timer = setTimeout(() => late.abort(new Error(`the channel did not answer within ${limit / 1000} s`)), limit);
    const signal = AbortSignal.any([abort.signal, late.signal]);
    try {
      const ended = new Promise<never>((_, reject) => signal.addEventListener('abort', () => reject(signal.reason), { once: true }));
      const found = await Promise.race([this.#lookup(channel, signal), ended]);
      // An Android app can have changed channel since: the owner agreed to no build of the new one, and the worker says to check again.
      if (!found || (this.#androidInstallation?.channel ?? channel) !== channel) return held;
      if (Bun.semver.order(found.version, held.version) < 0 || this.#unreadable(found, channel) !== null) return held;
      return found;
    } catch (error) {
      if (!abort.signal.aborted) {
        this.#core.logs.record('warn', `Installing ${held.version} without a newer answer from the ${channel} channel: ${messageOf(error)}`, { source: 'updates', event: 'server-update.recheck-failed', data: { version: held.version, channel } });
      }
      return held;
    } finally { clearTimeout(timer); }
  }

  install(version: string): ServerUpdateStatus { return this.#install(version, true); }

  /** `recheck` false: the version comes from the check that just ended, and is installed as it was accepted. */
  #install(version: string, recheck: boolean): ServerUpdateStatus {
    this.#core.policy.assert(this.#core.policy.update('server') === 'off', 'updates.server');
    const underWay = ['downloading', 'waiting', 'installing'].includes(this.#state.phase);
    if (underWay && version === this.#asked) return this.snapshot();
    if (this.#blocked && this.#blocked.version === version) {
      throw refused(`${version} reads journal schema ${this.#blocked.schema}, older than this server's data (${SCHEMA_VERSION}): it waits for a build of the ${this.#state.channel} channel that reads it`);
    }
    if ((!this.#installation && !this.#androidInstallation) || !this.#offer || version !== this.#offer.version
      || (this.#installation && this.#offerChannel !== this.#state.channel)) throw refused('core.updateInstall.version must match the available server update');
    if (underWay) return this.snapshot();
    if (this.#state.phase !== 'available' && this.#state.phase !== 'error') throw refused('Check for a server update before installing it');
    const abort = new AbortController();
    this.#abort = abort;
    const offer = this.#offer;
    this.#asked = version;
    this.#move({ phase: 'downloading', error: null, received: 0, total: null });
    void this.#download(offer, abort, recheck).catch(error => {
      if (this.#abort !== abort || this.#closed) return;
      this.#cancelFiles();
      this.#abort = null;
      this.#move({ phase: 'error', error: messageOf(error) });
    });
    return this.snapshot();
  }

  /** Still in the `downloading` phase while the channel is asked again: Cancel works, a change of channel and a second install wait. */
  async #download(held: ServerOffer, abort: AbortController, recheck: boolean): Promise<void> {
    const offer = recheck ? await this.#newest(held, abort) : held;
    if (abort.signal.aborted || this.#closed) return;
    if (offer !== held) {
      if (offer.version !== held.version) {
        this.#core.logs.record('info', `Installing ${offer.version}, published since ${held.version} was offered`, { source: 'updates', event: 'server-update.newer', data: { asked: held.version, version: offer.version } });
      }
      this.#offer = offer;
      this.#move({ version: offer.version, publishedAt: offer.publishedAt || null, checkedAt: Date.now() });
    }
    await this.#prepare(offer, abort);
  }

  async #prepare(offer: ServerOffer, abort: AbortController): Promise<void> {
    if (this.#androidInstallation) {
      const installation = this.#androidInstallation;
      const id = randomUUID();
      const directory = join(installation.root, `.boite-update-${id}`);
      this.#directory = directory;
      mkdirSync(directory, { mode: 0o700 });
      const file = join(directory, 'plan.json');
      writeFileSync(file, JSON.stringify({ id, root: installation.root, dataDir: this.#core.dataDir, version: offer.version,
        previousVersion: this.#core.version, channel: installation.channel, originalPid: process.pid }), { mode: 0o600 });
      this.#workerLaunched = true;
      try { await this.#androidPlatform!.launch((cmd, args) => this.#run(cmd, args), installation, file); }
      catch (error) { if (this.#abort === abort) this.#workerLaunched = false; throw error; }
      if (abort.signal.aborted || this.#closed) return;
      this.#waitForAdmission(directory, id, abort);
      return;
    }
    const installation = this.#installation!;
    const { clearStaleUpdates, UPDATE_OWNER } = await import('./server-update/apply.ts');
    // A worker cut off with its recovery, by a power cut, left its files beside the installation.
    try { clearStaleUpdates(dirname(installation.directory), installation.directory); }
    catch (error) { this.#core.log('warn', `server update cleanup: ${messageOf(error)}`); }
    if (abort.signal.aborted || this.#closed) return;
    const id = randomUUID();
    const directory = join(dirname(installation.directory), `.boite-update-${id}`);
    this.#directory = directory;
    mkdirSync(directory, { mode: 0o700 });
    // Another installation's cleanup in the same folder leaves an operation that names someone else.
    writeFileSync(join(directory, UPDATE_OWNER), JSON.stringify({ installation: installation.directory }), { mode: 0o600 });
    const progress = (received: number, total: number | null) => {
      if (this.#abort === abort) this.#move({ received, total });
    };
    let archiveHash: string;
    if (this.#options.prepare) archiveHash = await this.#options.prepare(offer, directory, abort.signal, progress);
    else {
      const { downloadPayload, unpackPayload } = await import('./server-update/release.ts');
      const archive = join(directory, 'payload.zip');
      archiveHash = await downloadPayload(offer, archive, abort.signal, progress);
      if (abort.signal.aborted) return;
      await unpackPayload(archive, join(directory, 'stage'), offer.version, abort.signal);
    }
    if (abort.signal.aborted || this.#closed) return;
    const plan: ServerUpdatePlan = { id, installation, dataDir: this.#core.dataDir, version: offer.version,
      previousVersion: this.#core.version, originalPid: process.pid, healthUrl: `${this.#core.baseUrl()}/health`, archiveHash };
    const file = join(directory, 'plan.json');
    writeFileSync(file, JSON.stringify(plan), { mode: 0o600 });
    this.#workerLaunched = true;
    try { await this.#platform!.launch((cmd, args) => this.#run(cmd, args), installation.executable, file); }
    catch (error) { if (this.#abort === abort) this.#workerLaunched = false; throw error; }
    if (abort.signal.aborted || this.#closed) return;
    this.#move({ phase: 'waiting' });
    this.#waitForAdmission(directory, id, abort);
  }

  #waitForAdmission(directory: string, id: string, abort: AbortController): void {
    const readyDeadline = Date.now() + READY_MS;
    const poll = () => {
      if (this.#closed || abort.signal.aborted) return;
      if (existsSync(join(directory, 'error'))) {
        const error = readFileSync(join(directory, 'error'), 'utf8');
        this.#cancelFiles(); this.#abort = null;
        // As after a rollback: the next check that finds this version keeps the reason, and installs nothing by itself.
        if (this.#installation) this.#failed = { version: this.#state.version, error };
        this.#move({ phase: 'error', error });
        return;
      }
      if (!existsSync(join(directory, 'ready'))) {
        // The recovery of a worker that ended before it was admitted removes its directory.
        const gone = !existsSync(directory);
        if (gone || Date.now() > readyDeadline) {
          this.#cancelFiles(); this.#abort = null;
          this.#move({ phase: 'error', error: `The update worker ${gone ? 'stopped before it was ready' : 'was not ready in time'}; the server was left running` });
          return;
        }
      } else {
        if (this.#state.phase === 'downloading') this.#move({ phase: 'waiting' });
        let admission: 'accepted' | 'busy' | 'unsupported';
        const admit = () => writeFileSync(join(directory, 'admitted'), id, { mode: 0o600 });
        try {
          // Idle installs at once; busy work ends its tool call, 30 s at most, and resumes
          // after the restart, as a desktop update does. Waiting for idle held a server
          // with an agent working for hours on "Waiting for work to finish" for good.
          admission = this.#core.requestIdleShutdown(admit);
          if (admission === 'busy') admission = this.#core.requestUpdateHandoff(admit);
        } catch (error) {
          this.#cancelFiles(); this.#abort = null; this.#poll = null;
          this.#move({ phase: 'error', error: messageOf(error) });
          return;
        }
        if (admission === 'unsupported') {
          this.#cancelFiles(); this.#abort = null;
          this.#move({ phase: 'error', error: 'This core does not support an idle restart' });
          return;
        }
        if (admission === 'accepted') {
          this.#move({ phase: 'installing' });
          this.#poll = null;
          return;
        }
      }
      this.#poll = setTimeout(poll, this.#options.pollMs ?? 1000);
      this.#poll.unref();
    };
    this.#poll = setTimeout(poll, 0);
    this.#poll.unref();
  }

  /**
   * The owner's choice of channel, on a managed server only. Nightly needs the
   * consent the client sends once its owner confirmed the dialog; the router
   * already refused a request without it (`RPC_PARAMS`), this repeats it for
   * a direct caller. The server then checks that channel at once.
   */
  async setChannel(channel: unknown, consent?: unknown): Promise<ServerUpdateStatus> {
    if (channel !== 'stable' && channel !== 'nightly') throw invalidParams("core.updateChannel.channel: expected 'stable' or 'nightly'", { field: 'channel' });
    if (channel === 'nightly' && consent !== true) throw invalidParams('core.updateChannel.consent: expected true, given once the owner confirms Switch to Nightly', { field: 'consent' });
    this.#core.policy.assert(this.#core.policy.update('server') === 'off', 'updates.server', 'the release channel');
    await this.#inspect();
    if (this.#androidInstallation) throw refused('The Android server follows the channel set in the Boite Server app; change it there');
    if (!this.#installation) {
      throw refused(this.#state.mode === 'docker'
        ? 'A Docker server follows its image tag: pull the nightly or latest image to change its channel'
        : 'Only a standalone Linux server run by a systemd user service keeps a channel; this one follows its installed build (docs/internals/server.md)');
    }
    const busy = () => {
      if (['downloading', 'waiting', 'installing'].includes(this.#state.phase)) throw refused(`An update to ${this.#state.version ?? 'a new version'} is under way: cancel it before changing the channel`);
    };
    busy();
    // Every check of the previous channel finishes first, one a client started while this waited included, so no
    // answer for it lands on the new one. Nothing awaits between the last wait and the save below.
    while (this.#check) await this.#check.catch(() => undefined);
    busy();
    saveChannel(this.#core.dataDir, channel, this.#core.version);
    this.#moving = null;
    this.#offer = null;
    this.#offerChannel = null;
    this.#blocked = null;
    this.#move({ channel, phase: 'idle', version: null, publishedAt: null, error: null, received: 0, total: null });
    this.#core.logs.record('info', `Server update channel set to ${channel}`, { source: 'updates', event: 'server-update.channel', data: { channel } });
    return this.status(true);
  }

  /**
   * A server the rule moved still runs its nightly build: it installs the
   * Release itself, through the same admission, idle gate and turn handoff
   * as the owner's click, once that Release keeps the channel (its core reads
   * this choice back; v2.0.0 would drop it). Policy `check` holds that install
   * for the owner. The flag stored with the channel decides, not the marker:
   * an owner who chose a channel since is never updated without a click.
   */
  #installMoved(state: ServerUpdateStatus): void {
    if (state.pendingMove?.install !== 'auto' || !state.version) return;
    this.#core.logs.record('info', `Installing ${state.version}: this server moved to Release from ${this.#core.version}`, { source: 'updates', event: 'server-update.moved-install', data: { version: state.version } });
    this.#install(state.version, false);
  }

  cancel(): ServerUpdateStatus {
    if (!['downloading', 'waiting'].includes(this.#state.phase)) return this.snapshot();
    this.#abort?.abort(new Error('Server update cancelled'));
    this.#abort = null;
    if (this.#poll) clearTimeout(this.#poll);
    this.#poll = null;
    this.#cancelFiles();
    return this.#move({ phase: 'available', received: 0, total: null, error: null });
  }
  #cancelFiles(): void {
    if (!this.#directory) return;
    try {
      if (existsSync(this.#directory)) {
        if (this.#workerLaunched) {
          try { writeFileSync(join(this.#directory, 'cancelled'), '', { mode: 0o600 }); }
          catch { rmSync(this.#directory, { recursive: true, force: true }); }
        } else rmSync(this.#directory, { recursive: true, force: true });
      }
    } catch (error) { this.#core.log('warn', `server update cleanup: ${messageOf(error)}`); }
    this.#directory = null;
    this.#workerLaunched = false;
  }
  start(): void {
    // The admin policy is asked at every tick: a file that turns checks off stops the next one.
    const tick = (): void => {
      if (this.#core.policy.update('server') === 'off') return;
      void this.status(true).then(state => { if (!this.#closed) this.#installMoved(state); })
        .catch(error => this.#core.log('warn', `server update check: ${messageOf(error)}`, { source: 'updates', event: 'server-update.check-failed' }));
    };
    // The channel settles at start, the move to Release included, before any client or check asks.
    void this.#inspect().catch(error => this.#core.log('warn', `server update inspection: ${messageOf(error)}`, { source: 'updates', event: 'server-update.inspect-failed' }));
    this.#first = setTimeout(() => {
      tick();
      this.#interval = setInterval(tick, 6 * 60 * 60 * 1000);
      this.#interval.unref();
    }, this.#options.firstCheckMs ?? 8000);
    this.#first.unref();
  }
  close(): void {
    this.#closed = true;
    if (this.#first) clearTimeout(this.#first);
    if (this.#interval) clearInterval(this.#interval);
    if (this.#poll) clearTimeout(this.#poll);
    if (this.#state.phase !== 'installing') { this.#abort?.abort(); this.#cancelFiles(); }
  }
}
