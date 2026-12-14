/*
 * The analytics question, asked once per device at a quiet moment rather than
 * on the way to the first message.
 *
 * A quiet moment: the tour is closed, the conversation is on screen with
 * nothing over it, an answer has come back since the app opened, and the
 * conversation in front has stayed idle for `CALM_MS`. The core says whether
 * its owner still has to choose (`TelemetryState.undecided`); an admin
 * policy that sets analytics leaves nothing to ask. "Not now" is remembered
 * here, beside the tour's record, so the question never comes back on its
 * own: Settings, General, Privacy and analytics keeps the choice.
 */

export const TELEMETRY_ASK_STORAGE_KEY = 'boite.telemetryAsk';

/** How long the conversation in front stays idle before the question comes. */
export const CALM_MS = 6000;

export interface CalmState {
  /** The machine in front is the owner's, connected. */
  owner: boolean;
  /** The tour is on screen or about to be. */
  touring: boolean;
  /** The conversation page is in front, with no dialog or palette over it. */
  chatInFront: boolean;
  /** A conversation answered since the app opened. */
  answered: boolean;
  /** The conversation in front is running or queued. */
  working: boolean;
  /** An admin policy decides analytics on this machine. */
  managed: boolean;
}

/** Whether this is a moment the question may start counting down to. */
export function calm(state: CalmState): boolean {
  return state.owner && !state.touring && state.chatInFront && state.answered && !state.working && !state.managed;
}

/** Whether this device already put the question off. */
export function askDismissed(): boolean {
  try {
    return window.localStorage.getItem(TELEMETRY_ASK_STORAGE_KEY) !== null;
  } catch {
    return false;
  }
}

/** "Not now": the device remembers it, and the question stays in Settings. */
export function dismissAsk(now = Date.now()): void {
  try {
    window.localStorage.setItem(TELEMETRY_ASK_STORAGE_KEY, JSON.stringify({ at: now }));
  } catch {
    /* a browser that refuses storage is asked again at the next quiet moment, which is no worse than nothing */
  }
}
