/*
 * The frames a viewer is pushed, on a websocket of its own. The method, its
 * constants and its loop are T3 Code's server browser
 * (https://github.com/pingdotgg/t3code, MIT License, `ServerBrowser.ts` and
 * `ServerBrowserStream.ts`): a screencast on a DevTools session of the
 * viewer's own, whose acknowledgements are spaced so Chromium draws some twenty
 * pictures a second; smaller, lighter pictures while the viewer scrolls; a
 * full still once the page rests; and one picture on the wire at a time, with
 * only the newest waiting behind it.
 */
import { MAX_HEIGHT, screencastSurface, type StreamCdp, type Surface } from './frames.ts';
import { renderScale } from './chromium.ts';
import { jpegSize, shrunkJpeg } from './shrink.ts';

/** Chromium is acknowledged a picture no sooner than this after it came. It keeps two unacknowledged, so it draws some twenty pictures a second. */
export const SCREENCAST_ACK_PACE_MS = 100;
/**
 * While a viewer drives the page, and this long after its last input, the
 * pace is `SCREENCAST_DRIVEN_PACE_MS`: what the input does shows as soon as
 * the page draws it, at up to sixty pictures a second. A page watched and not
 * driven keeps the slower pace, and its processor.
 */
export const SCREENCAST_DRIVEN_MS = 1000;
export const SCREENCAST_DRIVEN_PACE_MS = 33;
/** A page that sent nothing for this long is at rest: it is shown a still, and scrolling is over. */
export const SCREENCAST_SETTLE_MS = 200;
/** This many pictures within the window, while the viewer scrolls, is motion. */
const SCREENCAST_MOTION_FRAMES = 4;
const SCREENCAST_MOTION_WINDOW_MS = 300;
/** The JPEG quality of the smaller pictures sent in motion, at most. */
const SCREENCAST_MOTION_QUALITY = 50;
/** Pictures in motion are no narrower than this: a page shown in a panel scrolls as sharp as it rests. */
export const SCREENCAST_MOTION_MIN_WIDTH = 960;

/** The scale of the pictures sent while the viewer scrolls: half, never under `SCREENCAST_MOTION_MIN_WIDTH`, and whole (no motion) for a picture no wider. */
export function motionScale(maxWidth: number): number {
  return maxWidth <= SCREENCAST_MOTION_MIN_WIDTH ? 1 : Math.max(0.5, SCREENCAST_MOTION_MIN_WIDTH / maxWidth);
}
/** Pictures and messages that may wait for a viewer's socket; a picture past it is dropped, and acknowledged. */
export const VIEWER_OUTPUT_LIMIT = 64;
/** The JPEG quality of a page at rest when the viewer names none. */
export const DEFAULT_QUALITY = 70;
/** The widest and tallest picture when the viewer names no width. */
export const DEFAULT_MAX_WIDTH = 1280;
/** A viewer whose socket holds more than this unsent is disconnected. */
export const MAX_SOCKET_BUFFER_BYTES = 8 * 1024 * 1024;
/** After a change of document or size, the still that shows it is taken this long after the last one. */
const REFRESH_MS = 300;

/** One JPEG for a viewer. `ack` lets Chromium draw the next: called once the viewer has it, or when it is dropped. */
export interface Picture { surface?: Surface; jpeg: Uint8Array; ack(): void }

export interface PushOptions { maxWidth: number; quality: number }

/** Runs a capture in the tab's turn (`takeTurn`), so it never overlaps a size change. */
type Capture = <T>(run: () => Promise<T>) => Promise<T>;

