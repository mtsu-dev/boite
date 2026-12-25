import type { FleetRun, ProcessRecord } from '@boite/contracts';

/** One row of a thread's processes: a record, and how many runs of the same command it stands for. */
export interface ProcessRun { record: ProcessRecord; count: number }

/**
 * A thread's processes as its Processes panel lists them: running ones first,
 * then the newest. Finished runs of the same executable and command line that
 * ended with the same exit code fold into one row, the newest run's, so a
 * probe the core repeats does not push the rest out of sight. A running
 * process is never folded.
 */
export function processRuns(records: readonly ProcessRecord[]): ProcessRun[] {
  const ordered = [...records].sort((a, b) => Number(b.exitedAt === null) - Number(a.exitedAt === null) || b.startedAt - a.startedAt);
  const runs: ProcessRun[] = [];
  const folded = new Map<string, ProcessRun>();
  for (const record of ordered) {
    if (record.exitedAt === null) { runs.push({ record, count: 1 }); continue; }
    const key = JSON.stringify([record.exe, record.commandLine, record.exitCode]);
    const run = folded.get(key);
    if (run) { run.count += 1; continue; }
    const next = { record, count: 1 };
    folded.set(key, next);
    runs.push(next);
  }
  return runs;
}

/** Whether a build of the group ended. It `waits` and `runs` until then. */
export const buildEnded = (run: FleetRun) => run.state !== 'waits' && run.state !== 'runs';
