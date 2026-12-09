export const strings = {

  connection: {
    machine: 'Machine',
    local: 'This computer',
    current: 'Current machine',
    machines: 'machines connected',
    issues: 'need attention',
    manage: 'Manage machines',
    folder: 'Folder',
    browse: 'Browse folders',
    nativeBrowse: 'Choose in Windows Explorer',
    parent: 'Parent folder',
    emptyFolder: 'No subfolders',
    /** A typed path the machine cannot list, by why (`ProjectBrowseRefusedData`). */
    folderRefused: { missing: 'That folder does not exist.', 'not-a-folder': 'That is a file, not a folder.', unreadable: 'Boite cannot open that folder.' },
    unavailable: 'Could not connect',
    idle: 'Not connected',
    connecting: 'Connecting',
    ready: 'Connected',
    closed: 'Disconnected',
    offline: 'Offline',
    /** The remedy beside an offline machine (MachinesPage.svelte): it tries now. */
    reconnect: 'Reconnect',
    /** A machine named as a place, after a project or a thread (MachinePlace.svelte). */
    onMachine: 'on {name}',
    nameOffline: '{name} offline',
    label: 'Connection'
  }
} as const;
