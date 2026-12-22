import { messageOf } from '../errors.ts';

const FIRST_RETRY_MS = 250;
const LAST_RETRY_MS = 60_000;

/**
 * Erases the secrets of removed records. Windows refuses to replace a file
 * another program is reading, so a failed erase is tried again until it lands
 * or `signal` aborts; the next start prunes once more. `prune` reads the live
 * records on each attempt, so a late one never erases a secret in use.
 */
export class SecretPruner {
  #timer: ReturnType<typeof setTimeout> | null = null;

  constructor(readonly prune: () => void, readonly log: (message: string) => void, readonly signal: AbortSignal) {
    signal.addEventListener('abort', () => this.#clear(), { once: true });
  }

  run(delayMs = FIRST_RETRY_MS): void {
    this.#clear();
    if (this.signal.aborted) return;
    try { this.prune(); }
    catch (error) {
      if (delayMs === FIRST_RETRY_MS) this.log(`${messageOf(error)}; erasing the removed secrets again shortly`);
      this.#timer = setTimeout(() => this.run(Math.min(delayMs * 2, LAST_RETRY_MS)), delayMs);
      this.#timer.unref?.();
    }
  }

  #clear(): void {
    if (this.#timer) clearTimeout(this.#timer);
    this.#timer = null;
  }
}
