export const strings = {

  palette: {
    placeholder: 'Search conversations, messages, projects, files or commands',
    searchAll: 'Search all',
    mentions: 'Mentions in messages',
    searching: 'Searching messages and attachments',
    searchFailed: 'Messages and attachments not searched on {machines}.',
    speakers: { user: 'You:', assistant: 'Agent:' },
    status: { idle: 'Idle', running: 'Running', queued: 'Queued', waiting: 'Needs you', error: 'Failed' },
    matchFields: { status: 'Status:', keywords: 'Keyword:', project: 'Project:', model: 'Model:', branch: 'Branch:', pr: 'Pull request:', machine: 'Machine:', parent: 'Parent conversation:' },
    /** A heading over conversations in one state: waiting on you, at work, the rest by recency, done, archived. */
    /** `needs` is the list's own "Needs you": the conversations that wait for an answer or an approval, apart from the work under way. */
    groups: { needs: 'Needs you', running: 'Running', finished: 'Recent', done: 'Done', archived: 'Archived' },
    /** Under a Needs you row: what it waits for, with the question or the command when the machine holds it. */
    asks: { question: 'Answer its question', permission: 'Allow or deny its request', questionWhat: 'Answer: {what}', permissionWhat: 'Allow or deny: {what}' },
    /** Beside a heading cut at its cap: how many rows it left out, and how to reach them. */
    moreOne: '1 more',
    more: '{count} more',
    moreHint: 'Type a name to find the others',
    projects: 'Projects',
    machines: 'Machines',
    /** Extra words a machine row answers to. */
    machineWords: 'machine computer server rename updates',
    back: 'Back to results',
    destination: { thread: 'Open conversation', project: 'Show conversations', mention: 'Open passage', command: 'Run command', file: 'Open file', machine: 'Machine settings', theme: 'Apply theme' },
    /**
     * Extra words each command row answers to: the ways people
     * name what the row does. Written per language, so a French query finds
     * French words; accents never count.
     */
    keywords: {
      newThread: 'draft start',
      addProject: 'folder open',
      importSession: 'transcript history resume',
      pin: 'favourite top',
      rename: 'title',
      retitle: 'title agent name',
      find: 'search text',
      copyAnswer: 'clipboard reply response',
      exportThread: 'download markdown html transcript save',
      panel: 'browser surface',
      subagents: 'subagent agent team workflow steps graph plan run',
      changes: 'git diff working tree',
      files: 'tree directory explorer',
      tasks: 'todo goal loop',
      trace: 'processes load',
      terminal: 'shell console powershell cmd bash',
      stash: 'composer aside later draft',
      sendAndDraft: 'composer submit',
      settings: 'preferences options',
      appearance: 'theme material buttons toolbar',
      keyboard: 'shortcut shortcuts keys hotkey chord wheel',
      composerAttach: 'file upload image picture',
      focusComposer: 'chatbox input type write focus',
      region: 'pane focus area move f6',
      threadStep: 'next previous conversation thread move',
      waiting: 'permission question request answer pending',
      projectStep: 'next previous project folder move',
      taskManager: 'cpu gpu ram memory disk storage network processes usage',
      stopAgents: 'halt kill cancel interrupt turns all',
      archived: 'archive restore unarchive old hidden',
      reopen: 'undo closed restore unarchive last',
      providers: 'accounts login install',
      pair: 'phone link devices',
      tour: 'onboarding guide tour intro',
      archive: 'close remove',
      plugin: 'plugin extension',
      colorTheme: 'theme color colour palette scheme'
    },
    /** The heading over the colour themes, each one a row that puts it in place. */
    colorThemes: 'Color themes',
    /** Beside the colour theme in use. */
    currentTheme: 'In use',
    /** The heading over the files of the open thread's project that match the query; one opens in the side panel. */
    fileHeading: 'Files',
    /** The keys the palette answers to, at its foot. */
    legend: { move: 'Move', pick: 'Open', close: 'Close' },
    find: 'Find in this conversation',
    terminal: 'Show or hide the terminal',
    commands: 'Commands',
    empty: 'Nothing matches.',
    newThread: 'New conversation',
    /** A subagent's row, after its title: the thread that started it, so two "Explore" rows read apart. */
    subagentOf: 'in {parent}',
    addProject: 'Add a project',
    importSession: 'Import a session',
    settings: 'Open settings',
    appearance: 'Appearance settings',
    keyboard: 'Keyboard shortcuts',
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
    stopAgents: 'Stop every agent',
    /** Asked before it, and said when nothing runs. */
    stopEvery: {
      title: 'Stop every agent?',
      one: '1 conversation is at work or goes on by itself later.',
      many: '{count} conversations are at work or go on by themselves later.',
      stays: 'Each one stops where it is, subagents included, on every connected machine. The conversations stay, and you can go on in them.',
      confirm: 'Stop',
      none: 'No agent is working.'
    },
    pin: 'Pin this conversation',
    unpin: 'Unpin this conversation',
    rename: 'Rename this conversation',
    retitle: 'Regenerate the title of this conversation',
    archive: 'Archive this conversation',
    themeDark: 'Theme: dark',
    themeLight: 'Theme: light',
    themeSystem: 'Theme: system'
  }
} as const;
