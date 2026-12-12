export const strings = {

  connection: {
    machine: 'Machine',
    local: 'This computer',
    current: 'Current machine',
    machines: 'machines connected',
    issue: 'needs attention',
    issues: 'need attention',
    manage: 'Manage machines',
    folder: 'Folder',
    browse: 'Browse folders',
    nativeBrowse: 'Choose in Windows Explorer',
    parent: 'Parent folder',
    emptyFolder: 'No subfolders',
    unavailable: 'Could not connect',
    idle: 'Not connected',
    connecting: 'Connecting',
    ready: 'Connected',
    closed: 'Disconnected',
    offline: 'Offline',
    /** A machine the user depends on that stopped answering (MachineStatus.svelte): worth a Reconnect, unlike Offline. */
    lost: 'Connection lost',
    /** The remedy beside an offline machine (MachinesPage.svelte): it tries now. */
    reconnect: 'Reconnect',
    /** A machine named as a place, after a project or a thread (MachinePlace.svelte). */
    onMachine: 'on {name}',
    nameOffline: '{name} offline',
    label: 'Connection'
  }
} as const;
