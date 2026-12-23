import type { ProviderId, ThreadId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf } from '../errors.ts';
import { HANDOFF } from '../threads/handoff.ts';
import type { Entry } from './update-readings.ts';
import type { Resume } from './update-resume.ts';
import type { Target } from './update-program.ts';

/**
 * An update asked for while agents of its provider work. `background`: an
 * automatic update waits for the work agents at rest still run in the
 * background, turns going on meanwhile. `pause`: each running turn pauses at
 * its next tool boundary. `idle`: the pause limit passed, the paused turns
 * went on, and the update waits for none to run. `run`: the updater runs,
 * and the scheduler holds the agent's queued turns until it is done.
 */
export interface Drain {
  target: Target;
  before: Entry;
  automatic: boolean;
  phase: 'background' | 'pause' | 'idle' | 'run';
  limit: ReturnType<typeof setTimeout> | null;
  resume: ReturnType<typeof Promise.withResolvers<Resume | null>>;
  waitingFor: number;
  waitingThreadIds?: ThreadId[];
  /** Set once background work no longer holds the update: asked by hand, or past the background limit. */
  forced: boolean;
  bound: ReturnType<typeof setTimeout> | null;
  /** The agents released with background work still running, and that work, resumed after the update. */
  cut: Map<ThreadId, string>;
}

/** The journal setting a core that hands over leaves for the next one. */
const KEY = 'agent-updates-waiting';

interface WaitingUpdate { providerId: ProviderId; automatic: boolean }
interface WaitingRecord { at: number; updates: WaitingUpdate[] }

function isRecord(value: unknown): value is WaitingRecord {
  if (typeof value !== 'object' || value === null) return false;
  const record = value as Partial<WaitingRecord>;
  return typeof record.at === 'number' && Array.isArray(record.updates)
    && record.updates.every((update) => typeof update?.providerId === 'string' && typeof update.automatic === 'boolean');
}

/**
 * Leaves the updates still waiting for a turn, or for background work, to the
 * next core: the restart stops those turns, so nothing of the update began and
 * nobody would ask for it again.
 */
export function leaveWaiting(core: Core, updates: WaitingUpdate[]): void {
  try {
    core.journal.setSetting(KEY, { at: Date.now(), updates } satisfies WaitingRecord);
  } catch (error) {
    // The restart goes on: the offer stays listed and can be asked for again.
    core.log('warn', `agent updates not handed to the next core: ${messageOf(error)}`);
  }
}

/**
 * Starts what the previous core left waiting. Called before the restart
 * handoff resumes its turns: from this very call the scheduler holds those of
 * the agent, so its updater has none to wait for. The record goes first, so
 * an updater that takes the core down is not started again by each next one.
 */
export function startWaiting(core: Core): void {
  if (core.stopping || core.journal.isClosed()) return;
  const stored = core.journal.getSetting(KEY);
  if (stored === undefined || stored === null) return;
  core.journal.deleteSetting(KEY);
  if (!isRecord(stored) || Date.now() - stored.at > HANDOFF.maxAgeMs) {
    core.log('warn', 'the agent updates left waiting by the previous core are older than an hour or unreadable: none starts');
    return;
  }
  for (const { providerId, automatic } of stored.updates) {
    void startOne(core, providerId, automatic).catch((error: unknown) => {
      core.log('warn', `update of ${providerId} left waiting by the previous core: ${messageOf(error)}`);
    });
  }
}

async function startOne(core: Core, providerId: ProviderId, automatic: boolean): Promise<void> {
  const { handedOver } = core.updates;
  handedOver.add(providerId);
  try {
    // A program whose version is still being read has no update route yet, and one read can ask for the next.
    for (let read = core.providers.pendingVersion(providerId); read !== undefined; read = core.providers.pendingVersion(providerId)) await read;
    await core.updates.update(providerId, automatic);
  } finally {
    handedOver.delete(providerId);
    // Started, it holds those turns itself. Refused, they go on.
    if (!core.stopping && !core.journal.isClosed()) core.scheduler.retry();
  }
}
