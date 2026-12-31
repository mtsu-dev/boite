import { REMOTE_URL_MAX, type RemoteBrowserFrame } from '@boite/contracts';
import { refused } from '../errors.ts';
import { errorDocument } from './page-events.ts';
import { PAGE_INFO_SCRIPT } from './scripts.ts';
import { jpegSize } from './shrink.ts';
import type { Tab } from './types.ts';

/** What a viewer's frame says about the page it shows; input aimed at it is checked against the page now. */
export interface PageInfo { width: number; height: number; title: string; href: string; origin: number; dpr: number }

interface FramePage {
  evaluate(script: string, timeoutMs: number): Promise<unknown>;
  send(method: string, params?: Record<string, unknown>, timeoutMs?: number): Promise<unknown>;
}

/** The address a viewer's bar shows: on Chrome's error document, the tab's own, the one that failed. */
export function frameUrl(href: unknown, tabUrl: string): string {
  const url = String(href ?? '');
  return (errorDocument(url) ? tabUrl : url).slice(0, REMOTE_URL_MAX);
}

/**
 * One JPEG of a tab for a viewer, no wider than `maxWidth` device pixels.
 *
 * A scaled clip makes Chrome set the page's size for the shot and restore the
 * size it found afterwards, so a preset or resize applied while a capture runs
 * is undone when it finishes. The caller runs captures and size changes of a
 * tab in turn (`takeTurn`).
 */
export async function captureFrame(tab: { id: string; url: string }, page: FramePage, maxWidth: number | undefined, quality: number): Promise<{ frame: RemoteBrowserFrame; page: PageInfo }> {
  const info = await page.evaluate(PAGE_INFO_SCRIPT, 5000) as PageInfo | null;
  // Between two documents the page answers nothing yet.
  if (!info) throw refused('the page is loading; ask for the next frame');
  const dpr = info.dpr > 0 ? info.dpr : 1;
  const scale = maxWidth && info.width * dpr > maxWidth ? maxWidth / (info.width * dpr) : 1;
  // Headless, a scaled clip shows nobody a flash: the frame is shrunk by the browser itself.
  const metrics = scale < 1 ? await page.send('Page.getLayoutMetrics', {}, 5000) as { cssVisualViewport: { pageX: number; pageY: number; clientWidth: number; clientHeight: number } } : null;
  const view = metrics?.cssVisualViewport;
  // Never more pixels than the viewer asked for: a slow link asked small for a reason.
  if (scale < 1 && !view) throw refused('the browser did not report the page layout; ask for the next frame');
  const shot = await page.send('Page.captureScreenshot', {
    format: 'jpeg', quality, captureBeyondViewport: false,
    ...(view ? { clip: { x: view.pageX, y: view.pageY, width: view.clientWidth, height: view.clientHeight, scale: scale * dpr } } : {}),
  }, 10_000) as { data?: string };
  if (typeof shot.data !== 'string') throw refused('the browser returned no frame');
  const frame: RemoteBrowserFrame = { id: crypto.randomUUID(), tabId: tab.id, title: String(info.title ?? '').slice(0, 200), width: info.width, height: info.height, base64: shot.data, at: Date.now(), url: frameUrl(info.href, tab.url) };
  return { frame, page: info };
}

/** What a screencast needs of the browser: the connection its tab's page is attached on. */
export interface StreamCdp {
  send<T = Record<string, unknown>>(method: string, params?: Record<string, unknown>, sessionId?: string, timeoutMs?: number): Promise<T>;
  on(method: string, listener: (params: Record<string, unknown>, sessionId: string | undefined) => void): () => void;
}

export interface Surface { width: number; height: number }
/** No pushed picture is taller. */
export const MAX_HEIGHT = 4320;

/**
 * The surface a screencast's picture was drawn on. Chromium reports it unscaled
 * in device-independent pixels, even for a reduced JPEG, but as it is when the
 * picture leaves: around a size change on a busy machine it announced the new
 * surface with a picture of the old one. A picture of other proportions is a
 * surface of its own, which no tab's size matches. So is one smaller than the
 * page asked for within `width` and `height`: the page shrunk into the surface
 * of before, whose proportions are right. `scale` is how many pixels a whole
 * picture has for one of the page.
 */
