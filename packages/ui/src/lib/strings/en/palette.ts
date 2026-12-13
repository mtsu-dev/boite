export const strings = {

  palette: {
    placeholder: 'Search threads, messages, files or commands',
    searchAll: 'Search all',
    mentions: 'Mentions in messages',
    searching: 'Searching messages and attachments',
    searchFailed: 'Messages and attachments not searched on {machines}.',
    speakers: { user: 'You:', assistant: 'Agent:' },
    matchFields: { project: 'Project:', model: 'Model:', branch: 'Branch:', pr: 'Pull request:', machine: 'Machine:', parent: 'Parent thread:' },
    /** A heading over threads in one state: at work, a turn that ended, marked done, archived. */
    /** `needs` is the list's own "Needs you": the threads that wait for an answer or an approval, apart from the work under way. */
    groups: { needs: 'Needs you', running: 'Running', finished: 'Finished', done: 'Done', archived: 'Archived' },
    /** Under a Needs you row: what it waits for, with the question or the command when the machine holds it. */
    asks: { question: 'Answer its question', permission: 'Allow or deny its request', questionWhat: 'Answer: {what}', permissionWhat: 'Allow or deny: {what}' },
    projects: 'Projects',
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
