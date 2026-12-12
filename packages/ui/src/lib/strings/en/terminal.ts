export const strings = {

  terminal: {
    title: 'Terminal',
    hide: 'Hide the terminal',
    close: 'Close the shell',
    resize: 'Resize the terminal',
    /** A tab, `Terminal 2`, named after its first shell as T3 Code does. */
    tab: 'Terminal {n}',
    tabs: 'Terminals',
    new: 'New terminal',
    splitRight: 'Split right',
    splitDown: 'Split down',
    closeTab: 'Close the tab',
    /** Ctrl+N, Ctrl+D or the buttons at the limit of `MAX_THREAD_TERMINALS`, and the disabled buttons' tooltip. */
    threadFull: 'This conversation already runs {max} shells. Close one to open another.',
    /** A split of a tab that holds `MAX_PANES` shells. */
    tabFull: 'A tab holds {max} shells at most. Open a new terminal instead.',
    scrollLeft: 'Scroll the tabs left',
    scrollRight: 'Scroll the tabs right',
    resizePanes: 'Resize the split',
    find: 'Find in the terminal',
    needsThread: 'Open a conversation to use the terminal.',
    /** The find counter's total once it reaches the highlight limit. */
    findMore: '{total}+',
    history: 'Recent commands',
    historySearch: 'Search commands',
    historyEmpty: 'No command in this shell\'s history yet',
    historyNone: 'No command matches',
    historyOld: 'This machine runs an older Boite that cannot list them',
    historyLoading: 'Reading the history',
    /** Under the list: what the keys do with the command picked. */
    historyHint: 'Enter runs it, Shift+Enter puts it at the prompt',
    running: 'A command is running',
    /** `exit 1`: the status of the last command, which failed. */
    failed: 'The last command failed (exit {code})',
    /** A command typed after `!` in the composer: it runs in the conversation's folder, no agent turn. */
    run: {
      menu: 'Run a shell command here, without the agent',
      hint: '<command>',
      keywords: 'run shell command terminal bash',
      intent: 'Runs in this conversation\'s folder, without the agent',
      ran: 'You ran',
      running: 'Running',
      stop: 'Stop the command',
      stopping: 'Stopping',
      stopped: 'Stopped',
      timedOut: 'Stopped: time limit reached',
      omitted: '{count} earlier characters left out',
      ownerOnly: 'Commands run only from the machine\'s own app, not from a paired device.',
      needsThread: 'Send a first message in this conversation before running a command.',
      commandRequired: 'Type a command after !.',
      textOnly: 'Commands take text only. Remove attachments and preview references first.',
      editing: 'Finish or cancel the message edit before running a command.',
      busy: 'This conversation already runs {max} commands. Wait for one to end.',
      offline: 'Reconnect this machine before running a command.'
    }
  }
} as const;
