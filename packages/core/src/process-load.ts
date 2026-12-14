import type { ThreadId, ThreadLoad } from '@boite/contracts';
import type { MemoryProcess } from './memory-guard-logic.ts';
import type { ProcessPlatform } from './platform/types.ts';
import type { ProcessEntry } from './process-spawn-types.ts';
import type { ResourceCollection } from './resource-usage.ts';

/**
 * One thread's load from the platform's sample. Each process measured joins
 * `memory` for the memory guard: a registered one under its own name, an
 * unregistered one only where the platform may stop a process it did not start.
 */
export function measureLoad(
  platform: ProcessPlatform,
  resources: ResourceCollection,
  live: ReadonlyMap<number, ProcessEntry> | undefined,
  threadId: ThreadId,
  processes: number,
  memory?: MemoryProcess[],
): ThreadLoad {
  const sample = platform.sample(threadId);
  resources.sample(threadId, sample);
  if (sample === null) return { processes, cpuPercent: 0, memoryBytes: 0 };
  for (const measured of sample.workingSets ?? []) {
    const entry = live?.get(measured.pid);
    if (entry !== undefined) memory?.push({ threadId, pid: measured.pid, exe: entry.record.exe, bytes: measured.committedBytes ?? measured.bytes, root: entry.root });
    else if (!platform.memoryVictimsMustBeRegistered && !measured.sandboxed) memory?.push({ threadId, pid: measured.pid, exe: measured.exe ?? 'process', bytes: measured.bytes, root: false });
  }
  return { processes, cpuPercent: sample.cpuPercent, memoryBytes: sample.memoryBytes };
}