export function screencastSurface(params: Record<string, unknown>, jpeg: Uint8Array, width = Infinity, height = MAX_HEIGHT, scale = 1): Surface | undefined {
  const metadata = params.metadata as { deviceWidth?: number; deviceHeight?: number } | undefined;
  if (!metadata?.deviceWidth || !metadata.deviceHeight) return undefined;
  const drawn = jpegSize(jpeg), ratio = metadata.deviceHeight / metadata.deviceWidth;
  // Each side of a reduced picture is rounded to a pixel, and one may follow from the other: a pixel of the height of a wide page is several of its width.
  if (drawn && Math.abs(drawn.height - drawn.width * ratio) > 1 + ratio) return drawn;
  if (drawn && drawn.width + 1 + 1 / ratio < Math.min(width, metadata.deviceWidth * scale, height / ratio)) return drawn;
  return { width: metadata.deviceWidth, height: metadata.deviceHeight };
}

/** One picture of the screencast, numbered across every stream so a held number never meets a newer stream's. */
export interface StreamFrame { surface?: Surface; seq: number; data: string; info: Promise<PageInfo | null> | null }

export interface StreamOptions { maxWidth: number | undefined; quality: number }

let streamSeq = 0;
/** Chrome draws no new picture while this many wait for an acknowledgement. */
const IN_FLIGHT_MAX = 2;
/** After a resize or a held-back stretch, the screencast has this long to send a picture before it is restarted. */
const CATCH_UP_MS = 300;

/**
 * The frames viewers of one tab are shown, from a screencast on a session of
 * its own: the recorder's screencast runs on the page's session, beside it.
 * Chrome sends a picture only when the page draws something new, so a still
 * page costs nothing. Only the newest picture is kept, and it is acknowledged
 * when a viewer takes it: Chrome never draws faster than the fastest viewer.
 * Chrome skips the paints it makes while held back, and sends nothing for the
 * last size of a quick run of resizes (measured with Chrome 153), so a page
 * that stops then would keep showing an older picture: a restart, which always
 * sends the page as it is, follows when no picture comes (`#catchUp`).
 */
export class ViewerStream {
  #session: string | null = null;
  #options: StreamOptions | null = null;
  #latest: StreamFrame | null = null;
  /** Pictures Chrome sent that nobody acknowledged yet, and the screencast they belong to. */
  #unacked = 0;
  #screencast = -1;
  /** Pictures of a screencast started before the last restart are of the old size: they are dropped. */
  #stale = -1;
  #waiters = new Set<() => void>();
  #off: (() => void) | null = null;
  #turn: Promise<unknown> = Promise.resolve();
  #catchUp?: ReturnType<typeof setTimeout>;
  /** Pictures received since the stream began, and their count when the page last had to draw a new one. */
  #received = 0;
  #expected = 0;
  #drew = false;
  closed = false;

