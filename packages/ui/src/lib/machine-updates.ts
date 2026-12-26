import { harnessOffered, type HarnessUpdate, type ServerUpdateStatus } from '@boite/contracts';
import { keptText } from './kept-words';

/**
 * What one row of the machine list says about its updates: Boite on that
 * machine and every agent there, read as one word. The most pressing wins, so
 * a row never says "Up to date" over an agent that failed to update.
 */
export type MachineUpdateState = 'failed' | 'updating' | 'available' | 'checking' | 'current';

/** Whether an agent's release is offered: shared with the core's `boite state` (contracts/src/harness-updates.ts). */
export { harnessOffered, harnessSkipped } from '@boite/contracts';

export interface MachineUpdates {
  /** Boite on a machine that updates itself; null on the computer the desktop app runs on, and before the first answer. */
  server: Pick<ServerUpdateStatus, 'phase'> & Partial<Pick<ServerUpdateStatus, 'error'>> | null;
  /** The desktop app's own updater, on the computer it runs on; null anywhere else. */
  app: { phase: string; error?: string | null } | null;
  agents: readonly HarnessUpdate[];
}

const BUSY = ['downloading', 'waiting', 'installing'];

export function machineUpdateFailures({ server, app, agents }: MachineUpdates) {
  return [
    ...(server?.phase === 'error' ? [{ source: 'server', reason: server.error ? keptText(server.error) : null } as const] : []),
    ...(app?.phase === 'error' ? [{ source: 'app', reason: app.error ?? null } as const] : []),
    ...agents.filter(update => update.state === 'failed')
      .map(agent => ({ source: 'agent' as const, name: agent.name, phase: agent.failedPhase, reason: agent.message && keptText(agent.message) })),
  ];
}

export function machineUpdateFailure(updates: MachineUpdates) {
  return machineUpdateFailures(updates)[0] ?? null;
}

export function machineUpdateState(updates: MachineUpdates): MachineUpdateState | null {
  const { server, app, agents } = updates;
  const phases = [server?.phase, app?.phase];
  if (machineUpdateFailure(updates)) return 'failed';
  if (phases.some((phase) => phase !== undefined && BUSY.includes(phase)) || agents.some((update) => update.state === 'updating')) return 'updating';
  // `ready` is the desktop app's downloaded release, waiting for a restart.
  if (phases.includes('available') || phases.includes('ready') || agents.some(harnessOffered)) return 'available';
  if (phases.includes('checking') || agents.some((update) => update.state === 'checking')) return 'checking';
  // An agent's successful check says nothing about Boite's own release.
  return phases.includes('current') ? 'current' : null;
}
