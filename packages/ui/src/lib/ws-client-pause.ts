// Owns the watch over an answer that is being written: a cut in the middle of it closes nothing and says nothing.
import { QUIET_CALL_MS, pageHidden } from './ws-client-utils';

/**
 * Words that stop coming are asked about as soon as a call that hears nothing,
 * once for each pause. A socket left to itself tries again after twice as long
 * each time: a cut of 6 s then lasted 11.
 */
export class Pause {
  #timer: ReturnType<typeof setTimeout> | null = null;
  #heardAt = 0;
  constructor(private readonly ask: () => void) {}

  /** Every frame passes here, with what it tells if it is an event. */
  heard(told: string | undefined): void {
    this.#heardAt = Date.now();
    if (told === 'turn.finished') this.end();
    else if (told === 'message.delta') this.#timer ??= setTimeout(this.#look, QUIET_CALL_MS);
  }

  readonly #look = (): void => {
    const left = this.#heardAt + QUIET_CALL_MS - Date.now();
    this.#timer = left > 0 ? setTimeout(this.#look, left) : null;
    // `resume()` checks the socket of a page that comes back.
    if (left <= 0 && !pageHidden()) this.ask();
  };

  end(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
  }
}
