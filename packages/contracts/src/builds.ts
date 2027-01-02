import type { ThreadId } from './ids';

// ---------------------------------------------------------------------------
// Builds: the machines of a group that run each other's, through the program
// `fleet` of each, and what the fleet of this machine runs for a thread.
// ---------------------------------------------------------------------------

/** Another machine of the group. `why`: the reason it does not lend itself, in English, missing when it does. */
export interface BuildLender {
  coreId: string;
  name: string;
  lends: boolean;
  why?: string;
}

export interface Builds {
  /** This machine has a fleet: without one it neither lends itself nor uses another. */
  fleet: boolean;
  /** The other machines may run their builds here, and this one there (`Settings.groupBuilds`). */
  lends: boolean;
  machines: BuildLender[];
}

/** One command given to the fleet from the checkout a thread works in. Times are seconds, as the fleet says them. */
export interface FleetRun {
  run: string;
  /** `waits`, `runs`, `ok`, `error`, or `exit` and its code (`exit 101`). */
  state: string;
  cmd: string;
  /** The machine it runs on, once it has one. */
  box: string | null;
  asked: number;
  began: number | null;
  secs: number | null;
  /** Processor seconds, once it ended. */
  cpu: number | null;
  /** What it waits for. */
  note: string;
}

export interface BuildsRpcMethods {
  /** An agent names its own thread. */
  'builds.list': { params: { threadId?: ThreadId }; result: Builds };
  /** The last asked first. While this client watches the thread, each change comes as `builds.ran`. */
  'builds.runs': { params: { threadId: ThreadId }; result: FleetRun[] };
}

export interface BuildsRpcEvents {
  'builds.ran': { threadId: ThreadId; runs: FleetRun[] };
}