  /** Whether Chrome sent a picture since the screencast last started: until then nobody knows what the page shows. */
  get drew(): boolean { return this.#drew; }

  constructor(private cdp: StreamCdp, private targetId: string, private pageInfo: () => Promise<PageInfo | null>) {}

  /**
   * Starts the screencast, or restarts it when the options change or `force`
   * asks; the pictures of other options are dropped, and kept with `keep`.
   */
  configure(options: StreamOptions, force = false, keep = false): Promise<void> {
    const run = this.#turn.then(async () => {
      if (this.closed) return;
      if (!this.#session) {
        const { sessionId } = await this.cdp.send<{ sessionId: string }>('Target.attachToTarget', { targetId: this.targetId, flatten: true });
        if (this.closed) { void this.cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {}); return; }
        this.#session = sessionId;
        this.#off = this.cdp.on('Page.screencastFrame', (params, session) => { if (session === sessionId) this.#frame(params); });
      }
      if (!force && this.#options && this.#options.maxWidth === options.maxWidth && this.#options.quality === options.quality) return;
      if (this.#options) await this.cdp.send('Page.stopScreencast', {}, this.#session).catch(() => {});
      this.#stale = this.#screencast; this.#unacked = 0; this.#options = options; this.#drew = false;
      if (!keep) this.#latest = null;
      await this.cdp.send('Page.startScreencast', { format: 'jpeg', quality: options.quality, everyNthFrame: 1, ...(options.maxWidth ? { maxWidth: options.maxWidth } : {}) }, this.#session);
    });
    this.#turn = run.catch(() => {});
    return run;
  }

  #frame(params: Record<string, unknown>): void {
    const screencast = Number(params.sessionId);
    if (this.closed || screencast <= this.#stale || typeof params.data !== 'string') return;
    this.#screencast = screencast; this.#unacked++; this.#received++; this.#drew = true;
    this.#latest = { surface: screencastSurface(params, Buffer.from(params.data, 'base64'), this.#options?.maxWidth), seq: ++streamSeq, data: params.data, info: null };
    for (const wake of [...this.#waiters]) wake();
  }

  /** The newest picture after `held`, waiting up to `waitMs` for one; null when none came. */
  async next(held: number, waitMs: number): Promise<StreamFrame | null> {
    const found = () => (this.#latest && this.#latest.seq > held ? this.#latest : null);
    if (found() || this.closed) return found();
    await new Promise<void>(resolve => {
      const done = () => { clearTimeout(timer); this.#waiters.delete(done); resolve(); };
      const timer = setTimeout(done, waitMs);
      this.#waiters.add(done);
    });
    return this.closed ? null : found();
  }

  /** What the page was when a viewer first takes the picture, read once for every viewer of it. */
  info(frame: StreamFrame): Promise<PageInfo | null> {
    // A page between two documents answers nothing: the next viewer asks again.
    frame.info ??= this.pageInfo().catch(() => null).then(page => { if (!page) frame.info = null; return page; });
    return frame.info;
  }

  /**
   * A viewer took the newest picture: Chrome may draw the next. Held back, one
   * picture stays unacknowledged, so Chrome encodes one picture per take
   * rather than two; `all` releases every one.
   */
  take(all = false): void {
    const session = this.#session, count = this.#unacked;
    if (!session || !count) return;
    const release = all || count < IN_FLIGHT_MAX ? count : count - 1;
    this.#unacked = count - release;
    for (let i = 0; i < release; i++) void this.cdp.send('Page.screencastFrameAck', { sessionId: this.#screencast }, session).catch(() => {});
    // Held back, Chrome may have skipped the page's last paints.
    if (count >= IN_FLIGHT_MAX) this.#awaitPicture();
  }

  /** The page moved to another document or size: its last picture shows what was there before, and Chrome may draw the next. */
  forget(): void {
    this.take(true);
    this.#latest = null;
    this.#awaitPicture();
  }

  /** Restarts the screencast when no picture comes within `CATCH_UP_MS` of the last reason to expect one. */
  #awaitPicture(): void {
    this.#expected = this.#received;
    if (this.#catchUp !== undefined || this.closed) return;
    this.#catchUp = setTimeout(() => {
      this.#catchUp = undefined;
      if (!this.closed && this.#options && this.#received === this.#expected) void this.configure(this.#options, true, true).catch(() => {});
    }, CATCH_UP_MS);
    (this.#catchUp as { unref?: () => void }).unref?.();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.#latest = null;
    clearTimeout(this.#catchUp);
    for (const wake of [...this.#waiters]) wake();
    this.#off?.(); this.#off = null;
    const session = this.#session;
    void this.#turn.then(async () => {
      const last = session ?? this.#session;
      if (!last) return;
      await this.cdp.send('Page.stopScreencast', {}, last).catch(() => {});
      await this.cdp.send('Target.detachFromTarget', { sessionId: last }).catch(() => {});
    });
  }
}

/** A tab's queue of captures and size changes: `start` lets the next capture go, `idle` settles once every queued one has ended. */
export interface ScreenTurns { start: Promise<void>; idle: Promise<void> }

export function screenTurns(): ScreenTurns { return { start: Promise.resolve(), idle: Promise.resolve() }; }

/**
 * Runs `run` in its turn on the tab's screen. A capture still running after
 * `lateMs` lets the next capture go, so one stuck in the browser never freezes
 * the frames. A `strict` turn (a size change, or a read of the page's size)
 * waits for every turn before it to end, however late, and nothing starts
 * before it ends: a scaled capture puts back the size it found when its shot
 * ends, and the size a capture in flight shows is the shot's. Each step of a
 * capture has a DevTools deadline, so a strict turn waits a bounded time.
 */
export function takeTurn<T>(turns: ScreenTurns, strict: boolean, run: () => Promise<T>, lateMs: number): Promise<T> {
  const next = (strict ? turns.idle : turns.start).then(run);
  const ended = next.then(() => {}, () => {});
  turns.idle = Promise.all([turns.idle, ended]).then(() => {});
  turns.start = strict ? ended : Promise.race([ended, Bun.sleep(lateMs)]);
  return next;
}

/**
 * An agent's capture, with the tab brought to the front first: Chromium can
 * hold a capture of a page behind another for 30 s, awake or not. A page the
 * desktop app hosts is not raised (`SleepState.front`).
 */
export function raised<T>(tab: Pick<Tab, 'engine' | 'sessionId' | 'sleep'>, run: () => Promise<T>): () => Promise<T> {
  return async () => {
    if (tab.sleep.front) await tab.engine.cdp.send('Page.bringToFront', {}, tab.sessionId);
    return run();
  };
}
