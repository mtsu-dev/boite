import type { BrowserCommandStep } from '@boite/contracts';

/**
 * What each step of a queued command may take before the command fails and
 * the conversation's next command runs; the work itself goes on unwatched.
 * `start`: a browser gets 60 s to answer its start (`START_TIMEOUT_MS` in
 * `browser/engines.ts`), then up to 30 s to restore its cookies.
 * `attach`: a few DevTools calls, each failing after 30 s (`browser/cdp.ts`).
 * `wake`: three sleep steps of 5 s, after a freeze of three more (`browser/sleep.ts`).
 * `act`: twice a DevTools call's 30 s, which covers a navigation (30 s, then 10 s
 * for the DOM), an evaluate (30 s and 5 s) and the longest wait an agent asks (15 s).
 */
export const BROWSER_STEP_MS: Readonly<Record<BrowserCommandStep, number>> = { start: 90_000, attach: 60_000, wake: 30_000, act: 60_000 };

/**
 * A recording runs between its commands, under no bound; its own commands
 * evaluate in the recorder's page with 60 s each (`browser/recorder.ts`), and a
 * stop waits for the encoder. They get what the agent's CLI still waits (120 s),
 * less a margin, so the agent hears which step failed.
 */
export const RECORDING_ACT_MS = 110_000;
