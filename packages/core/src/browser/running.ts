/*
 * A queued browser command while it runs, and the error its late work meets
 * once it was given up. See docs/internals/browser.md.
 */
import type { BrowserAction, BrowserCommandStep } from '@boite/contracts';
import { refused } from '../errors.ts';
import type { Tab } from './types.ts';

/** The late work of a command given up past a bound stops at its next step. */
export function abandoned(running: Running): Error {
  return refused(`browser ${running.action} was given up at its ${running.step} step; its late work stops here`);
}

/** A queued command while it runs: `status` reports it, and `enter` starts a step's bound. */
export interface Running {
  action: BrowserAction['kind'];
  tabId?: string;
  step: BrowserCommandStep;
  startedAt: number;
  stepStartedAt: number;
  /** Ended or given up: the work still running in the background moves no step. */
  done: boolean;
  /** Given up past a bound: its late work must not reach its next step. */
  abandoned: boolean;
  /** The tab its `act` step runs on, until that step settles. */
  acting?: Tab;
  /** Starts a step's bound; throws once the command was given up. */
  enter(step: BrowserCommandStep): void;
}
