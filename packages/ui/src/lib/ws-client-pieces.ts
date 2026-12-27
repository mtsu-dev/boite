// Owns what a WebSocket client sends: whole messages, and long requests in pieces that let the others through.
import { RPC_CHUNK_BYTES, RPC_CHUNK_MARK } from '@boite/contracts';
import type { SocketLike } from './client';
import type { Pending } from './ws-client-frames';
import { UPLOAD_FLOOR_BYTES_PER_S } from './ws-client-utils';

/** A tenth of a second on a link of 1 Mbit/s: what is said meanwhile waits for few of them. */
export const PIECE_CHARS = 16 * 1024;
/** How much longer than the quickest piece the others may take: beyond it they only wait in line on the way, and a tap behind them. */
const IN_LINE_MS = 100;
/** One travels while the core says that it has the other: with fewer the road would be empty in between. */
const FEWEST = 2;

interface Long { id: number; frame: string; at: number }

/** The way up to the core, on one socket at a time. */
export class Uplink {
  #socket: SocketLike | null = null;
  /** Bytes sent whole since the last frame arrived: the core answers nothing before it has read them. */
  #unheard = 0;
  #waiting: Long[] = [];
  /** The pieces that the core has not acknowledged, how much of its request it has with each, and when each left. */
  #left: { id: number; sent: number; total: number; at: number }[] = [];
  /** How many of those there may be, from how long they take. */
  #most = FEWEST;
  #quickest = Infinity;
  #slowed = 0;

  /** What waited for another socket is asked again by whoever asked it. */
  begin(socket: SocketLike): void {
    this.#socket = socket;
    this.#unheard = 0;
    this.#waiting = [];
    this.#left = [];
    this.#most = FEWEST;
    this.#quickest = Infinity;
  }

  send(frame: string, bytes: number): void {
    this.#socket?.send(frame);
    this.#unheard += bytes;
  }

  sendInPieces(id: number, frame: string, call: Pending): void {
    const one: Long = { id, frame, at: 0 };
    this.#waiting.push(one);
    call.signal?.addEventListener('abort', () => { if (this.#giveUp(one)) call.reject(new Error('given up')); }, { once: true });
    this.#go();
  }

  /** Whether part of it was still here. The core lets go of the part that it has once it reads that this is all. */
  #giveUp(one: Long): boolean {
    const at = this.#waiting.indexOf(one);
    if (at < 0) return false;
    if (one.at === 0) this.#waiting.splice(at, 1);
    // A line with nothing after it would say that this side has a piece of an answer.
    else one.frame = `${one.frame.slice(0, one.at)} `;
    this.#go();
    return true;
  }

  /**
   * How much longer than its deadline a question may go without an answer: it waits behind what was sent whole, a
   * picture on a slow uplink, for the time that takes at the slowest rate a link is still trusted with.
   */
  behindMs(): number {
    return Math.ceil((Math.max(0, this.#unheard - RPC_CHUNK_BYTES) / UPLOAD_FLOOR_BYTES_PER_S) * 1000);
  }

  /** Every frame that arrives passes here. True for one that only says that the core has a piece. */
  heard(raw: unknown, calls: Map<number, Pending>): boolean {
    this.#unheard = 0;
    if (typeof raw !== 'string' || !raw.startsWith(RPC_CHUNK_MARK)) return false;
    const line = raw.slice(0, raw.indexOf('\n') + 1);
    if (line.length < raw.length) {
      // A piece of an answer. The core has more on the way as it hears that they arrive.
      if (line.includes('"paced":true')) this.#socket?.send(line);
      return false;
    }
    // The line that went before the piece comes back, with nothing after it.
    const piece = this.#left.shift();
    if (!piece) return true;
    this.#learn(piece.at, performance.now());
    this.#go();
    // What waits for its turn behind it is not a silent call either.
    for (const id of new Set([piece.id, ...this.#waiting.map((one) => one.id)])) calls.get(id)?.touch();
    calls.get(piece.id)?.onSent?.(piece.sent, piece.total);
    return true;
  }

  #learn(left: number, now: number): void {
    const took = now - left;
    this.#quickest = Math.min(this.#quickest, took);
    if (took < this.#quickest + IN_LINE_MS) this.#most += 1;
    // Those that left before the last change say nothing of it.
    else if (took > this.#quickest + 2 * IN_LINE_MS && left > this.#slowed) {
      // As few as there can be and still slow: the road itself is.
      if (this.#most === FEWEST) this.#quickest = took;
      this.#most = Math.max(FEWEST, Math.floor(this.#most / 2));
      this.#slowed = now;
    }
  }

  /** The shortest one goes first, so that a text does not wait for a photo. Two at most are under way. */
  #next(): Long | undefined {
    const begun = this.#waiting.filter((one) => one.at > 0);
    return (begun.length < 2 ? this.#waiting : begun).reduce<Long | undefined>((best, one) =>
      best && best.frame.length - best.at <= one.frame.length - one.at ? best : one, undefined);
  }

  #go(): void {
    while (this.#left.length < this.#most) {
      const one = this.#next();
      if (!one) return;
      let end = Math.min(one.frame.length, one.at + PIECE_CHARS);
      const last = one.frame.charCodeAt(end - 1);
      // No letter is cut in two.
      if (last >= 0xd800 && last < 0xdc00) end -= 1;
      const more = end < one.frame.length;
      this.#socket?.send(`${RPC_CHUNK_MARK}{"id":${one.id},"more":${more}}\n${one.frame.slice(one.at, end)}`);
      this.#left.push({ id: one.id, sent: end, total: one.frame.length, at: performance.now() });
      one.at = end;
      if (!more) this.#waiting.splice(this.#waiting.indexOf(one), 1);
    }
  }
}
