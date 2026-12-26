// Owns how far the core's clock is from this device's, and who hears that it moved.

export class CoreClock {
  #offset = 0;
  /** How far `#offset` can be off: half the round trip that measured it, rounded up to cover the offset's own rounding. */
  #error = 0;
  #handlers = new Set<(offset: number) => void>();

  get offset(): number {
    return this.#offset;
  }

  onMoved(handler: (offset: number) => void): () => void {
    this.#handlers.add(handler);
    return () => this.#handlers.delete(handler);
  }

  /** The hello of a new socket measures it from nothing. The core read its clock halfway through the round trip, as far as this side can tell. */
  begin(now: number | undefined, sentAt: number, back: number): void {
    this.#offset = typeof now === 'number' ? Math.round(now - (sentAt + back) / 2) : 0;
    this.#error = Math.ceil((back - sentAt) / 2);
  }

  /**
   * A probe's hello measures the clocks again, for a device that corrected its own on a live socket, back from sleep.
   * Less than a second apart is round-trip noise, which would only make a counter skip. The middle of a trip is off by
   * at most half of it: a sample no more precise than the offset it would replace counts only when the two ranges
   * cannot meet, so slow hellos held behind an upload never swap one guess for another, while a clock set right still
   * shows.
   */
  retime(now: number | undefined, sentAt: number): void {
    if (typeof now !== 'number') return;
    const back = Date.now();
    const offset = Math.round(now - (sentAt + back) / 2);
    const error = Math.ceil((back - sentAt) / 2);
    const shift = Math.abs(offset - this.#offset);
    if (shift < 1000 || (error >= this.#error && shift <= error + this.#error)) return;
    this.#offset = offset;
    this.#error = error;
    for (const handler of this.#handlers) handler(offset);
  }
}
