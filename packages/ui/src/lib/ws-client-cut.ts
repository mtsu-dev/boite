// Owns the calls asked for during a cut the page has not said yet.
import type { ClientState } from './client';

/** A cut shorter than this is over before anyone could use the word of it. */
export const CUT_UNSAID_MS = 1_000;

/**
 * For `CUT_UNSAID_MS` after a ready link drops, the page shows nothing of it (`ShownConnection`) and its buttons still
 * answer. What they ask meanwhile waits here, in order, instead of failing over a cut nobody was told of. It has not
 * left this device, so it is sent once, or refused as any call without a link is once the cut is said.
 */
export class UnsaidCut {
  #last: ClientState = 'idle';
  #waiting: (() => void)[] | null = null;
  #timer: ReturnType<typeof setTimeout> | undefined;

  /** The client's state, told once its handlers ran and its conversations are followed again: what waited may leave one. */
  follow(state: ClientState): void {
    const dropped = this.#last === 'ready' && state === 'connecting';
    this.#last = state;
    if (dropped) {
      this.#waiting = [];
      this.#timer = setTimeout(() => this.#end(), CUT_UNSAID_MS);
    } else if (state !== 'connecting') this.#end();
  }

  /** Runs `send` now, or at the end of the cut unless `signal` gave it up by then. */
  hold<T>(send: () => Promise<T>, signal?: AbortSignal): Promise<T> {
    const waiting = this.#waiting;
    if (waiting === null) return send();
    return new Promise((resolve, reject) => {
      waiting.push(() => { if (signal?.aborted) reject(new Error('given up')); else send().then(resolve, reject); });
    });
  }

  /** The link is back, the cut is said, or the client closed: `send` finds out which. */
  #end(): void {
    clearTimeout(this.#timer);
    const waiting = this.#waiting;
    this.#waiting = null;
    for (const send of waiting ?? []) send();
  }
}
