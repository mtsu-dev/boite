export const strings = {

  /** The tasks surface: the thread's activity, the agent's tasks, the project's todos. */
  tasks: {
    goalSection: 'Goal and loop',
    noActivity: 'No goal and no loop on this conversation: /goal sets an objective, /loop repeats a prompt',
    nextRun: 'Next run {time}',
    iterations: (count: number) => `${count} ${count === 1 ? 'iteration' : 'iterations'}`,
    agentSection: 'Agent tasks',
    todoSection: 'Project todos',
    noTodos: 'No todo on this project',
    // The panel head: the project's todos by state, the one count the surface stands for.
    headOpen: '{count} to do',
    headWaiting: '{count} awaiting you',
    headDone: '{count} done',
    headDoneOne: '{count} done',
    addPlaceholder: 'Add a todo',
    add: 'Add',
    /** Under the field while its title is over the limit: Enter and + add nothing until it is shorter. */
    tooLong: 'A todo holds at most {max} characters; this one has {count}. Shorten it to add it.',
    // The chip on a claimed card. Short enough to leave the card's own text
    // readable on a narrow panel; the whole sentence is its tooltip.
    awaiting: 'Awaiting you',
    awaitingHint: 'This card waits on your confirmation',
    markOpen: 'Move back to open',
    markClaimed: 'Mark it waiting on you',
    markDone: 'Confirm it is done',
    removeTodo: 'Remove this todo',
    // A claimed card's named button; the removal waits in the row's menu, with an undo.
    confirm: 'Confirm',
    todoMenu: 'More actions',
    removed: 'Removed "{text}"',
    collapse: 'Fold this section',
    expand: 'Unfold this section',
    /** The pull requests the agent asked Boite to watch (`boite pr watch`). */
    watchSection: 'Pull request watches',
    watchHint: 'Boite reads the pull request on GitHub about once a minute and wakes the agent when a check fails, the checks pass, a review or comment lands, the branch conflicts or it leaves the merge queue unmerged',
    watchNotRead: 'Not read yet',
    watchNoChecks: 'No checks',
    watchChecks: '{total} checks',
    watchRunning: '{count} running',
    watchFailed: '{count} failed',
    watchConflict: 'Conflicts with {base}',
    watchQueued: 'Merge queue, position {position}',
    watchRateLimited: 'GitHub rate limit · retry {time}',
    watchUnreachable: 'GitHub unreachable · retry {time}',
    stopWatch: 'Stop watching',
    stopWatchOf: 'Stop watching #{number}'
  }
} as const;
