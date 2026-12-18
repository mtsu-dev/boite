export const strings = {

  /** The composer's `@` menu: the project's files, the picked one written in as `@path`. */
  mention: {
    label: 'Files',
    empty: 'No file matches',
    /** `@` alone, before a word is typed: a folder with nothing in it, or no folder at all. */
    emptyFolder: 'This folder has no files yet',
    noFolder: 'This conversation has no folder to pick files from',
    more: '{count} more, keep typing',
    /** A file or a conversation given to the message as context, from its menu or dragged onto the box. */
    /** The `!` menu: the thread's project's open and in-progress incidents, the pick written in as `!12`. */
    incidentsLabel: 'Incidents',
    incidentsEmpty: 'No open incident has this number',
    incidentsNone: 'No open incident in this project',
    addToMessage: 'Add to message',
    dropHint: 'Drop on the message box',
    dropHintOrProject: 'Drop on the message box or another project'
  }
} as const;
