import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { ProcessRecord } from '../../../packages/contracts/src/index.ts';
import type { CoreClient } from '../../../packages/core/src/client.ts';

const GATE = join(import.meta.dir, '..', 'fixtures', 'wait-for-file.ts');
const TIMEOUT_MS = 15_000;

export interface WatchedProcess {
  /** What has the fake agent start it, in the prompt of a conversation that `client` subscribes to. */
  prompt: string;
  started: Promise<ProcessRecord>;
  exited: Promise<ProcessRecord>;
  /** Lets it end. */
  release(): void;
}

/**
 * A process of an agent that lives until the trace has shown it. Only Windows
 * tells of every process as it starts. Elsewhere the trace promises those that
 * still run when the core looks, and one that is gone at once may be missed.
 */
export function startWatched(client: CoreClient, folder: string): WatchedProcess {
  const file = join(folder, 'watched-process.release');
  const started = client.next('process.started', (record) => record.commandLine?.includes(file) ?? false, TIMEOUT_MS);
  const exited = started.then(({ pid }) => client.next('process.exited', (record) => record.pid === pid, TIMEOUT_MS));
  // Whoever awaits `started` hears why there was none.
  exited.catch(() => undefined);
  return { prompt: `[spawn:bun ${GATE} ${file}]`, started, exited, release: () => writeFileSync(file, '') };
}
