// Counts how a client's attempts failed between two ready sockets (`WsClient.outage`).
import type { ConnectionOutage } from './client';
import { pageHidden } from './ws-client-utils';

export type FailedPhase = 'beforeOpen' | 'timedOut' | 'afterOpen';

export class OutageCount {
  #failures: ConnectionOutage = none();

  note(phase: FailedPhase, ms: number): void {
    const failures = this.#failures;
    failures.fastestMs = failures.attempts === 0 ? ms : Math.min(failures.fastestMs, ms);
    failures.attempts += 1;
    failures[phase] += 1;
    if (pageHidden()) failures.hidden += 1;
    if (typeof navigator !== 'undefined' && navigator.onLine === false) failures.offline += 1;
  }

  /** The failures counted until a socket got ready, null for none; the count starts again. */
  take(): ConnectionOutage | null {
    const failures = this.#failures;
    this.#failures = none();
    return failures.attempts > 0 ? failures : null;
  }
}

function none(): ConnectionOutage {
  return { attempts: 0, beforeOpen: 0, timedOut: 0, afterOpen: 0, fastestMs: 0, hidden: 0, offline: 0 };
}