/** One viewer's screencast of one tab: T3 Code's `attachViewer`. */
export class PushStream {
  readonly #renderScale = renderScale();
  #session: string | null = null;
  #off: (() => void) | null = null;
  // Chromium may drop the final frame during a burst; a still is sent when it settles.
  #framesInFlight = 0;
  #mayHaveDropped = false;
  #lastData: string | undefined;
  #motion = false;
  #recentFrames: number[] = [];
  #params: Promise<void> = Promise.resolve();
  #scale = 1;
  #settle?: ReturnType<typeof setTimeout>;
  #refresh?: ReturnType<typeof setTimeout>;
  #redraw?: ReturnType<typeof setTimeout>;
  /** Acknowledgements waiting for their pace, in the order their pictures came. One timer sends them, so they never overtake each other. */
  #acks: { due: number; sessionId: unknown; session: string }[] = [];
  #ackTimer?: ReturnType<typeof setTimeout>;
  #started = false;
  #output: Picture[] = [];
  #take: ((picture: Picture) => void) | null = null;
  #options: PushOptions;
  /** The width asked for before, when it was smaller, until a picture has the new one. */
  #least: number;
  /** When the viewer last scrolled the page: only then are pictures sent smaller. */
  scrolledAt = 0;
  #drivenAt = -Infinity;
  closed = false;

  constructor(private cdp: StreamCdp, private targetId: string, options: PushOptions, private capture: Capture) {
    this.#options = { ...options };
    this.#least = options.maxWidth;
  }

