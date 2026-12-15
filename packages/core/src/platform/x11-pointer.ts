/*
 * The mouse and the frames of `boite desktop point` on the private Linux
 * desktop (docs/internals/desktop.md#dexter-pointer): a small X11 client that
 * speaks the wire protocol over the display's Unix socket, so it needs no
 * library, helper or Python. It uses three things Xvfb always has: core
 * GetImage and QueryPointer, XTEST FakeInput for motion, buttons and wheel
 * notches, and XFIXES GetCursorImage to draw the cursor into each frame as a
 * screen recording shows it. It authenticates with the desktop's own
 * MIT-MAGIC-COOKIE-1 and reaches no other display. `posix.ts` loads it with
 * the first `point`, never at core startup.
 */
import { readFileSync } from 'node:fs';
import { bmp } from '../windows/image.ts';

export interface X11PointerTarget { display: string; xauthority: string }
export interface X11Rect { x: number; y: number; w: number; h: number }
export interface X11MouseCommand { position: { x: number; y: number }; leftDown: boolean; rightDown: boolean; scrollTicks: number }

const pad = (n: number) => (4 - (n % 4)) % 4;
const LEFT = 1, RIGHT = 3, WHEEL_UP = 4, WHEEL_DOWN = 5;
const BUTTON_PRESS = 4, BUTTON_RELEASE = 5, MOTION_NOTIFY = 6;
const JPEG_QUALITY = 50;

/** The `:N` of a DISPLAY value, or null for one this client does not reach (a host, a TCP display). */
export function displayNumber(display: string): number | null {
  const match = /^(?:unix)?:(\d+)(?:\.\d+)?$/.exec(display);
  return match ? Number(match[1]) : null;
}

/** The MIT-MAGIC-COOKIE-1 of display `number` in an Xauthority file: an entry for that display, else one for any. */
export function readCookie(file: Uint8Array, number: number): Uint8Array | null {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  let at = 0, any: Uint8Array | null = null;
  const field = () => {
    if (at + 2 > file.length) throw new Error('truncated');
    const length = view.getUint16(at);
    at += 2;
    if (at + length > file.length) throw new Error('truncated');
    const value = file.subarray(at, at + length);
    at += length;
    return value;
  };
  try {
    while (at < file.length) {
      at += 2; // family
      field(); // address
      const displayField = new TextDecoder().decode(field());
      const name = new TextDecoder().decode(field());
      const data = field();
      if (name !== 'MIT-MAGIC-COOKIE-1') continue;
      if (displayField === String(number)) return data.slice();
      if (displayField === '') any ??= data.slice();
    }
  } catch {
    return any;
  }
  return any;
}

interface Pending { resolve(reply: Uint8Array): void; reject(error: Error): void }

/** One connection to an X display; requests in order, replies matched by sequence number. */
export class X11Connection {
  #socket: Awaited<ReturnType<typeof Bun.connect>> | null = null;
  #buffer = new Uint8Array(0);
  #setup: { resolve(bytes: Uint8Array): void; reject(error: Error): void } | null = null;
  #sequence = 0;
  readonly #pending = new Map<number, Pending>();
  /** An X error of a request without a reply, kept until the next round trip reports it. */
  #error: string | null = null;
  #closed: string | null = null;
  #extensions = new Map<string, number>();
  root = 0;
  width = 0;
  height = 0;
  depth = 0;

  static async open(target: X11PointerTarget): Promise<X11Connection> {
    const number = displayNumber(target.display);
    if (number === null) throw new Error(`DISPLAY ${JSON.stringify(target.display)} is not a local display such as :1`);
    let cookie: Uint8Array | null;
    try { cookie = readCookie(readFileSync(target.xauthority), number); } catch (error) { throw new Error(`cannot read the desktop's Xauthority ${target.xauthority}: ${(error as Error).message}`); }
    if (!cookie) throw new Error(`the desktop's Xauthority ${target.xauthority} holds no MIT-MAGIC-COOKIE-1 for display :${number}`);
    const connection = new X11Connection();
    try {
      await connection.#connect(`/tmp/.X11-unix/X${number}`, cookie);
      return connection;
    } catch (error) {
      connection.#socket?.terminate();
      throw error;
    }
  }

