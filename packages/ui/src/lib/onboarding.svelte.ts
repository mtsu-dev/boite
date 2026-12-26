/*
 * The reactive face of `onboarding.ts`: whether the tour is on screen.
 *
 * It belongs to the window rather than to a machine's store, because that is
 * what it teaches: a device connected to three cores is still one screen, and
 * it goes through the tour once. `onboarding.ts` stays rune-free so the tests
 * and the storage helpers can be imported from anywhere.
 */

import { onboardingSeen, writeOnboarding } from './onboarding';

const mirror = $state<{ open: boolean; seen: boolean; drawn: boolean }>({ open: false, seen: onboardingSeen(), drawn: false });

/** Asked for from the palette or from Settings, rather than opened on its own. */
export function tourRequested(): boolean {
  return mirror.open;
}

/** Whether this device has already been through it. */
export function tourSeen(): boolean {
  return mirror.seen;
}

/** The same screens as the first launch. Nothing the user has set is undone. */
export function openTour(): void {
  mirror.open = true;
}

/** Finished at the last screen or skipped at the first: the device remembers either way. */
export function closeTour(): void {
  mirror.open = false;
  mirror.seen = true;
  writeOnboarding();
}

/** The card is on screen, until what this returns is called. */
export function tourDrawn(): () => void {
  mirror.drawn = true;
  return () => { mirror.drawn = false; };
}

/** What the card takes from the columns of a desktop window: `--tour-width` and a frame gap on each side of it. */
export function tourRoom(viewport: number): number {
  return mirror.drawn ? Math.min(440, Math.max(340, viewport * 0.32)) + 16 : 0;
}