  /** Attaches the session and starts the screencast; a page at rest draws nothing for it, so a still comes first. */
  async start(): Promise<void> {
    const { sessionId } = await this.cdp.send<{ sessionId: string }>('Target.attachToTarget', { targetId: this.targetId, flatten: true });
    if (this.closed) { void this.cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {}); return; }
    this.#session = sessionId;
    this.#off = this.cdp.on('Page.screencastFrame', (params, session) => { if (session === sessionId) this.#frame(params); });
    await this.#startScreencast(1);
    if (!this.#started) await this.still();
    // A replacement target can have no surface yet. An idle page may never
    // draw again, so retry once and let the viewer reconnect if still blank.
    if (this.closed || this.#started) return;
    await Bun.sleep(REFRESH_MS);
    if (!this.#started) await this.still();
    if (!this.closed && !this.#started) throw new Error('the browser did not provide a first picture');
  }

  /** Where the pictures go; those that waited go first. */
  attach(take: (picture: Picture) => void): void {
    this.#take = take;
    for (const picture of this.#output.splice(0)) take(picture);
  }

  #push(picture: Picture): void {
    if (this.closed) return;
    this.#started = true;
    if (this.#take) { this.#take(picture); return; }
    // Dropped frames must still release Chromium.
    if (this.#output.length >= VIEWER_OUTPUT_LIMIT) { picture.ack(); return; }
    this.#output.push(picture);
  }

  #startScreencast(scale: number): Promise<void> {
    this.#scale = scale;
    this.#params = this.#params.then(async () => {
      const session = this.#session;
      if (this.closed || !session) return;
      const { maxWidth, quality } = this.#options;
      await this.cdp.send('Page.stopScreencast', {}, session).catch(() => {});
      await this.cdp.send('Page.startScreencast', {
        format: 'jpeg',
        quality: this.#scale < 1 ? Math.min(quality, SCREENCAST_MOTION_QUALITY) : quality,
        maxWidth: Math.max(1, Math.round(maxWidth * this.#scale)),
        maxHeight: Math.max(1, Math.round(MAX_HEIGHT * this.#scale)),
      }, session).catch(() => {});
    });
    return this.#params;
  }

  #frame(frame: Record<string, unknown>): void {
    const session = this.#session;
    if (this.closed || !session || typeof frame.data !== 'string') return;
    // The same picture again shows nothing new: Chromium draws one on every screencast of the tab for a
    // still any viewer takes. Taken for a burst, two viewers of a page at rest would take stills for each other.
    const repeat = frame.data === this.#lastData;
    this.#lastData = frame.data;
    if (this.#framesInFlight > 0 && !repeat) this.#mayHaveDropped = true;
    this.#framesInFlight += 1;
    const arrivedAt = Date.now();
    this.#recentFrames.push(arrivedAt);
    while (this.#recentFrames[0]! < arrivedAt - SCREENCAST_MOTION_WINDOW_MS) this.#recentFrames.shift();
    if (!this.#motion && this.#recentFrames.length >= SCREENCAST_MOTION_FRAMES && arrivedAt - this.scrolledAt < SCREENCAST_MOTION_WINDOW_MS && motionScale(this.#options.maxWidth) < 1) {
      this.#motion = true;
      void this.#startScreencast(motionScale(this.#options.maxWidth));
    } else if (this.#motion && arrivedAt - this.scrolledAt > SCREENCAST_SETTLE_MS) {
      this.#motion = false;
      this.#recentFrames.length = 0;
      void this.#startScreencast(1);
    }
    clearTimeout(this.#settle);
    this.#settle = setTimeout(() => {
      this.#settle = undefined;
      if (!this.#motion && !this.#mayHaveDropped) return;
      this.#mayHaveDropped = false;
      if (this.#motion) {
        this.#motion = false;
        this.#recentFrames.length = 0;
        void this.#startScreencast(1);
      }
      void this.still();
    }, SCREENCAST_SETTLE_MS);
    (this.#settle as { unref?: () => void }).unref?.();
    let acked = false;
    const jpeg = Buffer.from(frame.data, 'base64');
    const { maxWidth } = this.#options, page = frame.metadata as { deviceWidth?: number; deviceHeight?: number } | undefined;
    const isPage = (surface?: Surface) => surface?.width === page?.deviceWidth && surface?.height === page?.deviceHeight;
    const isFull = isPage(screencastSurface(frame, jpeg, maxWidth, MAX_HEIGHT, this.#renderScale));
    if (isFull) this.#least = maxWidth;
    const surface = screencastSurface(frame, jpeg, this.#least * motionScale(this.#least), MAX_HEIGHT * motionScale(maxWidth));
    // A still ends a movement by itself.
    if (isFull || this.#motion) clearTimeout(this.#redraw);
    // The last one of a movement, or shrunk into a window not much smaller: it does until the still. Whoever refuses
    // a smaller one asks for a still too.
    else if (!repeat && isPage(surface)) {
      clearTimeout(this.#redraw);
      this.#redraw = setTimeout(() => void this.still(), REFRESH_MS);
      (this.#redraw as { unref?: () => void }).unref?.();
    }
    this.#push({
      surface,
      jpeg,
      ack: () => {
        if (acked) return;
        acked = true;
        this.#acknowledge(arrivedAt + (arrivedAt - this.#drivenAt < SCREENCAST_DRIVEN_MS ? SCREENCAST_DRIVEN_PACE_MS : SCREENCAST_ACK_PACE_MS), frame.sessionId, session);
      },
    });
  }

  /**
   * A viewer's input is on its way to the page: the pictures Chromium waits
   * on are acknowledged now, so the one that shows the input is not held back
   * behind them, and the next come at the driven pace.
   */
  drove(): void {
    if (this.closed) return;
    const now = Date.now();
    this.#drivenAt = now;
    for (const ack of this.#acks) ack.due = Math.min(ack.due, now);
    if (this.#acks.length > 0) this.#sendDueAcks();
  }

  /** Queues Chromium's acknowledgement for `due`, behind any due no later. */
  #acknowledge(due: number, sessionId: unknown, session: string): void {
    let at = this.#acks.length;
    while (at > 0 && this.#acks[at - 1]!.due > due) at--;
    this.#acks.splice(at, 0, { due, sessionId, session });
    this.#armAcks();
  }

  #armAcks(): void {
    clearTimeout(this.#ackTimer);
    this.#ackTimer = undefined;
    const next = this.#acks[0];
    if (!next) return;
    this.#ackTimer = setTimeout(() => this.#sendDueAcks(), Math.max(0, next.due - Date.now()));
    (this.#ackTimer as { unref?: () => void }).unref?.();
  }

  #sendDueAcks(): void {
    const now = Date.now();
    while (this.#acks.length > 0 && this.#acks[0]!.due <= now) {
      const { sessionId, session } = this.#acks.shift()!;
      this.#framesInFlight -= 1;
      void this.cdp.send('Page.screencastFrameAck', { sessionId }, session).catch(() => {});
    }
    this.#armAcks();
  }

  /**
   * The page as it is, whole and at the quality of rest, no wider than the
   * viewer shows it. Never a clip scale: Chromium mirrors the top-left of the
   * page into a `backdrop-filter` in any capture it shrinks. The page shrinks
   * a wider picture itself (`shrink.ts`), and the picture goes as it was taken
   * when the page cannot.
   */
  async still(): Promise<void> {
    const session = this.#session;
    if (this.closed || !session) return;
    const { maxWidth, quality } = this.#options, redraw = this.#redraw;
    const shot = await this.capture(() => this.cdp.send<{ data?: string }>('Page.captureScreenshot', { format: 'jpeg', quality }, session, 10_000)).catch(() => null);
    if (typeof shot?.data !== 'string') return;
    let jpeg: Uint8Array = Buffer.from(shot.data, 'base64');
    const raw = jpegSize(jpeg);
    const surface = raw ? { width: raw.width / this.#renderScale, height: raw.height / this.#renderScale } : undefined;
    if (raw && raw.width > maxWidth) {
      const shrunk = await shrunkJpeg((method, params) => this.cdp.send(method, params, session, 10_000), shot.data, maxWidth, quality).catch(() => null);
      if (this.closed) return;
      if (shrunk) jpeg = Buffer.from(shrunk, 'base64');
    }
    // What it was to be drawn again for is on it, but not what came since.
    clearTimeout(redraw);
    if (maxWidth === this.#options.maxWidth) this.#least = maxWidth;
    this.#push({ surface, jpeg, ack: () => {} });
  }

  /** The page moved to another document or size, which a screencast may not draw: a still follows once it stops changing. */
  refresh(): void {
    if (this.closed) return;
    clearTimeout(this.#refresh);
    this.#refresh = setTimeout(() => { this.#refresh = undefined; void this.still(); }, REFRESH_MS);
    (this.#refresh as { unref?: () => void }).unref?.();
  }

  /** The viewer shows the page at another width: the screencast starts again at it. */
  resize(maxWidth: number): void {
    if (this.closed || maxWidth === this.#options.maxWidth) return;
    this.#options.maxWidth = maxWidth;
    this.#least = Math.min(this.#least, maxWidth);
    void this.#startScreencast(this.#motion ? motionScale(maxWidth) : 1);
    this.refresh();
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    clearTimeout(this.#settle); clearTimeout(this.#refresh); clearTimeout(this.#redraw);
    this.#off?.(); this.#off = null;
    this.#output = []; this.#take = null;
    void this.#params.then(async () => {
      const session = this.#session;
      if (!session) return;
      await this.cdp.send('Page.stopScreencast', {}, session).catch(() => {});
      await this.cdp.send('Target.detachFromTarget', { sessionId: session }).catch(() => {});
    });
  }
}

/**
 * What goes on a viewer's socket: one picture on the wire, and only the
 * newest waiting behind it, so nothing queues behind stale images on a slow
 * link. Chromium's acknowledgement of each picture waits for the viewer's.
 */
export class StreamWire {
  #inFlight: (() => void) | null = null;
  #pending: Picture | null = null;

  constructor(private write: (picture: Picture) => void) {}

  offer(picture: Picture): void {
    if (this.#inFlight === null) { this.#send(picture); return; }
    const superseded = this.#pending;
    this.#pending = picture;
    // Never sent, but Chromium still waits for its ack.
    superseded?.ack();
  }

  /** The viewer has the picture on the wire, or it was not sent after all: Chromium may draw, and the one waiting goes. */
  acked(): void {
    const ack = this.#inFlight, next = this.#pending;
    this.#inFlight = null;
    this.#pending = null;
    ack?.();
    if (next) this.#send(next);
  }

  #send(picture: Picture): void {
    this.#inFlight = picture.ack;
    this.write(picture);
  }

  close(): void {
    this.#inFlight?.(); this.#pending?.ack();
    this.#inFlight = null; this.#pending = null;
  }
}