  async #connect(path: string, cookie: Uint8Array): Promise<void> {
    const setup = new Promise<Uint8Array>((resolve, reject) => { this.#setup = { resolve, reject }; });
    this.#socket = await Bun.connect({
      unix: path,
      socket: {
        data: (_socket, data) => this.#receive(data),
        close: () => this.#lose('the X display closed the connection'),
        error: (_socket, error) => this.#lose(`the X display connection failed: ${error.message}`),
      },
    });
    const name = new TextEncoder().encode('MIT-MAGIC-COOKIE-1');
    const head = new Uint8Array(12 + name.length + pad(name.length) + cookie.length + pad(cookie.length));
    const view = new DataView(head.buffer);
    head[0] = 0x6c; // 'l': little-endian
    view.setUint16(2, 11, true);
    view.setUint16(6, name.length, true);
    view.setUint16(8, cookie.length, true);
    head.set(name, 12);
    head.set(cookie, 12 + name.length + pad(name.length));
    this.#socket.write(head);
    const reply = await Promise.race([setup, Bun.sleep(5_000).then(() => { throw new Error('the X display gave no setup reply within 5 s'); })]);
    this.#parseSetup(reply);
  }

  #parseSetup(bytes: Uint8Array): void {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (bytes[0] !== 1) {
      const reason = new TextDecoder().decode(bytes.subarray(8, 8 + bytes[1]!));
      throw new Error(`the X display refused the connection: ${reason || 'authentication failed'}`);
    }
    const vendorLength = view.getUint16(24, true);
    const formats = bytes[29]!;
    const screenAt = 40 + vendorLength + pad(vendorLength) + formats * 8;
    this.root = view.getUint32(screenAt, true);
    this.width = view.getUint16(screenAt + 20, true);
    this.height = view.getUint16(screenAt + 22, true);
    this.depth = bytes[screenAt + 38]!;
    let bpp = 0;
    for (let i = 0; i < formats; i++) {
      const at = 40 + vendorLength + pad(vendorLength) + i * 8;
      if (bytes[at] === this.depth) bpp = bytes[at + 1]!;
    }
    if (this.depth !== 24 || bpp !== 32) throw new Error(`the X display has depth ${this.depth} at ${bpp} bits per pixel; this client reads 24-bit color at 32`);
    if (bytes[30] !== 0) throw new Error('the X display sends images most significant byte first, which this client does not read');
  }

  #receive(data: Uint8Array): void {
    const joined = new Uint8Array(this.#buffer.length + data.length);
    joined.set(this.#buffer);
    joined.set(data, this.#buffer.length);
    this.#buffer = joined;
    if (this.#setup) {
      if (this.#buffer.length < 8) return;
      const length = 8 + new DataView(this.#buffer.buffer).getUint16(6, true) * 4;
      if (this.#buffer.length < length) return;
      const setup = this.#setup;
      this.#setup = null;
      setup.resolve(this.#buffer.slice(0, length));
      this.#buffer = this.#buffer.slice(length);
    }
    while (this.#buffer.length >= 32) {
      const view = new DataView(this.#buffer.buffer, this.#buffer.byteOffset, this.#buffer.byteLength);
      const kind = this.#buffer[0]!;
      const length = kind === 1 ? 32 + view.getUint32(4, true) * 4 : 32;
      if (this.#buffer.length < length) return;
      const packet = this.#buffer.slice(0, length);
      this.#buffer = this.#buffer.slice(length);
      const sequence = view.getUint16(2, true);
      const pending = this.#pending.get(sequence);
      if (kind === 1 && pending) { this.#pending.delete(sequence); pending.resolve(packet); }
      else if (kind === 0) {
        const error = `X error ${packet[1]} on request ${packet[10]}.${new DataView(packet.buffer).getUint16(8, true)}`;
        if (pending) { this.#pending.delete(sequence); pending.reject(new Error(error)); } else this.#error ??= error;
      }
      // Events: none is selected, so none is read.
    }
  }

  #lose(reason: string): void {
    this.#closed ??= reason;
    this.#setup?.reject(new Error(reason));
    this.#setup = null;
    for (const pending of this.#pending.values()) pending.reject(new Error(reason));
    this.#pending.clear();
  }

  #send(request: Uint8Array, reply: boolean): Promise<Uint8Array> | null {
    if (this.#closed || !this.#socket) throw new Error(this.#closed ?? 'the X display is not connected');
    new DataView(request.buffer).setUint16(2, request.length / 4, true);
    this.#sequence = (this.#sequence + 1) & 0xffff;
    const answer = reply ? new Promise<Uint8Array>((resolve, reject) => this.#pending.set(this.#sequence, { resolve, reject })) : null;
    this.#socket.write(request);
    return answer;
  }

  async extension(name: string): Promise<number> {
    const known = this.#extensions.get(name);
    if (known !== undefined) return known;
    const bytes = new TextEncoder().encode(name);
    const request = new Uint8Array(8 + bytes.length + pad(bytes.length));
    request[0] = 98;
    new DataView(request.buffer).setUint16(4, bytes.length, true);
    request.set(bytes, 8);
    const reply = await this.#send(request, true)!;
    if (reply[8] !== 1) throw new Error(`the X display has no ${name} extension`);
    this.#extensions.set(name, reply[9]!);
    return reply[9]!;
  }

  /** The pointer on the root window; also the round trip that reports an X error of the input sent before it. */
  async pointer(): Promise<{ x: number; y: number }> {
    const request = new Uint8Array(8);
    request[0] = 38;
    new DataView(request.buffer).setUint32(4, this.root, true);
    const reply = await this.#send(request, true)!;
    const error = this.#error;
    this.#error = null;
    if (error) throw new Error(`the X display refused the input: ${error}`);
    const view = new DataView(reply.buffer);
    return { x: view.getInt16(16, true), y: view.getInt16(18, true) };
  }

  /** XTEST FakeInput: motion to (x, y) on the root window, or a button going down or up. */
  async fake(type: number, detail: number, x = 0, y = 0): Promise<void> {
    const major = await this.extension('XTEST');
    const request = new Uint8Array(36);
    const view = new DataView(request.buffer);
    request[0] = major;
    request[1] = 2;
    request[4] = type;
    request[5] = detail;
    view.setUint32(12, type === MOTION_NOTIFY ? this.root : 0, true);
    view.setInt16(24, x, true);
    view.setInt16(26, y, true);
    this.#send(request, false);
  }

  /** BGRX pixels of the rectangle of the root window, row after row. */
  async image(rect: X11Rect): Promise<Uint8Array> {
    const request = new Uint8Array(20);
    const view = new DataView(request.buffer);
    request[0] = 73;
    request[1] = 2; // ZPixmap
    view.setUint32(4, this.root, true);
    view.setInt16(8, rect.x, true);
    view.setInt16(10, rect.y, true);
    view.setUint16(12, rect.w, true);
    view.setUint16(14, rect.h, true);
    view.setUint32(16, 0xffff_ffff, true);
    const reply = await this.#send(request, true)!;
    return reply.subarray(32, 32 + rect.w * rect.h * 4);
  }

  /** The cursor as XFIXES has it: premultiplied ARGB, its top-left corner on the screen. */
  async cursor(): Promise<{ x: number; y: number; w: number; h: number; argb: Uint32Array } | null> {
    let major: number;
    try { major = await this.extension('XFIXES'); } catch { return null; }
    if (!this.#extensions.has('XFIXES:version')) {
      const hello = new Uint8Array(12);
      hello[0] = major;
      hello[1] = 0;
      new DataView(hello.buffer).setUint32(4, 4, true);
      await this.#send(hello, true);
      this.#extensions.set('XFIXES:version', 4);
    }
    const request = new Uint8Array(4);
    request[0] = major;
    request[1] = 4;
    const reply = await this.#send(request, true)!;
    const view = new DataView(reply.buffer);
    const w = view.getUint16(12, true), h = view.getUint16(14, true);
    if (w === 0 || h === 0) return null;
    const x = view.getInt16(8, true) - view.getUint16(16, true), y = view.getInt16(10, true) - view.getUint16(18, true);
    return { x, y, w, h, argb: new Uint32Array(reply.slice(32, 32 + w * h * 4).buffer) };
  }

  close(): void {
    this.#closed ??= 'closed';
    this.#socket?.end();
  }
}

/** Draws the cursor's premultiplied ARGB over BGRX pixels of `rect`, and makes every pixel opaque. */
export function composite(pixels: Uint8Array, rect: X11Rect, cursor: { x: number; y: number; w: number; h: number; argb: Uint32Array } | null): void {
  for (let i = 3; i < pixels.length; i += 4) pixels[i] = 255;
  if (!cursor) return;
  for (let row = 0; row < cursor.h; row++) {
    const y = cursor.y + row - rect.y;
    if (y < 0 || y >= rect.h) continue;
    for (let col = 0; col < cursor.w; col++) {
      const x = cursor.x + col - rect.x;
      if (x < 0 || x >= rect.w) continue;
      const argb = cursor.argb[row * cursor.w + col]!;
      const alpha = argb >>> 24;
      if (alpha === 0) continue;
      const at = (y * rect.w + x) * 4, keep = 255 - alpha;
      pixels[at] = Math.min(255, (argb & 0xff) + Math.round(pixels[at]! * keep / 255));
      pixels[at + 1] = Math.min(255, ((argb >>> 8) & 0xff) + Math.round(pixels[at + 1]! * keep / 255));
      pixels[at + 2] = Math.min(255, ((argb >>> 16) & 0xff) + Math.round(pixels[at + 2]! * keep / 255));
    }
  }
}

/** The private desktop as `point` moves it: frames with the cursor, XTEST input, every button released at the end. */
export class X11PointerDesktop {
  #left = false;
  #right = false;
  #scrollCarry = 0;

  private constructor(private readonly x: X11Connection) {}

  static async open(target: X11PointerTarget): Promise<X11PointerDesktop> {
    const connection = await X11Connection.open(target);
    try {
      await connection.extension('XTEST');
    } catch (error) {
      connection.close();
      throw error;
    }
    return new X11PointerDesktop(connection);
  }

  get width(): number { return this.x.width; }
  get height(): number { return this.x.height; }

  async frame(rect: X11Rect): Promise<Uint8Array> {
    const [pixels, cursor] = await Promise.all([this.x.image(rect), this.x.cursor()]);
    const bgra = pixels.slice();
    composite(bgra, rect, cursor);
    return await new Bun.Image(bmp({ width: rect.w, height: rect.h, bgra })).jpeg({ quality: JPEG_QUALITY }).bytes();
  }

  position(): Promise<{ x: number; y: number }> {
    return this.x.pointer();
  }

  async apply(command: X11MouseCommand): Promise<void> {
    await this.x.fake(MOTION_NOTIFY, 0, command.position.x, command.position.y);
    if (command.leftDown !== this.#left) {
      await this.x.fake(command.leftDown ? BUTTON_PRESS : BUTTON_RELEASE, LEFT);
      this.#left = command.leftDown;
    }
    if (command.rightDown !== this.#right) {
      await this.x.fake(command.rightDown ? BUTTON_PRESS : BUTTON_RELEASE, RIGHT);
      this.#right = command.rightDown;
    }
    // One X wheel notch per model tick: positive ticks scroll up, as on macOS.
    this.#scrollCarry += command.scrollTicks;
    const notches = Math.trunc(this.#scrollCarry);
    this.#scrollCarry -= notches;
    for (let i = 0; i < Math.abs(notches); i++) {
      await this.x.fake(BUTTON_PRESS, notches > 0 ? WHEEL_UP : WHEEL_DOWN);
      await this.x.fake(BUTTON_RELEASE, notches > 0 ? WHEEL_UP : WHEEL_DOWN);
    }
    await this.x.pointer();
  }

  async releaseAll(): Promise<void> {
    if (this.#left) await this.x.fake(BUTTON_RELEASE, LEFT);
    if (this.#right) await this.x.fake(BUTTON_RELEASE, RIGHT);
    this.#left = this.#right = false;
    await this.x.pointer();
  }

  close(): void {
    this.x.close();
  }
}
