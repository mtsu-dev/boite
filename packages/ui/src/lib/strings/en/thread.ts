export const strings = {

  thread: {
    recoveryTitle: 'Prompt saved before restart',
    recoveryBody: 'This prompt has not been sent to the agent. Resume it with its saved model and account, or remove it from the queue.',
    recoveryTarget: 'Saved selection: {model} · {account}',
    recoveryResume: 'Resume prompt',
    recoveryDiscard: 'Remove from queue',
    resumeInterrupted: 'Resume',
    resumeWithModel: 'Resume with another model',
    resumeInterruptedBody: 'Continue the interrupted request.',
    resumeKnownReset: 'Quota resets at {time}.',
    resumeUnknownReset: 'The quota reset time is unknown.',
    resumeNoQuota: 'The selected account or model has no confirmed quota left.',
    retryCapacityTitle: 'Model at capacity',
    retryCapacityBody: 'Trying again in {time}, try {attempt} of {attempts}.',
    retryCapacityCancel: 'Stop retrying',
    retryLimitTitle: 'Usage limit reached',
    retryLimitBody: 'Resumes at {time}, once the limit has reset, in {in}.',
    retryLimitSwitchBody: 'Checking quota on the new selection before resuming.',
    retryLimitCancel: 'Do not resume',
    retryContinueTitle: 'Stopped before its answer',
    retryContinueBody: 'Resumes by itself in {time}, resume {attempt} of {attempts}.',
    contextDetails: 'Context',
    /** The composer's context reading at rest, beside its ring. */
    contextLeft: (percent: string) => `${percent}% context left`,
    contextLeftNamed: (percent: string) => `Context: ${percent}% left`,
    contextInput: 'Input',
    contextCache: 'Cached input',
    contextOutput: 'Output',
    contextUsed: 'Used',
    contextTokens: 'tokens',
    contextRemaining: (tokens: string) => `${tokens} tokens available`,
    contextRemainingCompact: (tokens: string) => `${tokens} tokens before auto-compaction`,
    contextOver: (tokens: string) => `${tokens} tokens over the limit`,
    contextOverCompact: (tokens: string) => `${tokens} tokens past the auto-compaction threshold`,
    /** The popup's heading: the share used, where the meter's chip says the share left. */
    contextPercentUsed: (percent: string) => `${percent}% used`,
    contextAutoCompact: 'Auto-compaction threshold.',
    contextAutoCompactWindow: (window: string) => `Auto-compaction threshold. The model supports ${window} tokens.`,
    contextNoBreakdown: 'This agent does not report a breakdown.',
    contextNoReading: 'No measurement received from this agent yet.',
    contextPending: 'Compacted. The new size is not measured yet.',
    contextMeasured: 'Last measurement',
    contextCompactions: 'Compactions',
    contextPrompts: 'Messages sent',
    cacheTitle: 'Prompt cache',
    cacheChipWarm: (left: string) => `Prompt cache warm, about ${left} left`,
    cacheChipMaybe: (most: string) => `Prompt cache maybe still warm, ${most} at most`,
    cacheChipCold: 'Prompt cache cold',
    cacheColdNote: 'The provider no longer keeps this conversation: the next message pays its full input again.',
    cacheCold: 'cold',
    /** The composer's chip, which has no heading to say what is cold. */
    cacheColdChip: 'cache cold',
    cacheLeft: (left: string) => `${left} left`,
    cacheMaybe: (left: string) => `maybe · ${left}`,
    cacheSwitched: 'Model or account changed.',
    cacheLifetime: 'Cache lifetime',
    cacheSourceReported: 'API',
    cacheSourceDocumented: 'docs',
    cacheRange: (lifetime: string, most: string) => `${lifetime} to ${most}`,
    cacheReadLast: 'Read last turn',
    minutes: (n: number) => `${n} min`,
    hours: (n: number) => `${n} h`,
    none: 'No conversation open',
    noneBody: 'Pick one on the left, or start a new one.',
    trace: 'Trace',
    work: 'Work details',
    workOf: 'Work details for {title}',
    workHint: 'Open steps, logs and results',
    workWait: 'Wait time {time}',
    /** Delegated agents' working time added up. */
    workTotal: '{time} in total',
    workEnded: 'No active work',
    workLog: 'Steps and logs',
    workResults: 'Captures and results',
    workMore: 'Show earlier steps',
    /** The header's button: it shows or hides the panel, whatever surface is in it. */
    panel: 'Panel',
    /** The closed door's tooltip: what a panel is, before its key. */
    panelHint: "Panels: this conversation's changes, files, browser and tools, beside the chat",
    panelMenu: 'Panels',
    /** The open door, which names the panel and switches it. */
    panelSwitch: '{name}: switch or close the panel',
    /** A thread menu's second level, named by what a user does there: the mochi rows, then the folder (branch, move, path, pull request). The new title sits by Rename. */
    manage: 'Move to a project or a mochi',
    /** The same with no mochi row (mochis off, none to give it to). */
    manageNoBot: 'Move to a project',
    /** The same with no move row (a phone that cannot move it, a thread that cannot move). */
    manageNoFolder: 'Give to a mochi',
    /** The same with neither: the folder's branch, path and pull request. */
    manageTitle: 'Folder and branch',
    /** `manage` when the header's branch row is in it: named after the move alone, nobody looks there for the branch. */
    manageBranch: 'Branch, or move to a project or a mochi',
    /** `manageNoBot` with the branch row. */
    manageBranchNoBot: 'Branch, or move to a project',
    /** `manageNoFolder` with the branch row. */
    manageBranchNoFolder: 'Branch, or give to a mochi',
    /** A desktop header's project crumb: back to the thread list, at this thread. */
    backToList: 'Back to the {project} conversations',
    terminalHint: "Terminal in this conversation's folder",
    cwd: 'Working directory',
    model: 'Model',
    defaultModel: 'Default model',
    renamePlaceholder: 'Conversation title',
    /** The draft's own heading, the project's name in the dropdown after it. */
    start: 'Start a conversation',
    inWorktree: 'in a worktree',
    inProject: 'in',
    /** Before the machine the draft's project is on, which ends the heading. */
    onMachine: 'on',
    /** Under a desktop draft's heading, before the folder's whole path: where the agent works. The box says the rest. */
    startIn: 'in',
    changeProject: 'Change project',
    /** The project dropdown's search field and what it says when no project matches. */
    searchProjects: 'Search projects',
    noProjectMatch: 'No project matches "{query}"',
    /** The header badge of a thread working in its own worktree; the title says where. */
    copyBase: 'Copy starting commit · {commit}',
    offlineBase: 'Remote unavailable at creation. Started from {ref}.',
    divergedBase: 'Branches diverged. Kept local {ref}.',
    branchHint: 'Working on this branch in its own folder',
  }
} as const;
