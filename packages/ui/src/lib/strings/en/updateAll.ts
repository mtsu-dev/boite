export const strings = {
  updateAll: {
    heading: 'Updates',
    trigger: 'Updates available',
    busy: 'Updating',
    run: 'Update all',
    app: 'Update the app',
    retry: 'Try again',
    later: 'Remind me later',
    restarts: 'Boite downloads its release, then asks to restart. Conversations resume where they were.',
    summary: (count: number) => count === 1 ? '1 update' : `${count} updates`,
    downloading: (percent: number | null) => percent === null ? 'Downloading' : `Downloading ${percent}%`,
    ready: 'Restart to finish',
    restartsNext: 'Restart once the agents are done',
    waiting: 'Waits for work to finish',
    installing: 'Restarting',
    updating: 'Updating',
    whenFree: 'Installs automatically when conversations are free',
    waitingFor: (count: number) => count === 1 ? 'Waits for a conversation to pause' : `Waits for ${count} conversations to pause`,
    failed: 'Failed',
    done: 'Up to date',
    allDone: 'Everything is up to date',
    finish: 'Boite is ready: restart it to finish.',
    restart: 'Restart'
  }
} as const;
