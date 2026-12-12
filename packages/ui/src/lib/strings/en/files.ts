export const strings = {

  /** The file tree and the file viewer, the two surfaces reading the working directory. */
  files: {
    tree: 'Files of the working directory',
    noRoot: 'No working directory',
    filter: 'Filter',
    filterHint: 'Narrow the rows of the open folders: a closed folder is not searched',
    reading: 'Reading this directory',
    empty: "This conversation's folder is empty",
    noMatch: 'No row of the open folders matches. Open a folder to search it too.',
    failed: 'This directory could not be read. {reason}',
    capped: 'Only the first {count} entries of this directory are listed.',
    // The viewer and the editor, one file per tab.
    readFailed: 'This file could not be read. {reason}',
    notFound: 'File not found',
    notFoundDetail: 'Boite looked for {path} in {folder}.',
    notRegular: 'This file cannot be opened',
    notRegularDetail: '{path} is not a regular file: a socket, a pipe or a device has no text to show.',
    writeFailed: 'This file could not be saved. {reason}',
    writeDenied: 'Your account is not allowed to change it.',
    readDenied: 'Your account is not allowed to read it.',
    readingFile: 'Reading this file',
    noFile: 'This tab carries no path',
    truncated: 'This file was cut short at its size limit, so what is below is not the whole file and cannot be saved.',
    readOnly: "Saving a file is the owner's, so this one opens read only.",
    saving: 'Saving',
    unsaved: 'Unsaved changes',
    discardOne: 'Close {name} without saving?',
    discardMany: 'Close {count} files without saving?',
    discardBody: 'What was typed since the last save is lost.',
    discardConfirm: 'Close without saving',
    editorLabel: 'File contents',
    zoomIn: 'Zoom in',
    zoomOut: 'Zoom out',
    fit: 'Fit',
    actual: '1:1',
    natural: '{width} x {height}',
    picture: 'The picture of this file',
    download: 'Download this file',
    binary: 'Nothing here reads as text.',
    archive: 'A compressed file: download it to unpack it.'
  }
} as const;
