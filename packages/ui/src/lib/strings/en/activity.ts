export const strings = {

  activity: {
    goal: 'Goal',
    /** An agent's question it did not stop for (`boite ask`), docked above the composer like a goal. */
    question: 'Needs you',
    /** The pager of several questions waiting at the top of the composer. */
    questionOf: 'Question {index} of {total}',
    questionPrev: 'Previous question',
    questionNext: 'Next question',
    questionFold: 'Fold the question',
    questionUnfold: 'Open the question',
    /** The fold of the question the box answers: folding sets it aside, and the box writes an ordinary message. */
    questionSetAside: 'Fold the question and write a message',
    /** A sub-agent's question at the top of its parent's composer: whose it is, and the way into its conversation. */
    subagentAsks: 'Asked by {title}',
    openSubagent: 'Open',
    openSubagentHint: 'Open {title}',
    loop: 'Loop',
    tasks: 'Tasks',
    taskCount: '{done}/{total} tasks',
    goalDescription: 'Keep working toward an objective',
    loopDescription: 'Repeat a task a set number of times or on a schedule',
    goalUsage: 'Use /goal followed by an objective.',
    /** `/goal2`, a reviewed goal: a fresh reviewer must pass the work. */
    goal2: 'Reviewed goal',
    /** A reviewed goal the core started on a long prompt (the `auto-goal` experiment). */
    autoGoal: 'Automatic goal',
    /** Its label on a phone, where "Automatic goal" would leave no room for the objective. */
    autoGoalShort: 'Auto',
    goal2Description: 'Work toward an objective until a fresh reviewer passes it',
    goal2Usage: 'Use /goal-reviewed followed by an objective.',
    /** The goal's agent claimed completion and a reviewer conversation is checking it. */
    reviewing: 'Reviewing',
    reviews: 'Reviews',
    reviewRound: 'Review {round}',
    reviewRoundOf: 'Review {round} of {total}',
    reviewInProgress: 'Review {round} in progress',
    openReview: 'Open the reviewer conversation',
    pass: 'Pass',
    partial: 'Partial',
    fail: 'Fail',
    missing: 'No verdict',
    loopUsage: 'Use /loop 2 prompt for two iterations, or /loop 5m prompt for a schedule. Choose 1 to 1000 iterations.',
    intervalError: 'Loop intervals must be between 1 second and 24 hours.',
    active: 'Active',
    paused: 'Paused',
    complete: 'Complete',
    /** A goal's state, which French words in the masculine where a loop's are feminine. */
    goalState: { active: 'Active', paused: 'Paused', complete: 'Complete' },
    /** A goal whose agent stopped on a blocker and waits for the user's answer. */
    blocked: 'Waiting for your answer',
    blockedHint: 'Your next message resumes the goal.',
    reply: 'Reply',
    pause: 'Pause',
    /** The loop bar's one Stop while one of its turns runs. */
    stopLoop: 'Stop the turn and pause the loop',
    resume: 'Resume',
    remove: 'Remove',
    /** The Undo toast after the goal bar's X. */
    removedGoal: 'Removed goal "{text}"',
    removedLoop: 'Removed the loop',
    finish: 'Mark complete',
    every: 'Every {interval}',
    iterations: '{count} runs',
    iteration: 'Iteration {count}',
    iterationOf: 'Iteration {count} of {total}',
    history: 'Iteration history',
    noHistory: 'No completed iterations yet',
    allTasksDone: 'All tasks completed',
    waitingTasks: 'Waiting for next task',
    /** A `/goal2`'s checklist: what the user asked for, kept by another model. */
    checklist: 'Checklist',
    checklistWriting: 'Writing the checklist',
    checklistUpdating: 'Reading your message',
    checklistChecking: 'Checking the last turn',
    checklistAllDone: 'Everything you asked for is done',
    checklistCount: '{done}/{total} done',
    /** Zero or one done: French keeps the singular. */
    checklistCountOne: '{done}/{total} done',
    checklistUnavailable: 'No checklist',
    checklistOpen: 'To do',
    checklistNext: 'Next',
    checklistDone: 'Done',
    checklistDropped: 'Dropped',
    checklistDroppedCount: '{count} dropped',
    checklistHeld: 'Not confirmed after two tries, the final review decides',
    checklistSource: 'You wrote: {source}',
    openChecklist: 'Open the checklist conversation',
    checklistLoadFailed: 'The checklist could not load.',
    checklistInPanel: 'Show the checklist in the side panel',
    stopped: 'Stopped',
    running: 'Running',
    done: 'Done',
    error: 'Failed',
    pending: 'Pending',
    in_progress: 'In progress',
    completed: 'Completed',
    /** The first line of each Activity card: what kind of decision it is, so its verbs are expected, or what happened (an update). */
    kind: { permission: 'Permission', question: 'Question', request: 'Contact request', mail: 'Held message', failed: 'Failed', stopped: 'Stopped', done: 'Done', news: 'News' },
    /** Activity's filter over what needs the user, each type with its number; All lists every request. */
    filter: { label: 'Show requests by type', all: 'All', question: 'Questions', permission: 'Permissions', failed: 'Failures', contacts: 'Contacts' },
    /** In Activity's head: the list foot's middle click on Activity as a button, with how many it reads (finished threads and failures). */
    markFinished: 'Move to Done ({count})',
    markFinishedHint: 'Marks the threads their agent finished and the failures as read: they leave Activity, the finished ones go to Done. Nothing is archived. A middle click on Activity does the same.',
    /** Under a text cut at four lines in Activity: it unfolds in place, then folds back. */
    textAll: 'Show all',
    textLess: 'Show less'
  }
} as const;
