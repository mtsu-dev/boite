export const strings = {

  trace: {
    exact: 'All child processes tracked',
    limited: 'Limited process tracking',
    finished: 'Finished',
    parent: 'Parent PID',
    cpuTime: 'CPU time',
    currentMemory: 'Memory now',
    active: (count: number) => `${count} active`,
    recorded: (count: number) => `${count} recorded`,
    exe: 'Executable',
    pid: 'PID',
    duration: 'Duration',
    cpu: 'CPU',
    memory: 'Peak memory',
    io: 'I/O',
    exit: 'Exit',
    live: 'live',
    empty: 'This conversation has launched no process yet.',
    /** Under the tracking line: what this machine can see of the processes, by `TraceCapability.reason`. */
    reason: {
      jobs: 'Every process this conversation launches is reported as it starts and ends, the ones its own processes launch included.',
      'port-failed': 'Every process this conversation launches is grouped, but their starts and ends are checked every half second: a very short one can be missed.',
      'jobs-unavailable': 'Windows could not group the processes here: only the ones the conversation launches directly are seen, and a very short one can be missed.',
      children: 'On this system only the programs the conversation starts itself are listed, not the programs those start.',
    },
    /** A command the machines of the group share out: where it stands, and on which machine. */
    build: { waits: 'waiting', machine: 'Machine', failed: 'Failed' },
    /** One row for the same command that ended the same way several times. */
    runs: '{count} runs',
    runsTitle: 'The same command ended the same way {count} times; the last run is shown.',
  }
} as const;
