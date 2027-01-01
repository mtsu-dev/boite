export const strings = {

  /** The panel on the right of the chat: its tab strip, its launcher, its surfaces. */
  rightPanel: {
    design: 'Design',
    backToChat: 'Back to chat',
    resize: 'Resize the panel. Double-click for the default width, again for your width',
    hide: 'Hide the panel',
    maximize: 'Maximize the panel',
    restore: 'Restore the panel',
    scrollLeft: 'Scroll the tabs left',
    scrollRight: 'Scroll the tabs right',
    closeTab: 'Close {title}',
    closeOthers: 'Close others',
    closeToRight: 'Close to the right',
    closeAll: 'Close all',
    trace: 'Processes',
    browser: 'Browser',
    changes: 'Changes',
    files: 'Files',
    file: 'File',
    tasks: 'Goal and todos',
    incidents: 'Incidents',
    apps: {
      heading: 'Panel apps', tab: 'App', details: 'App details',
      maintained: 'Maintained by', pin: 'Pin to project', pinned: 'Pinned to project', unpin: 'Unpin from project',
      sources: 'Data sources', pending: 'Awaiting approval ({count})', errors: 'Source errors ({count})',
      unavailable: 'Data unavailable',
      file: 'Project file', ownFile: 'File of this conversation', https: 'HTTPS address', thread: 'Conversation status and timestamps',
      allow: 'Allow', revoke: 'Revoke', decline: 'Decline',
      allowTitle: 'Allow {name} to read this source?',
      remove: 'Delete app', removeTitle: 'Delete {name}?',
      removeBody: 'This deletes the app, all its versions, saved state and data sources for everyone who sees it.'
    },
    device: 'Device',
    screen: 'Screen',
    window: 'Window',
    ownerOnly: "Only in the owner's app",
    /** A tab an agent opened behind the one the person was writing in. */
    asked: 'The agent opened this while you were writing',
    launcher: 'Open a panel',
    /** An empty panel's card on hover: the letter in its corner opens it too. */
    cardTitle: 'Open {name}, or press {key}',
    untitled: 'Browser',
    /** The open door's last row on a desktop, beside the head's own close. */
    /** The panel launcher's search (PanelSwitcher.svelte), and what it says when nothing matches. */
    findPanel: 'Find a panel',
    noPanelMatch: 'No panel matches',
    hiddenPanel: '{name} is hidden from this list.',
    /** The plain line under every panel's name in the launcher: what it holds. */
    roles: {
      design: 'Review artboards and send pinned feedback to the chat',
      incidents: "Incidents this agent created or resolved",
      tasks: "This conversation's goal, loop, todos and watches",
      trace: 'The programs this conversation runs', messages: 'What this agent and other agents wrote each other',
      coordination: 'Let other agents find and message this conversation',
      changes: 'What this conversation changed in the code, file by file', files: "Browse and read the project's files",
      browser: 'The web page this conversation and its agent look at', device: 'A phone or emulator screen the agent drives',
      screen: 'The game or program the agent runs now, live',
      desk: "This mochi's work now, its routines and its memory", agents: 'The helper agents this conversation started',
      terminal: "A command line in the project's folder", customize: 'Choose which panels this list offers'
    },
    /** The launcher's groups: the panels this thread used, newest first, then every panel by family. */
    groups: { used: 'Used in this conversation', work: 'Work', agents: 'Agents', tools: 'Tools' },
    /** A renamed row's tooltip: its name, then the name it had before. */
    formerly: {
      trace: '{name}, formerly Trace', tasks: '{name}, formerly Task manager', messages: '{name}, formerly Discussions',
      coordination: '{name}, formerly Linked threads', customize: '{name}, formerly Choose the buttons'
    }
  }
} as const;
