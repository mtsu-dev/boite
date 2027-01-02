import type { NativeProcessExit } from './platform/types.ts';

/**
 * The `exe` of a process nothing could name: Windows stops answering for an image's
 * full path once the process exits, and a Git Bash fork can be gone within 10 ms.
 */
export const UNNAMED_PROCESS = 'unknown';

/** Which native process a PID names, so a reused PID is not taken for the one recorded earlier. */
export interface ProcessIdentity {
  startedAt: number | null;
  incarnation: string | null;
}

export interface KnownProcess {
  identity: ProcessIdentity;
  incarnations: Set<string>;
  recordedAt: number;
  /** When this incarnation exited, so a thread that stays busy can drop it later. */
  exitedAt?: number;
}

/** True when `next` is a process the thread has not recorded under this PID yet. */
export function unseenIdentity(next: ProcessIdentity, previous: KnownProcess): boolean {
  if (next.incarnation !== null && previous.identity.incarnation !== null) {
    return !previous.incarnations.has(next.incarnation);
  }
  // An unknown event is kept conservative: today's occupant cannot identify
  // an earlier event for a short-lived process that has already exited.
  return next.startedAt !== null && previous.identity.startedAt !== null && next.startedAt > previous.identity.startedAt;
}

/** Whether a native exit is of this process, not of an earlier or later one on its pid. */
export function exitMatches(exit: Pick<NativeProcessExit, 'incarnation' | 'startedAt'>, identity: ProcessIdentity): boolean {
  if (exit.incarnation != null && identity.incarnation !== null && exit.incarnation !== identity.incarnation) return false;
  if (exit.startedAt != null && identity.startedAt !== null && exit.startedAt !== identity.startedAt) return false;
  // A pid-only exit cannot prove it belongs to a captured native incarnation.
  return exit.incarnation != null || exit.startedAt != null || identity.incarnation === null;
}
