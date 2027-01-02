export const strings = {

  /** The changes surface: `git status` of the thread's working directory. */
  changes: {
    clean: 'Working tree clean',
    noBranch: 'No branch',
    ahead: '{count} ahead',
    behind: '{count} behind',
    /** How many files a count of changes covers (`lib/change-count.ts`): "1 file, +7 −2". */
    files: '{count} files',
    oneFile: '1 file',
    noFile: '0 files',
    staged: 'Staged',
    binary: 'Binary file, nothing to show line by line',
    truncated: 'This file was cut short: the diff below is not the whole file.',
    loading: 'Reading the working tree',
    outsideRepository: 'This folder is outside a Git repository.',
    /** Outside Git, the list is what the agent's own calls changed (`files.changes`). */
    agentChanges: 'No Git repository here: these are the files this conversation changed.',
    agentClean: 'This conversation has not changed any file yet',
    /** The calls' edits could not be undone on the file as it is: the diff is those edits alone. */
    partial: 'This file changed after the agent edited it: below are its edits alone, not the whole file.',
    /** Only the right to run the file changed, or it did with its text. */
    executable: 'This file can now be run as a program.',
    notExecutable: 'This file can no longer be run as a program.',
    renamedFrom: 'Renamed from {path}',
    /** The toolbar's chip: every changed file, a pick scrolls the diff to it. */
    fileList: 'Changed files',
    /** The toolbar's button: a review request written in the message box, for the user to send. */
    review: 'Review',
    reviewTitle: 'Ask the agent to review these changes. The request goes in the message box for you to send.',
    reviewPrompt: 'Review the uncommitted changes in this working tree: read git status and git diff, new files included. List each problem on its own line, most important first, with its file and line: bugs, regressions, missing tests, unclear code. Do not edit, create or delete files, and do not commit.',
    status: {
      added: 'Added',
      modified: 'Modified',
      deleted: 'Deleted',
      renamed: 'Renamed',
      copied: 'Copied',
      untracked: 'Untracked',
      conflict: 'Conflict'
    }
  }
} as const;
