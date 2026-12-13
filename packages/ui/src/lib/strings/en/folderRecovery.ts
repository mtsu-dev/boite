export const strings = {

  /** The card in the composer's place of a live thread whose folder is gone, and its three ways out. */
  folderRecovery: {
    title: 'This conversation\'s folder is gone',
    body: 'Nothing runs here until it works in a folder again.',
    /** Behind the "i": `{path}` is the folder the thread worked in. */
    info: 'Boite looked for {path} and did not find it: it was deleted, moved or renamed.',
    /** After Check again, when the folder is still not there. */
    stillMissing: 'Still not found.',
    /** A sub-thread works where its parent does: the parent's card gets it working again. */
    subThread: 'Its parent conversation can bring it back.',
    check: 'Check again',
    choose: 'Choose another folder',
    worktree: 'Continue in a fresh worktree',
    /** Why Continue in a fresh worktree is out. */
    noWorktree: 'The project folder is not a git repository, so Boite cannot make a worktree there.',
    projectGone: 'The project folder is gone too.',
    /** The picker Choose another folder opens: the machine's projects, the thread's own checked. */
    /** Under the card's line: where the thread last worked, `{path}` its folder. */
    lastPlace: 'Last location:',
    /** What each way out gives, beside its button's name. */
    /** A way out's name before what it gives. */
    meansOf: '{name}:',
    chooseMeans: 'works in a project folder that exists, with the files already there.',
    /** `{branch}` is the thread's branch, checked out again from git. */
    worktreeMeans: 'a new copy of {branch} from git; only committed work comes back.',
    worktreeMeansDefault: "a new copy of the project's default branch from git; only committed work comes back.",
    notBack: 'Files that only lived in the missing folder do not come back by themselves: put the folder back, then Check again.',
    pickLabel: 'Continue in',
    noProject: 'No project with a folder on this machine'
  }
} as const;
