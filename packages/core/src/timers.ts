/**
 * One-shot unref'd timer whose deadline only moves earlier until it fires.
 * Lets background sweeps sleep when idle and wake promptly on new work.
 */
export class DeadlineTimer {
  #timer: ReturnType<typeof setTimeout> | null = null;
  #due = Infinity;

  constructor(
    private readonly onFire: () => void,
    private readonly maxMs = 3_600_000,
  ) {}

  schedule(delayMs: number): void {
    const clamped = Math.max(0, Math.min(delayMs, this.maxMs));
    const due = performance.now() + clamped;
    if (this.#timer !== null && this.#due <= due) return;
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#due = due;
    this.#timer = setTimeout(() => {
      this.#timer = null;
      this.#due = Infinity;
      this.onFire();
    }, clamped);
    this.#timer.unref?.();
  }

  clear(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#due = Infinity;
  }
}
