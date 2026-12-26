// Owns the watch for a machine that cannot be reached, which nothing announces when it can be again.
import { desktopShell } from './shell-platform';
import { pageAtRest, pageHidden } from './ws-client-utils';

/** How long a machine is left before it is asked again, and how long its answer may take. */
const EVERY_MS = 2_500;

/**
 * Asks a machine whether it is there while a socket to it does not open: the
 * system tries that one again after 1 s, then 2, 4, 8 and 16, and nothing says
 * that a train left its tunnel. Not while the page is hidden or nobody uses it,
 * where a machine that is off all day would keep a phone's radio up, nor in the
 * desktop shell, whose page may only ask its own core over HTTP. It says so once,
 * and is quiet until a socket opened: the retries know what else may be wrong.
 */
export class Lookout {
  #timer: ReturnType<typeof setTimeout> | null = null;
  #turn = 0;

  begin(url: string, there: () => void): void {
    if (this.#timer !== null || desktopShell()) return;
    const turn = this.#turn;
    const look = async (): Promise<void> => {
      const limit = new AbortController();
      setTimeout(() => limit.abort(), EVERY_MS);
      // Another origin's answer cannot be read, and says enough by coming.
      const answer = pageHidden() || pageAtRest() ? null
        : await fetch(new URL('/health', url), { mode: 'no-cors', cache: 'no-store', signal: limit.signal }).catch(() => null);
      if (turn !== this.#turn) return;
      if (answer?.ok || answer?.type === 'opaque') there();
      else later();
    };
    const later = (): void => { this.#timer = setTimeout(() => void look(), EVERY_MS); };
    later();
  }

  end(): void {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    this.#turn += 1;
  }
}
