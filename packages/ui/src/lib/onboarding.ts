import { desktopShell } from './shell-platform';

/*
 * The tour that opens once, the first time Boite runs on a device.
 *
 * What it remembers lives in `localStorage` beside the theme and the
 * experiments, never in the core: the tour teaches the screen in front of you,
 * and a phone paired to the same core has its own first launch and its own
 * screens. `lib/experiments.ts` is the model, storage refused included: a
 * browser that answers nothing shows the tour and forgets it, which is the
 * right failure.
 *
 * The record carries the version of the tour that was seen. Nothing re-opens
 * on an upgrade today, and the number is what a later build would read to
 * decide otherwise, rather than a boolean that could not.
 */

export const ONBOARDING_STORAGE_KEY = 'boite.onboarding';

/** Bumped when the tour changes shape, not when a sentence in it is reworded. */
export const ONBOARDING_VERSION = 8;

export interface OnboardingRecord {
  version: number;
  /** When the tour was last closed, skipped or finished alike. */
  at: number;
}

export type OnboardingStep = 'welcome' | 'profile' | 'agents' | 'usage' | 'reach' | 'quiet';

/**
 * The order they come in: what you talk to, who you are (the answer sets how
 * much the app shows), then how you talk to it, then what sits beside the
 * conversation, what it costs, how far it reaches, and how it behaves while
 * you work. The analytics question is not a screen: it waits for a quiet
 * moment after a first answer (`telemetry-ask.ts`).
 */
const ORDER: readonly OnboardingStep[] = ['welcome', 'profile', 'agents', 'usage', 'reach', 'quiet'];

/**
 * A phone runs no agent: it follows a computer's conversations. Its tour says
 * that and stops. The profile preset, the demos of the panel and the taskbar,
 * and the host's focus and audio switches all describe the computer, and stay
 * in the tour that opens there.
 */
const PHONE_ORDER: readonly OnboardingStep[] = ['welcome', 'reach'];

/** The width under which the app draws its phone layout, the one Settings switches on too. */
const PHONE_QUERY = '(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)';

/** Whether this window is the phone layout of a browser, never the desktop shell. */
export function onPhone(): boolean {
  if (desktopShell()) return false;
  return typeof window.matchMedia === 'function' && window.matchMedia(PHONE_QUERY).matches;
}

/** A phone held sideways: wider than the phone layout, still a touch screen with little height. */
const LANDSCAPE_PHONE_QUERY = '(pointer: coarse) and (max-height: 500px)';

/** Whether the tour is the phone's two screens: the phone layout, or a phone turned sideways. */
export function phoneTour(): boolean {
  return onPhone() || (!desktopShell() && typeof window.matchMedia === 'function' && window.matchMedia(LANDSCAPE_PHONE_QUERY).matches);
}

/** The screens this build shows, in order. A fresh array: the caller owns it. */
export function steps(phone = false): OnboardingStep[] {
  return [...(phone ? PHONE_ORDER : ORDER)];
}

/** What the device remembers, or null when the tour has never been closed here. */
export function readOnboarding(): OnboardingRecord | null {
  try {
    const raw = window.localStorage.getItem(ONBOARDING_STORAGE_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== 'object' || parsed === null) return null;
    const record = parsed as Partial<OnboardingRecord>;
    if (typeof record.version !== 'number' || !Number.isFinite(record.version)) return null;
    return { version: record.version, at: typeof record.at === 'number' ? record.at : 0 };
  } catch {
    return null;
  }
}

/** Closing the tour writes this, whether it was finished or skipped at the first screen. */
export function writeOnboarding(now = Date.now()): void {
  try {
    window.localStorage.setItem(ONBOARDING_STORAGE_KEY, JSON.stringify({ version: ONBOARDING_VERSION, at: now }));
  } catch {
    /* a browser that refuses storage sees the tour again, which is no worse than nothing */
  }
}

/** Whether this device has already been through it. */
export function onboardingSeen(): boolean {
  return readOnboarding() !== null;
}
