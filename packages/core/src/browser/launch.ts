/*
 * Starts the agent's browser on a profile folder, and reads once per build of
 * an executable what that browser says it is with a window. Headless Chrome
 * names itself `HeadlessChrome` and sites turn it away as a robot; the agent
 * browser says what the same browser with a window says instead.
 */
import { mkdirSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { SpawnedProcess, SpawnOptions } from '../procs.ts';
import { Cdp } from './cdp.ts';
import { browserBrand, chromiumArgs, clearActivePort, IDENTITY_SCRIPT, pipesDevTools, trimProfile, vendorlessAdvice, waitForEndpoint, windowedUserAgent, type BrowserIdentity } from './chromium.ts';

/** A browser process the core started and speaks to. `kill` resolves once it and what it started ended. */
export interface Started { cdp: Cdp; kill(): Promise<void>; exited: Promise<unknown> }

export type SpawnBrowser = (path: string, args: string[], options: SpawnOptions) => SpawnedProcess;

/** Reading what a browser says it is gives up after this long; the browser then starts as it is. */
const IDENTITY_TIMEOUT_MS = 20_000;

/** How much of what a browser writes while it starts is kept, and how much of it an error quotes. */
const START_OUTPUT_CHARS = 4000, START_QUOTE_CHARS = 400;
/** A browser that closed its connection is given this long to end on its own, before it is stopped. */
const START_EXIT_MS = 500;

/** Drains `stream`, keeping the end of its text until `forget`: nobody else reads what a browser writes. */
function tailOf(stream: ReadableStream<Uint8Array>): { ended: Promise<void>; text(): string; forget(): void } {
  const decoder = new TextDecoder();
  let text = '', kept = true;
  const ended = stream.pipeTo(new WritableStream({
    write(part) { if (kept) text = (text + decoder.decode(part, { stream: true })).slice(-START_OUTPUT_CHARS); },
  })).catch(() => {});
  return { ended, text: () => text, forget: () => { kept = false; text = ''; } };
}

/**
 * Starts the browser at `path` on a profile folder and connects to it. A
 * browser that does not answer within `timeoutMs` is killed, and has ended,
 * before the error is thrown: only then may its folder go or another start.
 * One that ended on its own is named with its exit and the last it wrote.
 */
export async function startChromium(spawn: SpawnBrowser, path: string, dir: string, timeoutMs: number, userAgent?: string): Promise<Started> {
  mkdirSync(dir, { recursive: true });
  trimProfile(dir);
  const piped = pipesDevTools();
  if (!piped) clearActivePort(dir);
  const spawned = spawn(path, chromiumArgs(dir, process.platform, userAgent), { agentRoot: false, ...(piped ? { extraPipes: 2 } : {}) });
  // Chromium writes to both pipes, so they are drained. Its errors go to the second.
  void spawned.proc.stdout.pipeTo(new WritableStream()).catch(() => {});
  const output = tailOf(spawned.proc.stderr);
  // A clean close comes first; this stops the browser and every helper it started, not the scope's other browsers.
  const kill = () => spawned.stop();
  try {
    let cdp: Cdp;
    if (piped) {
      const [commands, replies] = spawned.fds ?? [];
      if (commands === undefined || replies === undefined) throw new Error('the browser was started without its DevTools pipes');
      cdp = await Cdp.pipe(commands, replies);
    } else cdp = await Cdp.connect(await waitForEndpoint(dir, spawned.exited, timeoutMs));
    // The first answer says the browser is up; a browser that exits first never gives it.
    await Promise.race([
      cdp.send('Browser.getVersion', {}, undefined, timeoutMs),
      spawned.exited.then(() => { throw new Error('the browser exited while starting'); }),
    ]);
    output.forget();
    return { cdp, kill, exited: spawned.exited };
  } catch (error) {
    // Its connection closes a moment before its exit is known: read before the stop, whose signal would pass for the reason.
    const code = await Promise.race([spawned.exited, Bun.sleep(START_EXIT_MS).then(() => null)]);
    await kill();
    if (code === null) throw error;
    // A helper it left can hold the pipe open: what it wrote is there by now.
    await Promise.race([output.ended, Bun.sleep(200)]);
    const last = output.text().replace(/\s+/g, ' ').trim().slice(-START_QUOTE_CHARS);
    throw new Error(`the browser exited while starting (${spawned.proc.signalCode ?? `code ${code}`}); another process may hold its profile folder${last ? `. It last wrote: ${last}` : ''}`);
  }
}

/** A build of an executable: its real path, size and modification time, or the path when it cannot be read. */
function buildKey(path: string): string {
  try { const real = realpathSync(path), file = statSync(real); return `${real}\n${file.size}\n${file.mtimeMs}`; } catch { return path; }
}

/**
 * What each browser executable says it is with a window, by path and file
 * version. The first launch of a build reads it in a throwaway browser
 * started without `--user-agent`, since that flag empties the high-entropy
 * client hints; later launches reuse the answer. A browser whose answer
 * cannot be read gets null, and starts as it is, with a warning. One that
 * names no vendor is started too, with a warning that some sites refuse it.
 */
export class BrowserIdentities {
  #known = new Map<string, Promise<BrowserIdentity | null>>();
  /** The answers read so far, for `browser status`. */
  #answers = new Map<string, BrowserIdentity | null>();
  /** The throwaway folders being read, which a profile cleanup leaves alone. */
  readonly #reading = new Set<string>();

  constructor(
    private start: (path: string, dir: string) => Promise<Started>,
    private throwawayDir: () => string,
    private removeDir: (dir: string) => void,
    private warn: (message: string) => void,
  ) {}

  holds(dir: string): boolean { return this.#reading.has(dir); }

  /** What `path` says it is, once a launch has read it: undefined before, null when it could not be read. */
  known(path: string): BrowserIdentity | null | undefined { return this.#answers.get(buildKey(path)); }

  of(path: string): Promise<BrowserIdentity | null> {
    const key = buildKey(path);
    let identity = this.#known.get(key);
    if (!identity) {
      identity = this.#read(path).then(read => {
        const brand = read && browserBrand(read);
        if (brand && !brand.vendor) this.warn(`the agent browser ${path}: ${vendorlessAdvice(brand)} (docs/server.md)`);
        return read;
      }, error => {
        this.warn(`the agent browser could not read what ${path} says it is with a window, so sites see headless Chrome: ${error instanceof Error ? error.message : String(error)}`);
        return null;
      }).then(read => { this.#answers.set(key, read); return read; });
      this.#known.set(key, identity);
    }
    return identity;
  }

  async #read(path: string): Promise<BrowserIdentity | null> {
    const dir = this.throwawayDir();
    this.#reading.add(dir);
    let started: Started | null = null;
    try {
      started = await this.start(path, dir);
      // Client hints exist only in a secure context: a `file:` page is one, `about:blank` is not.
      const page = join(dir, 'boite-identity.html');
      writeFileSync(page, '<!doctype html><title>identity</title>');
      const { targetId } = await started.cdp.send<{ targetId: string }>('Target.createTarget', { url: pathToFileURL(page).href });
      const { sessionId } = await started.cdp.send<{ sessionId: string }>('Target.attachToTarget', { targetId, flatten: true });
      const deadline = Date.now() + IDENTITY_TIMEOUT_MS;
      while (Date.now() < deadline) {
        const { result } = await started.cdp.send<{ result: { value?: unknown } }>('Runtime.evaluate', { expression: IDENTITY_SCRIPT, awaitPromise: true, returnByValue: true }, sessionId, IDENTITY_TIMEOUT_MS);
        const value = result.value as BrowserIdentity | null | 'wait' | undefined;
        if (value === null || value === undefined) return null;
        if (value !== 'wait') return { userAgent: windowedUserAgent(value.userAgent), metadata: value.metadata };
        await Bun.sleep(50);
      }
      throw new Error(`its page did not load within ${IDENTITY_TIMEOUT_MS / 1000} seconds`);
    } finally {
      if (started) {
        await started.cdp.send('Browser.close', {}, undefined, 3000).catch(() => {});
        await Promise.race([started.exited, Bun.sleep(5000)]);
        started.cdp.close();
        await started.kill();
      }
      this.#reading.delete(dir);
      this.removeDir(dir);
    }
  }
}
