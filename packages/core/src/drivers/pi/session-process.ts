import type { SpawnedChild } from '../../procs.ts';
import { exitWithin } from '../exit.ts';
import { releaseChild } from '../session-close.ts';
import type { SessionContext } from '../types.ts';
import type { CapturedProcessTree } from '../../platform/types.ts';

/** Let pi finish shutdown hooks before stopping an unresponsive process. */
export const PI_STOP_DEADLINE_MS = 9_000;
let reopenGraceMs = PI_STOP_DEADLINE_MS;

export function setPiReopenGraceForTests(ms: number | null): void {
  reopenGraceMs = ms ?? PI_STOP_DEADLINE_MS;
}

export async function stopPiChild(child: SpawnedChild, stopChild: SessionContext['stopChild']): Promise<void> {
  try {
    if (stopChild) await stopChild(child);
    else releaseChild(child);
  } catch {
    releaseChild(child);
  }
}

export function drainPiChild(child: SpawnedChild, exited: Promise<number | null>, stopChild: SessionContext['stopChild']): void {
  // EOF lets pi finish its hooks on every platform. On Windows kill() terminates it immediately.
  try { child.stdin.end(); } catch { /* the pipe is already gone */ }
  void exitWithin(exited, reopenGraceMs).then(code => code === undefined ? stopPiChild(child, stopChild) : undefined);
}

export async function finishPiDrain(tree: CapturedProcessTree | undefined, stopTools: boolean, exited: Promise<number | null>): Promise<void> {
  try {
    if (stopTools && tree) {
      await exited;
      await tree.stop();
    }
  } finally {
    tree?.release();
  }
}
