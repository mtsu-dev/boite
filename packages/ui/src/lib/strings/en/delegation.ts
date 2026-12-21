export const strings = {
  delegation: {
    off: 'Off',
    paused: 'Paused',
    heading: 'Subagents',
    headLive: '{count} at work',
    headDone: '{count} done',
    headDoneOne: '{count} done',
    headPaused: '{count} paused',
    hasQuestion: 'A subagent has a question',
    answerQuestion: 'Open {title} to answer',
    nativeHeading: 'Started by the provider',
    nativeNoResult: 'No result reported yet.',
    processHeading: 'Started from a command',
    processResult: 'Progress and results are in the command output.',
    nativeStatus: { running: 'Working', done: 'Completed', error: 'Failed', stopped: 'Stopped', unknown: 'Status unknown' },
    parent: 'Parent conversation',
    configure: 'Settings',
    enabled: 'Let this conversation start subagents',
    enabledHint: 'The agent can hand parts of a task to other agents. Each one works in its own conversation and reports back here. Workflow runs are not affected by this switch.',
    anyModel: 'Let the agent choose the model',
    anyModelHint: 'For each task the agent picks a model and how hard it thinks, for example Codex for a code review. Off, subagents use this conversation\'s model or the models below.',
    profiles: 'Suggested models',
    profilesHint: 'The agent sees these by name. Add one to suggest a model and reasoning level for a kind of task.',
    /** The owner's one route for every conversation and mochi, when a spawn or a workflow step names no model. */
    defaultModel: 'Default subagent model',
    defaultModelHint: 'For every conversation and mochi: subagents and workflow steps run on it when the agent names neither a model nor a profile, a mochi\'s only if its subagent settings allow this model. Otherwise they run on their conversation\'s own model.',
    defaultModelUnset: 'Each conversation\'s own model',
    defaultModelChoose: 'Choose a model',
    defaultModelClear: 'Clear',
    empty: 'No subagents yet. The agent can hand parts of a task to subagents or run a workflow, a plan of steps: ask it to split the work. Each subagent and each run appears here: open one to follow it.',
    /** Under the empty list, when the conversation started a council: its members are not listed here. */
    councilElsewhere: 'The council members of this conversation answer in its salon.',
    /** Over a long list: it keeps the subagents and runs whose title holds the words. */
    filter: 'Filter by title',
    noMatch: 'No subagent or run matches the filter.',
    /** The header's chip while the subagents are paused: what it means and where it leads. */
    headerPaused: 'Subagents are paused. Open the Subagents tab to resume them.',
    addProfile: 'Add a model',
    profileName: 'Model {count}',
    profileLabel: 'Model for the subagent',
    removeProfile: 'Remove this model',
    pause: 'Pause subagents',
    resume: 'Resume subagents',
    resumeOnComputer: 'Subagents are paused. Resume them from the computer running Boite.',
    backToTeam: 'Back to the subagents',
    send: 'Send to the subagent',
    /** The grouped row where subagents started: how many, then where they stand, one count per state. */
    groupOne: '1 subagent',
    group: '{count} subagents',
    countWorking: '{count} working',
    countAskingOne: '1 needs you',
    countAsking: '{count} need you',
    countDone: '{count} done',
    countDoneOne: '{count} done',
    failed: '{count} failed',
    stopped: '{count} stopped',
    stoppedOne: '{count} stopped',
    elapsed: 'Elapsed time',
    /** One subagent's mark in the unfolded list. */
    /** The tooltip of the chip beside a subagent's model, so the two read apart. */
    effortTitle: 'Reasoning level: {level}',
    rowState: { working: 'Working', asking: 'Needs you', done: 'Done', failed: 'Failed', stopped: 'Stopped' },
    /** The line above the composer while the thread waits on work it sent, before the names. */
    waitingOne: 'Waiting on 1 subagent',
    waiting: 'Waiting on {count} subagents',
    waitingWorkflowOne: 'Waiting on 1 workflow',
    waitingWorkflows: 'Waiting on {count} workflows',
    waitingMixed: 'Waiting on {count} subagents and workflows',
    showTeam: 'View subagents',
    stoppedStatus: 'Stopped',
    failedStatus: 'Failed',
    /** Its turn ended on its own background work, which wakes it: not finished. */
    waitingStatus: 'Waiting',
    /** That work ended without waking it: its result never came. */
    interruptedStatus: 'Interrupted',
    interrupted: '{count} interrupted',
    resumeAgent: 'Resume',
    resumeAgentHint: 'Ask this subagent to check how its background work ended and finish its task',
    /** What Resume sends the interrupted subagent. */
    resumeAgentText: 'Your background work ({what}) ended without waking you: {reason}. Check how it ended, then finish your task.',
    resultLabel: 'Result',
    activeSection: 'Active',
    finishedSection: 'Ended',
    /** A subagent started on another machine of the group: the chip's tooltip. */
    runsOn: 'Runs on {machine}',
    /** Why that subagent's row does not open: this window has no connection to its machine. */
    machineAway: '{machine} is not connected here. Connect it in Settings, Machines and updates to open this subagent.'
  }
} as const;
