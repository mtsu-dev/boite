export const strings = {

  palette: {
    placeholder: 'Search threads, messages or commands',
    searchAll: 'Search all',
    mentions: 'Mentions in messages',
    searchFailed: 'Some messages could not be searched.',
    speakers: { user: 'You:', assistant: 'Agent:' },
    matchFields: { project: 'Project:', model: 'Model:', branch: 'Branch:', pr: 'Pull request:', machine: 'Machine:', parent: 'Parent thread:' },
    /** A heading over threads in one state: at work, a turn that ended, marked done, archived. */
    groups: { running: 'Running', finished: 'Finished', done: 'Done', archived: 'Archived' },
    projects: 'Projects',
    machines: 'Machines',
    /** Extra words a machine row answers to. */
    machineWords: 'machine computer server rename updates',
    /** Extra words a project row answers to: picking one starts a thread there. */
    newThreadWords: 'new thread start draft',
    find: 'Find in this thread',
    terminal: 'Show or hide the terminal',
    commands: 'Commands',
    empty: 'Nothing matches.',
    newThread: 'New thread',
    /** A subagent's row, after its title: the thread that started it, so two "Explore" rows read apart. */
    subagentOf: 'in {parent}',
    addProject: 'Add a project',
    importSession: 'Import a session',
    settings: 'Open settings',
    appearance: 'Appearance settings',
    providers: 'Providers and accounts',
    pair: 'Add a device',
    sidebar: 'Toggle the sidebar',
    panel: 'Toggle the right panel',
    trace: 'Show the trace',
    changes: 'Show the changes',
    files: 'Show the files',
    tasks: 'Show the tasks',
    subagents: 'Show the subagents',
    agents: 'Open the mochis',
    pin: 'Pin this thread',
    unpin: 'Unpin this thread',
    rename: 'Rename this thread',
    retitle: 'Regenerate the title of this thread',
    archive: 'Archive this thread',
    themeDark: 'Theme: dark',
    themeLight: 'Theme: light',
    themeSystem: 'Theme: system'
  }
} as const;
