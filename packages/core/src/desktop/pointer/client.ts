/*
 * Derived from Dexter by Steelman Labs (https://github.com/Steelman-Labs/dexter,
 * commit 959f53a5), licensed under the Apache License, Version 2.0
 * (http://www.apache.org/licenses/LICENSE-2.0); see THIRD_PARTY_NOTICES.md.
 * Modified for Boite.
 * Ported to TypeScript for Boite from the ThinSession flow of Dexter's
 * `vla_client/session.py` (Connection, Play, ThinSession.play_pointer):
 * config, view, warmup, session_begin, instruction, then one observation per
 * control tick while the answered rows play, and session_end. Changes: one
 * connection per instruction with no reconnect or replay, no window views,
 * Bun's WebSocket, and every button released in a `finally`.
 */
import type { DesktopPointEnd, DesktopPointResult } from '@boite/contracts';
import { CLOSE_KEY_REFUSED, CLOSE_POLICY, CLOSE_REFUSED, CLOSE_SESSION_OVER, decode, encode, stepModelProblem, type Actions, type ClientMessage, type Rect, type ServerConfig, type ServerMessage } from './protocol.ts';
import { LiveClock, StepPlayer, type EndRule, type MouseCommand, type ScreenPoint } from './player.ts';

/** The desktop a play sees and moves: frames with the cursor drawn in, and the mouse. */
export interface PointerDesktop {
  readonly width: number;
  readonly height: number;
  /** A JPEG of `rect`, the cursor drawn in. */
  frame(rect: Rect): Promise<Uint8Array>;
  position(): Promise<ScreenPoint>;
  apply(command: MouseCommand): Promise<void>;
  /** Every button the play pressed goes up. */
  releaseAll(): Promise<void>;
  close(): void;
}

export interface PlayOptions {
  url: string;
  key: string | null;
  desktop: PointerDesktop;
  instruction: string;
  timeoutMs: number;
  until: EndRule;
  signal: AbortSignal;
  packageVersion: string;
  /** Bounds of the steps before the play (tests shorten them). */
  limits?: Partial<typeof LIMITS>;
}

export const LIMITS = {
  connectMs: 10_000,
  handshakeMs: 10_000,
  viewMs: 60_000,
  warmupMs: 120_000,
  /** The model gave no step for this long: the play fails. */
  answerMs: 10_000,
  sessionEndMs: 2_000,
  /** Bytes waiting in the socket past which a frame is skipped. */
  bufferedBytes: 4 * 1024 * 1024,
};

/** A failure of the play that the agent reads as it is. */
export class PointerError extends Error {
  constructor(message: string, readonly field?: string) { super(message); }
}

class Link {
  readonly #ws: WebSocket;
  readonly #inbox: ServerMessage[] = [];
  #waiter: (() => void) | null = null;
  closed: { code: number; reason: string } | null = null;
  failure: string | null = null;
  /** The session whose answers count; others are dropped. */
  sessionId: string | null = null;

