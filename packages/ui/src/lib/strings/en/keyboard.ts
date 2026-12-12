export const strings = {

  /** The Keyboard settings page: the table, the file, and the commands the palette has no word for. */
  keyboard: {
    heading: 'Shortcuts',
    escapeKey: 'Esc',
    wheelKey: 'Wheel',
    intro: 'Click a shortcut, then press the keys you want instead. It applies at once on this machine.',
    search: 'Filter commands',
    groups: { general: 'General', surfaces: 'Side panel', thread: 'Thread and composer', jump: 'Go to a thread', theme: 'Theme', terminal: 'Terminal' },
    record: 'Press the keys',
    recordWheel: 'Hold the keys and turn the wheel',
    change: 'Change the shortcut',
    reset: 'Back to the default',
    resetAll: 'Reset all',
    clear: 'Remove the shortcut',
    conflict: '{chord} already runs "{command}". Move it here?',
    replace: 'Move it here',
    needsModifier: 'Hold Ctrl, Alt or Win with the key. A key alone, or with Shift only, is typing.',
    wheelNeedsModifier: 'Hold Ctrl, Alt or Win while you turn the wheel. The wheel alone, or with Shift only, scrolls.',
    wheelOnly: 'This one runs on the wheel: hold the keys, then turn it.',
    wheelHint: 'In the desktop app. Wheel up enlarges, wheel down shrinks.',
    noMatch: 'No command matches.',
    file: 'Shortcuts file',
    openFile: 'Open the file',
    copyPath: 'Copy the path',
    openFailed: 'Could not open the file: {reason}',
    fileHint:
      'Command ids to chords such as "mod+shift+k", or null to take a key away. mod is Ctrl here and Cmd on a Mac. Entries you leave out keep their default.',
    id: 'Id',
    none: 'Not set',
    custom: 'changed',
    problems: 'Shortcuts not applied',
    problemsHint: 'Boite left these lines of the file out and did not change it. Record another shortcut for the command, or fix the file and save.',
    /** A refused line: the command, then the keys the file asked for. */
    refusedFor: 'Not applied to "{command}"',
    refusedKeys: 'Keys in the file',
    wholeFile: 'The shortcuts file',
    recordOther: 'Record another shortcut',
    /** Why the core left a line out, in the words of the page. */
    refusals: {
      keyOnly: 'This command runs on keys: give it a key with Ctrl, Alt or Win, not the wheel.',
      twice: 'The same key is named twice.',
      misplaced: 'Only Ctrl, Alt, Shift or Win can come before the last key.',
      noKey: 'There is no key after the modifiers.',
      unknownKey: 'Boite does not know this key.',
      notChord: 'The value must be keys such as "mod+shift+k", or null to take the shortcut away.',
      notJson: 'The file is not valid JSON, so none of its lines apply.',
      notObject: 'The file must hold one object of command ids, so none of its lines apply.',
      unreadable: 'Boite could not read the file, so the default shortcuts apply.',
      unknownCommand: '"{id}" is not a Boite command.'
    },
    commands: {
      palette: 'Open the command palette',
      browser: 'Open the browser surface',
      changes: 'Open the changes surface',
      files: 'Open the file tree',
      tasks: 'Open the tasks surface',
      closeSurface: 'Close the active surface',
      stash: 'Stash the composer text, or take it back',
      sendAndDraft: 'Send the message',
      pin: 'Pin or unpin this thread',
      reopenThread: 'Reopen the thread archived last',
      copyAnswer: 'Copy the last answer',
      find: 'Find in this thread, or pick a new thread\'s project',
      terminalNew: 'New terminal',
      terminalSplit: 'Split the terminal right',
      terminalSplitVertical: 'Split the terminal down',
      terminalClose: 'Close the terminal',
      terminalFind: 'Find in the terminal',
      terminalHistory: 'Recent commands of the shell',
      terminalPreviousCommand: 'Go to the previous command',
      terminalNextCommand: 'Go to the next command',
      zoomWheel: 'Interface size with the wheel',
      /** `Go to thread 3`: the third row of the sidebar, as drawn. */
      thread: 'Go to thread {n}'
    }
  }
} as const;
