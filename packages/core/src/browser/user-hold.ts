import { BROWSER_USER_HOLD_MS, type BrowserAction, type Principal } from '@boite/contracts';
import { refused } from '../errors.ts';

/**
 * A person driving a tab from the panel keeps it: for `userHold.ms` after
 * their last click, key or scroll, an agent command that would move the page's
 * focus, scroll it or change it is refused on that tab. Before, an agent that
 * asked the user to sign in and went on working clicked and typed in the very
 * page the user was typing in, and each action took the keyboard back.
 * Reads still answer, and the agent's other tabs are free.
 */
/** A test that alternates the user and the agent on one tab sets `ms` to 0 for its run. */
export const userHold = { ms: BROWSER_USER_HOLD_MS };

/**
 * What an agent does to a page that a person typing in it would feel.
 * `evaluate` stays free: agents and scripts read the page through it, and
 * blocking it would blind the agent while the user signs in.
 */
const MOVES_THE_PAGE: ReadonlySet<BrowserAction['kind']> = new Set([
  'click', 'hover', 'focus', 'scrollintoview', 'check', 'uncheck', 'fill', 'type', 'select', 'press', 'scroll',
  'navigate', 'history', 'resize', 'reset-viewport', 'preset', 'appearance',
]);

/**
 * The refusal of an agent command on a tab a person drives now, or null.
 * `open` counts when it reuses the tab, and `close` unless the user closes it.
 */
export function userHoldError(held: { id: string; userAt?: number }, action: BrowserAction, now = Date.now()): Error | null {
  const moves = MOVES_THE_PAGE.has(action.kind)
    || (action.kind === 'open' && action.reuse === true && action.manual !== true)
    || (action.kind === 'close' && action.manual !== true);
  if (!moves || held.userAt === undefined) return null;
  const since = now - held.userAt;
  if (since < 0 || since >= userHold.ms) return null;
  const left = Math.ceil((userHold.ms - since) / 1000);
  return refused(`the user is using browser tab ${held.id} in the panel (last input ${Math.round(since / 1000)} s ago), so ${action.kind} was not run there: wait for their answer, or for ${left} s without input, before acting on it again; snapshot and other reads still work, and another tab is free`);
}

/** Throws `userHoldError`'s refusal, if any. */
export function keepOffUserTab(held: { id: string; userAt?: number }, action: BrowserAction): void {
  const error = userHoldError(held, action);
  if (error) throw error;
}

/**
 * `manual` says a person opened or closed the tab from the panel, which the
 * hold lets through: only the owner's or a paired device's own call may say
 * so. An agent's or a plugin's command loses it, so it cannot close or reuse
 * the tab the user is typing in by claiming to be them.
 */
export function callerAction(action: BrowserAction, principal: Principal): BrowserAction {
  // A malformed action goes on as sent, to the command's own refusal naming it.
  if (principal === 'owner' || principal === 'session' || typeof action !== 'object' || action === null || !('manual' in action)) return action;
  const { manual: _claimed, ...rest } = action;
  return rest as BrowserAction;
}