  constructor(url: string, key: string | null) {
    const headers = key === null ? undefined : { Authorization: `Bearer ${key}` };
    // Bun's WebSocket takes headers as its second argument.
    this.#ws = new (WebSocket as unknown as new (url: string, options: { headers?: Record<string, string> }) => WebSocket)(url, headers ? { headers } : {});
    this.#ws.binaryType = 'arraybuffer';
    this.#ws.addEventListener('message', event => {
      if (typeof event.data === 'string') return this.#fail('the server sent a text frame; the protocol is binary');
      try {
        const message = decode(new Uint8Array(event.data as ArrayBuffer));
        if (message.type === 'obs_ack' || message.type === 'keepalive') return;
        if (message.type === 'actions' && message.actions.sessionId !== this.sessionId) return;
        this.#inbox.push(message);
        this.#wake();
      } catch (error) {
        this.#fail(`the server sent a bad message: ${(error as Error).message}`);
      }
    });
    this.#ws.addEventListener('close', event => {
      this.closed = { code: event.code, reason: event.reason };
      this.#wake();
    });
    this.#ws.addEventListener('error', () => this.#wake());
  }

  #fail(text: string): void {
    this.failure ??= text;
    this.#wake();
    this.close(1002, 'bad message');
  }

  #wake(): void {
    const waiter = this.#waiter;
    this.#waiter = null;
    waiter?.();
  }

  async opened(timeoutMs: number, signal: AbortSignal): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    while (this.#ws.readyState === WebSocket.CONNECTING) {
      if (signal.aborted) throw new PointerError('stopped while connecting to the Dexter server');
      if (Date.now() >= deadline) throw new PointerError(`the Dexter server did not answer within ${timeoutMs / 1000} s`, 'dexterPointerUrl');
      await this.#wait(Math.min(100, deadline - Date.now()));
    }
    this.require();
  }

  #wait(ms: number): Promise<void> {
    return new Promise(resolve => {
      const timer = setTimeout(() => { this.#waiter = null; resolve(); }, Math.max(0, ms));
      this.#waiter = () => { clearTimeout(timer); resolve(); };
    });
  }

  /** Throws when the link is gone, with the server's reason in its words. */
  require(): void {
    if (this.failure) throw new PointerError(this.failure);
    if (this.closed) throw new PointerError(closeText(this.closed), refusedField(this.closed.code));
    if (this.#ws.readyState !== WebSocket.OPEN) throw new PointerError('the connection to the Dexter server closed');
  }

  send(message: ClientMessage): boolean {
    this.require();
    if (message.type === 'obs' && this.#ws.bufferedAmount > LIMITS.bufferedBytes) return false;
    this.#ws.send(encode(message) as Uint8Array<ArrayBuffer>);
    return true;
  }

  /** The next reply of one of `types`, waiting at most `timeoutMs`. */
  async expect<T extends ServerMessage['type']>(types: T[], what: string, timeoutMs: number, signal: AbortSignal): Promise<Extract<ServerMessage, { type: T }>> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const at = this.#inbox.findIndex(message => message.type !== 'actions');
      if (at !== -1) {
        const message = this.#inbox.splice(at, 1)[0]!;
        if (!(types as string[]).includes(message.type)) throw new PointerError(`expected ${what} from the Dexter server, got ${message.type}`);
        return message as Extract<ServerMessage, { type: T }>;
      }
      this.require();
      if (signal.aborted) throw new PointerError(`stopped while waiting for ${what}`);
      if (Date.now() >= deadline) throw new PointerError(`no ${what} from the Dexter server within ${timeoutMs / 1000} s`);
      await this.#wait(Math.min(100, deadline - Date.now()));
    }
  }

  takeActions(): Actions[] {
    const taken: Actions[] = [];
    for (let at = 0; at < this.#inbox.length;) {
      const message = this.#inbox[at]!;
      if (message.type === 'actions') { taken.push(message.actions); this.#inbox.splice(at, 1); } else at++;
    }
    return taken;
  }

  close(code = 1000, reason = 'closed by the client'): void {
    try { this.#ws.close(code, reason); } catch { /* already closed */ }
  }
}

function closeText(closed: { code: number; reason: string }): string {
  const reason = closed.reason ? `: ${closed.reason}` : '';
  if (closed.code === CLOSE_KEY_REFUSED) return `the Dexter server refused the key${reason}; the owner sets it in Settings > Experiments > Dexter pointer`;
  if (closed.code === CLOSE_POLICY) return `the Dexter server is busy with another client${reason}`;
  if (closed.code === CLOSE_REFUSED) return `the Dexter server refused the session${reason}`;
  if (closed.code === CLOSE_SESSION_OVER) return `the Dexter server ended the session${reason}`;
  // A refused upgrade (HTTP 401 for a missing or wrong key) or no server: the browser API says no more than 1006.
  if (closed.code === 1006 || closed.code === 1002) return `could not connect to the Dexter server (close code ${closed.code}${reason}): check the address and the key in Settings > Experiments > Dexter pointer, and that the server runs and its firewall lets this machine in`;
  return `the connection to the Dexter server closed (close code ${closed.code}${reason})`;
}

function refusedField(code: number): string | undefined {
  return code === CLOSE_KEY_REFUSED ? 'key' : code === 1006 || code === 1002 ? 'dexterPointerUrl' : undefined;
}

/** Whether the server answers the upgrade address over HTTP with 401 or 403: a wrong or missing key. */
async function keyRefused(url: string, key: string | null): Promise<boolean> {
  try {
    const http = url.replace(/^ws/, 'http');
    const response = await fetch(http, { headers: key === null ? {} : { Authorization: `Bearer ${key}` }, signal: AbortSignal.timeout(3_000), redirect: 'manual' });
    await response.body?.cancel();
    return response.status === 401 || response.status === 403;
  } catch {
    return false;
  }
}

const sleep = (ms: number, signal: AbortSignal) => new Promise<void>(resolve => {
  if (signal.aborted) return resolve();
  const timer = setTimeout(done, ms);
  function done() { clearTimeout(timer); signal.removeEventListener('abort', done); resolve(); }
  signal.addEventListener('abort', done, { once: true });
});

/**
 * Plays one instruction: until the server's step status (`done`) or the first
 * release (`release`), the timeout, or the signal. Every button is released
 * whatever ends it, and the server's session is ended before the link closes.
 */
export async function playPointer(options: PlayOptions): Promise<DesktopPointResult> {
  const limits = { ...LIMITS, ...options.limits };
  const { desktop, signal } = options;
  const link = new Link(options.url, options.key);
  let config: ServerConfig | null = null;
  let began = false;
  let sessionId = '';
  try {
    try {
      await link.opened(limits.connectMs, signal);
    } catch (error) {
      // The browser API hides the HTTP status of a refused upgrade: ask once more over HTTP to tell a refused key from no server.
      if (error instanceof PointerError && error.field === 'dexterPointerUrl' && link.closed && await keyRefused(options.url, options.key)) {
        throw new PointerError('the Dexter server refused the key (HTTP 401 or 403); the owner sets it in Settings > Experiments > Dexter pointer', 'key');
      }
      throw error;
    }
    link.send({ type: 'config', packageVersion: options.packageVersion });
    config = (await link.expect(['server_config'], 'server_config', limits.handshakeMs, signal)).config;
    const problem = stepModelProblem(config);
    if (problem) throw new PointerError(problem);
    const display: Rect = { x: 0, y: 0, w: desktop.width, h: desktop.height };
    link.send({ type: 'view', display, wanted: display });
    const view = await link.expect(['view_set', 'view_refused'], 'view_set', limits.viewMs, signal);
    if (view.type === 'view_refused') throw new PointerError(`the Dexter server refused the view of the desktop: ${view.reason}`);
    const capture = view.capture;
    if (capture.x < 0 || capture.y < 0 || capture.x + capture.w > display.w || capture.y + capture.h > display.h) {
      throw new PointerError(`the Dexter server asked for ${capture.w}x${capture.h} at (${capture.x}, ${capture.y}), outside the ${display.w}x${display.h} desktop`);
    }
    const warmup = await desktop.frame(capture);
    // A capture takes time: a stop meanwhile (the owner turned Dexter off) sends no frame.
    if (signal.aborted) throw new PointerError('stopped before the warmup frame was sent');
    link.send({ type: 'warmup', jpeg: warmup });
    await link.expect(['warmup_done'], 'warmup_done', limits.warmupMs, signal);
    sessionId = crypto.randomUUID().replaceAll('-', '');
    link.sessionId = sessionId;
    link.send({ type: 'session_begin', sessionId });
    began = true;
    await link.expect(['session_ready'], 'session_ready', limits.handshakeMs, signal);
    link.send({ type: 'instruction', sessionId, text: options.instruction, frameId: 0 });
    return await play(link, config, capture, desktop, options, limits, sessionId);
  } finally {
    // Whatever ended the play: no button stays down on the desktop.
    await desktop.releaseAll().catch(() => {});
    if (began && !link.closed && !link.failure) {
      try {
        link.sessionId = null;
        link.send({ type: 'session_end', sessionId });
        await link.expect(['session_ended'], 'session_ended', limits.sessionEndMs, new AbortController().signal);
      } catch { /* the link closes below either way */ }
    }
    link.close();
  }
}

async function play(link: Link, config: ServerConfig, capture: Rect, desktop: PointerDesktop, options: PlayOptions, limits: typeof LIMITS, sessionId: string): Promise<DesktopPointResult> {
  const { signal } = options;
  const player = new StepPlayer(config, capture, desktop, options.until);
  const clock = new LiveClock(config.controlHz);
  const started = performance.now();
  const deadline = started + options.timeoutMs;
  let lastAnswer = started;
  let ending: { end: DesktopPointEnd; frame: number } | null = null;
  let steps = 0, frames = 0, last = -1;
  const result = (end: DesktopPointEnd): DesktopPointResult => ({
    end, steps, frames, seconds: Math.round((performance.now() - started) / 10) / 100, ...(config.model ? { model: config.model } : {}),
  });
  for (;;) {
    if (signal.aborted) return result('stopped');
    if (performance.now() >= deadline) return result('timed out');
    const frame = clock.frame();
    if (frame > last) {
      const capturedAt = clock.seconds();
      link.require();
      for (const actions of link.takeActions()) {
        lastAnswer = performance.now();
        steps++;
        const end = player.takeStep(actions, frame);
        if (options.until === 'done' && !ending && (actions.stepStatus === 'complete' || actions.stepStatus === 'impossible')) ending = { end: actions.stepStatus, frame: end };
      }
      await player.tick(frame);
      const sample = player.observe(frame, await desktop.position());
      const jpeg = await desktop.frame(capture);
      if (signal.aborted) return result('stopped');
      const sent = link.send({ type: 'obs', sessionId, jpeg, state: sample.state, frameId: frame, t: capturedAt, request: sample.request });
      if (sent) frames++;
      else if (sample.request) player.requestDropped();
      if (player.released) return result('released');
      if (ending && frame + 1 >= ending.frame) return result(ending.end);
      if (performance.now() - lastAnswer >= limits.answerMs) throw new PointerError(`the model gave no answer for ${limits.answerMs / 1000} s`);
      last = frame;
    }
    await sleep(Math.min(clock.msUntil(last + 1), Math.max(0, deadline - performance.now())), signal);
  }
}
