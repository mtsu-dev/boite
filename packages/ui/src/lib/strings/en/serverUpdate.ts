export const strings = {

  serverUpdate: {
    heading: 'Server',
    updates: 'Updates',
    current: 'Up to date',
    waiting: 'Waiting for work to finish',
    installing: 'Restarting the server',
    reconnecting: 'Reconnecting',
    progress: 'Server update download',
    release: 'What\'s new',
    details: 'Details',
    timing: 'The server updates and restarts, and agents carry on with their work. An agent update under way finishes first.',
    backup: 'Conversations and settings stay as they are. If startup fails, the previous version comes back.',
    reconnect: 'Connected devices reconnect automatically.',
    confirmTitle: 'Update {machine}?',
    confirmBody: 'Version {version} installs and the server restarts. Agents carry on with their work, and your conversations stay as they are.',
    manualTitle: 'Manual update',
    docker: 'After agents finish, run this in the Compose directory:',
    manual: 'Use the guide to update this installation.',
    legacy: 'Update it once manually to enable this button.',
    guide: 'Update guide',
    moved: 'Moved to Release from {version}: Nightly needs your confirmation.',
    movedInstalls: 'The Release installs by itself.',
    movedWaits: 'It stays on this build and waits for the next Release.'
  }
} as const;
