export const strings = {

  threadExport: {
    menu: 'Export...',
    title: 'Export conversation',
    format: 'File format',
    options: 'Include in export',
    markdown: 'Markdown (.md)',
    html: 'HTML (.html)',
    tools: 'Include tool calls',
    diffs: 'Include diffs',
    thinking: 'Include thinking',
    copy: 'Copy Markdown',
    download: 'Download',
    share: 'Share',
    loading: 'Reading conversation...',
    loadingPages: 'Reading conversation ({count} pages)...',
    loadingMessages: 'Reading messages ({done}/{total})...',
    loadingTools: 'Reading tool calls ({done}/{total})...',
    savedTo: 'Saved to {path}',
    shareReady: 'Export ready. Tap Share to save.',
    failed: 'Could not export the conversation',
    notConnected: 'Not connected',
    connectionChanged: 'Connection changed while reading the conversation',
    incompleteHistory: 'Could not read the complete conversation history',
    incompleteMessage: 'Could not read the complete message {id}',
    incompleteTool: 'Could not read tool call "{name}" in message {id}: {reason}',
    incompleteToolDiffsUpgrade: 'Could not read diffs from tool call "{name}" in message {id} because this machine runs an older Boite core without diff-only projection. Update Boite on that machine and try again ({reason}).',
    desktopTooLarge: 'Desktop downloads are limited to {limit} MiB. Download from the web app, turn off export options, or copy the Markdown.',
    doc: {
      conversation: 'Conversation',
      project: 'Project',
      model: 'Model',
      branch: 'Branch',
      exported: 'Exported',
      user: 'User',
      script: 'Script',
      assistant: 'Assistant',
      system: 'System',
      thinking: 'Thinking',
      question: 'Question',
      answer: 'Answer',
      error: 'Error',
      attachment: 'Attachment',
      input: 'Input',
      output: 'Output',
      unverifiedBinaryDiff: 'Binary patch integrity was not verified (exceeds the 4 MiB verification limit).',
    },
  },

  chat: {
    accepted: 'Request accepted',
    responseStarted: 'The agent started answering',
    working: 'Working',
    writing: 'Writing',
    stopped: 'Stopped',
    inputTokens: '{count} input tokens',
    outputTokens: '{count} output tokens',
    cacheTokens: '{read} read from the cache, {write} written to it',
    /** The footer of a turn: `Working 12s`, then `Worked 4m 41s`. */
    workingFor: 'Working for {time}',
    workedFor: 'Worked for {time}',
    /** The footer of a turn the user stopped: it reads at rest, unlike a finished one. */
    stoppedAfter: 'Stopped after {time}',
    /** Beside a turn's time: how long it stood on the user's answer, which that time leaves out. */
    waitedForYou: 'waited {time} for you',
    /** A running turn whose machine is out of reach: how old the last word from it is (`{time}` is "28m ago"). */
    lastUpdate: 'Last update {time}',
    lastUpdateNow: 'Last update just now',
    compacting: 'Compacting conversation',
    compactionElapsed: 'Elapsed: {time}',
    turnOwnTime: 'This reply alone: {time}',
    /** A request carried over several turns: its line names the total, then this reply's share beside it. */
    workedForTotal: 'Worked for {time} in total',
    workingForTotal: 'Working for {time} in total',
    turnOwnShare: 'this reply {time}',
    turnDetails: 'this turn',
    compactedFor: 'Compacted in {time}',
    compactionFailed: 'Compaction failed',
    compactionStopped: 'Compaction stopped',
    progress: { starting: 'Starting agent', thinking: 'Thinking', compacting: 'Compacting context', retrying: 'Retrying request', tool: 'Running tool', working: 'Receiving activity', waiting: 'Waiting for provider' },
    providerSignal: 'The provider last answered {time} ago',
    noActivity: 'No new activity for {time}',
    /** The jump button once something arrived below the reader. */
    newMessage: '1 new message',
    newMessages: '{count} new messages',
    findPlaceholder: 'Find in conversation',
    findNone: 'No match',
    findSearching: 'Searching',
    findCount: '{at} of {total}',
    findPrevious: 'Previous match (Shift+Enter)',
    findNext: 'Next match (Enter)',
    /** The count opens every match as a list, by day: the time, who wrote it, the words around it. */
    findListShow: 'Show every match',
    findListHide: 'Hide the matches',
    findListLabel: 'Matches in this conversation',
    findListMore: '{count} more: narrow the search to see them',
    findAuthor: { user: 'You', assistant: 'Agent', system: 'Boite' },
    findScript: 'Script',
    /** The cross, and Escape: the search is given up and the reader goes back where they were reading. */
    findCancel: 'Close and go back to where you were (Escape)',
    finishedAt: 'done {time}',
    failedAt: 'failed {time}',
    stoppedAt: 'stopped {time}',
    /** `{what}` is a list of `backgroundOne` and `backgroundMany` joined by `backgroundJoin`. */
    backgroundRunning: '{what} still running',
    forkOrigin: 'Forked from', forkReturn: 'Send conclusions back', forkSummary: 'Conclusions for the original conversation',
    forkReturned: 'Conclusions sent to the original conversation', forkSourceUnavailable: 'Original conversation unavailable',
    forkNative: 'Native context preserved', forkSeeded: 'Visible history copied',
    backgroundJoin: ', ',
    backgroundOne: { shell: '{count} shell', agent: '{count} agent', monitor: '{count} monitor', workflow: '{count} workflow', other: '{count} task' },
    backgroundMany: { shell: '{count} shells', agent: '{count} agents', monitor: '{count} monitors', workflow: '{count} workflows', other: '{count} tasks' },
    backgroundStop: 'Stop the agent and what it runs in the background',
    /** The chip on a tool card whose work went on in the background. */
    backgroundChip: 'in the background',
    /** A call's line while it runs and once it ran; `{subject}` is a file name, a pattern, a host or a program. */
    toolLive: { command: 'Running {subject}', read: 'Reading {subject}', edit: 'Editing {subject}', write: 'Writing {subject}', search: 'Searching {subject}', fetch: 'Fetching {subject}', web: 'Searching the web for {subject}', agent: 'Delegating {subject}', other: 'Running {subject}' },
    toolDone: { command: 'Ran {subject}', read: 'Read {subject}', edit: 'Edited {subject}', write: 'Wrote {subject}', search: 'Searched {subject}', fetch: 'Fetched {subject}', web: 'Searched the web for {subject}', agent: 'Delegated {subject}', other: 'Used {subject}' },
    /** The line of a call whose input names nothing to show. */
    toolBare: { command: 'Ran a command', read: 'Read a file', edit: 'Edited a file', write: 'Wrote a file', search: 'Searched the code', fetch: 'Fetched a page', web: 'Searched the web', agent: 'Delegated a task', other: 'Used a tool' },
    /** `Running {subject}` for a command whose program has no name. */
    toolCommandWord: 'a command',
    /** Beside the call a turn at work is at: how many others run with it. */
    toolBesides: 'and {count} more',
    /** A folded run of calls: one clause per kind, joined into one sentence. */
    toolRunOne: { command: 'Ran {count} command', read: 'Read {count} file', edit: 'Changed {count} file', search: 'Searched the code once', fetch: 'Fetched {count} page', web: 'Searched the web once', agent: 'Delegated {count} task', other: 'Used {count} tool', attempt: 'Attempted {count} call' },
    toolRunMany: { command: 'Ran {count} commands', read: 'Read {count} files', edit: 'Changed {count} files', search: 'Searched the code {count} times', fetch: 'Fetched {count} pages', web: 'Searched the web {count} times', agent: 'Delegated {count} tasks', other: 'Used {count} tools', attempt: 'Attempted {count} calls' },
    toolRunJoin: ', ',
    toolRunLast: ' and ',
    toolRunShow: 'Show each call',
    toolRunHide: 'Hide the calls',
    toolIssueOne: '{count} unsuccessful call',
    toolIssueMany: '{count} unsuccessful calls',
    system: 'System',
    toolInput: 'Input',
    showCommand: 'Show command',
    hideCommand: 'Hide command',
    toolOutput: 'Output',
    toolDocuments: 'Documents',
    /** Under a text the core cut because its message was too heavy to send whole. */
    textOmitted: 'This message is too long to show in full. {count} characters are left out.',
    /** The chip on a folded card: `1 diff`, `2 diffs`, `1 doc`, `3 docs`. */
    documentChip: {
      diff: '{count} diff',
      diffs: '{count} diffs',
      doc: '{count} doc',
      docs: '{count} docs'
    },
    documentImage: 'What the tool produced',
    /** In the place of what a clean-up took from an old conversation. */
    gone: {
      picture: 'Boite no longer keeps this picture',
      file: 'Boite no longer keeps this file',
      details: 'Boite no longer keeps the details of this step'
    },
    /** An image the user sent with the prompt, when it came with no name. */
    imagePart: 'Image sent with the prompt',
    /** A picture whose bytes could not be fetched from its machine. */
    imageUnavailable: 'This picture could not be loaded. Scroll back to it to retry.',
    diffHidden: '{count} unchanged lines',
    diffIgnoreWhitespace: 'Ignore whitespace changes',
    /** The diff's layout menu: its trigger names the layout in use. */
    diffView: 'View',
    diffNoWrap: 'No wrap',
    diffWrap: 'Wrap lines',
    diffSplit: 'Side by side',
    /** A diff whose every change was spaces, with whitespace ignored. */
    diffWhitespaceOnly: 'Only whitespace changed.',
    diffShowAll: 'Show all {count} lines',
    diffShowLong: 'Show the long lines in full',
    diffAdded: '+{count}',
    diffRemoved: '−{count}',
    noOutput: 'No output',
    proofDone: 'Command completed',
    proofError: 'Command failed',
    proofUnknown: 'Command status unavailable',
    proofUnavailable: 'Could not load the recorded output.',
    unreadDivider: 'New messages',
    toolExitCode: 'Exit code {code}',
    /** A failed step's mark when no exit code says more. */
    toolFailed: 'Failed',
    toolCommandFailed: 'No diagnostic was reported. See the full output below.',
    /** Under an expanded tool input that opened cut to six lines. */
    showAll: 'Show all',
    /** A call last seen running on a machine out of reach: its mark is paused, its time frozen. */
    toolPaused: 'Paused while the machine is offline',
    toolStatus: {
      running: 'running',
      done: 'done',
      error: 'error',
      denied: 'denied'
    },
    thinking: 'Thinking',
    thinkingShow: 'Show the reasoning',
    thinkingHide: 'Hide the reasoning',
    /** Under the first words of a finished reasoning step while the rest comes from the core. */
    thinkingLoading: 'Loading the rest of the reasoning',
    /** The divider a compaction draws: `{pre}` and `{post}` formatted token counts. */
    compaction: 'Older messages summarized to make room, {pre} to {post} tokens',
    compactionNoPost: 'Older messages summarized to make room, from {pre} tokens',
    compactionUnknown: 'Older messages summarized to make room',
    /** On the line of the run a compaction fell in. */
    compactedMark: 'summarized {pre} → {post}', compactedMarkBare: 'older messages summarized',
    compactionManual: 'on request',
    /** Beside a compaction a copy of the session made while the conversation went on. */
    compactionBackground: 'in the background',
    /** The accent line on the first message after a move: the agent was told where it works now. */
    moveExplained: 'Move explained to the agent',
    moveShow: 'Show what the agent was told',
    moveHide: 'Hide what the agent was told',
    /** The divider a turn Boite opened by itself starts with, when the core gave it no words of its own. */
    wake: { routine: 'Routine', event: 'Woken up', 'pull-request': 'Pull request update', delegation: 'Agent delegation', coordination: 'Agent coordination', background: 'Background work finished', resume: 'Resumed after a restart' },
    /** What a turn Boite opened by itself starts with, in place of the kind's name (`lib/wake-words.ts`). */
    wakeOpening: {
      restart: 'Resumed after a restart', crash: 'Resumed after a crash', error: 'Resumed after an error', compaction: 'Resumed after a compaction',
      work: 'Resumed after background work was interrupted', limit: 'Resumed after the usage limit reset', chosen: 'Resumed with the selected account or model',
      interrupted: 'Resumed interrupted work', scheduled: 'Scheduled wake', updated: 'Resumed after the {name} update', updateFailed: 'Resumed: the {name} update failed',
      updateWaits: 'Resumed: the {name} update waits for other turns', updateDropped: 'Resumed: the {name} update no longer waits'
    },
    /** What woke a mochi, on the line its turn opens with. */
    wakeMochi: { created: 'Just created', reset: 'Reset', instructions: 'Instructions changed', merged: 'Just merged', event: '1 project event', events: '{count} project events' },
    /** A pull request wake's origin, on its line's chip. */
    wakePullRequest: 'Pull request #{number}',
    /** A BoiteOS job's end, the words the core labels its wake with (`threads/job-wakes.ts`). */
    wakeJobEnded: 'Job ended',
    wakeShow: 'Show what the agent read',
    wakeHide: 'Hide what the agent read',
    /** The divider where a conversation changes day. */
    day: { today: 'Today', yesterday: 'Yesterday', withYear: '{day} {year}' },
    /** A mochi's finished turn: its steps folded above its answer, or a wake that had nothing for the user. */
    fold: {
      quiet: 'Checked, nothing to report', quietWith: 'Checked: {reason}',
      /** Quiet wakes in a row, folded to one line: the same words each time, or those of the last one. */
      quietSeries: 'Checked {count} times, nothing to report', quietSeriesWith: 'Checked {count} times: {reason}', quietSeriesLast: 'Checked {count} times, last: {reason}',
      showSeries: 'Show each check', hideSeries: 'Fold these checks',
      showSteps: 'Show the steps', hideSteps: 'Hide the steps',
      showTurn: 'Show the whole turn', hideTurn: 'Fold this turn',
      memory: { running: 'Updating its memory', done: 'Memory updated', unchanged: 'Memory checked, nothing to change', error: 'Memory update failed' },
    },
    /** At the foot of a thread the user moved: the note rides on the next prompt, not sent yet. */
    movePending: 'Moved to {project} · the agent will be told with your next message',
    movePendingShow: 'Show what the agent will be told',
    movePendingHide: 'Hide what the agent will be told',
    /** A line of the timeline: the agent moved its own thread with `boite thread move`. */
    movedByAgent: 'Moved by the agent to {project}',
    /** The divider above the turn that first ran on another model, effort, speed or account (`TurnSwitch`). */
    switched: {
      /** A speed with no tier, beside a named one. */
      standard: 'standard',
      /** An effort the agent picks by itself, beside a named one. */
      defaultEffort: 'default',
      /** The tooltip of the dashed line at the foot of the thread: picked, not used yet. */
      pending: 'Used from your next message',
      handedOver: 'context handed over',
      resumed: 'session resumed',
      reason: { 'signed-out': '{account} signed out', removed: '{account} removed' },
      reasonBare: { 'signed-out': 'account signed out', removed: 'account removed' },
      show: 'Show what was handed over',
      hide: 'Hide what was handed over',
      detailFresh: 'A new session started on excerpts of this conversation, not on what the previous one held.',
      detailResumed: 'The session left on this account came back and read only what it had missed.',
      fullOne: '{count} message in full', fullMany: '{count} messages in full',
      cutOne: '{count} shortened', cutMany: '{count} shortened',
      omittedOne: '{count} left out', omittedMany: '{count} left out',
      charsOne: '{count} character', charsMany: '{count} characters',
    },
    /** A line of the timeline: Boite pinged the cached prompt while the thread waits on its agents. */
    keepalive: 'Prompt cache kept warm',
    keepaliveMany: 'Prompt cache kept warm {count} times',
    keepaliveRunning: 'Keeping the prompt cache warm',
    /** Above the first prompt of a thread another thread's agent started with `boite thread new`. */
    startedByAgent: 'Started by the agent of {title} in {project}',
    /** Above the first prompt of a thread another agent started: the prompt is that agent's, not the user's. */
    promptFromAgent: 'Sent by the agent of',
    /** Above a prompt that the `boite` command sent with nobody at a terminal. */
    promptFromScript: 'Sent by a script',
    /** A line of the starting thread's timeline: its agent started another thread. */
    agentStartedThread: 'The agent started {title} in {project}',
    openLinkedThread: 'Open this conversation',
    /** One of the user's own hooks ended the turn (`part.type === 'hook'`). */
    hookBlocked: 'A hook blocked this message',
    hookStopped: 'A hook stopped the turn',
    /** The line above with what the hook said: `{label}` one of the two, `{message}` its words. */
    hookSays: '{label}: {message}',
    /**
     * The agent warned that something it saves or reads went wrong, and its turn
     * went on (`part.type === 'notice'`): what happened, then what it means.
     * `{cause}` is one of `diskFull`, `diskQuota`, `writeFailed`.
     */
    notice: {
      writesLost: "{cause}: part of the agent's transcript was not saved, so resuming this conversation may miss some of it",
      writesLostSettings: '{cause}: changes the agent made to its own configuration during this run were not saved',
      diskFull: 'The disk was full',
      diskQuota: 'The disk quota was used up',
      writeFailed: 'A write to disk failed',
      attachmentsMissing: 'Some attached files did not reach the agent ({missing} of {sent}): it went on without them',
      instructionsLarge: 'The instruction files hold {chars} characters, over the {limit} recommended: the agent may be slower and less precise',
      instructionsLargeOne: 'The instruction file holds {chars} characters, over the {limit} recommended: the agent may be slower and less precise',
      mirrorFailed: 'Part of this conversation was not copied to the session store: that copy misses it',
      modelFallback: '{from} refused this message under its safety filter, so it went to {to}. Your next message goes to {from} again',
      nothingToCompact: 'Nothing new to compact: the conversation is too short or was just summarized',
    },
    /** What the agent asks to do, one sentence per kind of tool (`lib/tool-summary.ts`). */
    permissionAsk: {
      command: 'Run a command',
      root: 'Run a command as root on this machine',
      edit: 'Change {file}',
      editFiles: 'Change files',
      editFolder: 'Write files in {folder} from now on',
      write: 'Create or replace {file}',
      read: 'Read {file}',
      search: 'Search the files for {subject}',
      fetch: 'Open {subject}',
      web: 'Search the web for {subject}',
      agent: 'Start a helper agent',
      other: 'Use the {tool} tool'
    },
    /**
     * A decision's title by what it does (`lib/decision-title.ts`): the command's
     * verb and object, or the file an edit changes. `{ref}` a branch or tag,
     * `{target}` a file or folder, `{host}` a web address's host, `{program}` a
     * command's own name, `{path}` a short path.
     */
    decisionTitle: {
      push: 'Push {ref}',
      pushBranch: 'Push the branch',
      commit: 'Commit the changes',
      switch: 'Switch to {ref}',
      pull: 'Pull the latest changes',
      merge: 'Merge {ref}',
      rebase: 'Rebase onto {ref}',
      reset: 'Reset the branch to {ref}',
      resetBranch: 'Reset the branch',
      clone: 'Clone {target}',
      stage: 'Stage {target}',
      stageAll: 'Stage the changes',
      tag: 'Tag {ref}',
      stash: 'Stash the changes',
      delete: 'Delete {target}',
      create: 'Create {target}',
      move: 'Move {target}',
      copy: 'Copy {target}',
      download: 'Download from {host}',
      install: 'Install {target}',
      installAll: 'Install the dependencies',
      test: 'Run the tests',
      build: 'Build the project',
      script: 'Run {target}',
      openPr: 'Open a pull request',
      mergePr: 'Merge the pull request',
      program: 'Run {program}',
      edit: 'Edit {path}',
      write: 'Create {path}'
    },
    /** The live dot of a decision that waits on the owner, for screen readers and on hover. */
    permissionNeedsYou: 'Needs you',
    /** The state line of a command row whose permission waits, beside its Deny and Allow once. */
    permissionWaiting: 'Waiting for approval',
    /** The card's "i": the raw tool name and input, under this heading, as the guide names it. */
    permissionDetails: 'Technical details',
    turnFiles: 'Changed files',
    showTurnDiff: 'Show diff',
    hideTurnDiff: 'Hide diff',
    /** Opens the Changes panel: everything the working tree changed since its last commit, all turns together. */
    allChanges: 'All changes in this folder',
    expandFileFolders: 'Expand all folders',
    collapseFileFolders: 'Collapse all folders',
    fileCreated: 'New',
    fileChanged: 'Changed',
    fileDeleted: 'Deleted',
    openFile: 'Open {name}',
    revealFile: 'Show in folder',
    revealFailed: 'The folder could not be opened: {reason}',
    /** An answer covers this one call only: the agent asks again for the next one. */
    allowOnce: 'Allow once',
    allowOnceKey: 'Lets this one call run (Enter)',
    /** The same call (same command, file or input) runs unasked for the rest of the conversation, until its mode changes. */
    alwaysAllow: 'Always allow',
    alwaysAllowKey: 'Lets this same call run without asking again in this conversation, until its mode changes',
    /** The same, where Shift+Enter in the empty message box gives it (the card, the bar over the box). */
    alwaysAllowShortcut: 'Lets this same call run without asking again in this conversation, until its mode changes (Shift+Enter)',
    /** `{folder}`: the last name of the folder the call reaches, cut short on a narrow screen; the full path is in the tooltip. */
    alwaysInFolder: 'Always in {folder}',
    alwaysInFolderKey: 'Lets {tool} run without asking anywhere in {path}, in this conversation, until its mode changes ({keys})',
    deny: 'Deny',
    denyKey: 'Deny (Esc)',
    /** A decided ask with no call to carry it: one line in the run, the verdict then what it was about. */
    allowedReceipt: 'Allowed: {subject}',
    allowedByScriptReceipt: 'Allowed by a script: {subject}',
    deniedReceipt: 'Denied: {subject}',
    deniedByScriptReceipt: 'Denied by a script: {subject}',
    /** Boite closed or restarted, or the turn was stopped, with the ask open: the agent was told no, the user never answered. */
    unansweredReceipt: 'Not answered: {subject}',
    /** The shield on a call's line once the user answered the agent's ask for it. */
    permissionAllowedBy: 'Allowed by you',
    permissionDeniedBy: 'Denied by you',
    permissionUnanswered: 'Not answered: the turn ended before you did',
    questionHeading: 'Needs you',
    questionAsyncHeading: 'Needs you',
    questionAsyncHint: 'The agent keeps working. Without an answer it goes on with a default.',
    questionPending: 'Sending',
    questionAnswer: 'Answer',
    /** Answer's tooltip on a question another one follows: it answers this one and shows the next. */
    questionAnswerNextHint: 'Answer and show the next question',
    /** Answer's tooltip until it can act: the card's own with options, the composer's beside options or alone. */
    questionPickFirst: 'Pick an option first',
    questionPickOrType: 'Pick an option or type your answer',
    questionTypeFirst: 'Type your answer first',
    questionAnswered: 'You answered: {answer}',
    questionAnsweredByScript: 'A script answered: {answer}',
    /** A question skipped or dropped with its turn: one line in the run, never the card again. */
    questionCancelled: 'Not answered: {question}',
    /** The same line for a question its own agent took back. */
    questionWithdrawn: 'Withdrawn by the agent: {question}',
    questionMore: 'Show {count} more options',
    questionMoreOne: 'Show 1 more option',
    /** Once the list scrolled down, the line counts the choices over its edge. */
    questionEarlier: 'Show {count} earlier options',
    questionEarlierOne: 'Show 1 earlier option',
    /** Skips the question on screen only, never the others waiting behind it. */
    questionSkip: 'Skip question',
    /** After the pager of several questions, where there is room: the title of the one it goes to next. */
    questionUpNext: 'Next: {title}',
    questionOpenPage: 'Open the page',
    questionWrite: 'Answer in writing',
    /** The timeline's line for a question waiting in the dock at the top of the composer, where it is answered. */
    questionDocked: 'Answer below',
    questionOpen: 'Answer it',
    streaming: 'writing',
    jumpToLatest: 'Jump to newest',
    /** The one line at the top of the timeline while an older page is being fetched. */
    loadingOlder: 'Loading earlier messages',
    loadingNewer: 'Loading later messages',
    /** The view a thread shows while its page downloads. */
    opening: 'Loading the conversation',
    /** Received against the total, both already formatted: "1.2 MB / 3.4 MB". */
    openingProgress: '{received} / {total}',
    /** What a picture left on the core says until it is fetched: "Loading 240 kB". */
    partLoading: 'Loading {size}',
    outline: 'Messages in this conversation',
    earlierMessages: 'Load earlier messages',
    goToMessage: 'Go to message {number}: {text}',
    copied: 'Copied',
    /** The card an agent's proposed plan is read in, before it starts editing. */
    plan: 'Plan',
    planDownload: 'Download .md',
    planSave: 'Save to folder',
    planDownloadShort: 'Download',
    planSaveShort: 'Save',
    planSavedShort: 'Saved',
    planActions: 'Plan actions',
    planSaveHint: "Write the plan as a markdown file at the root of this conversation's folder",
    planSaved: 'Saved as {name}',
    planProgress: '{done} of {total}',
    copyMessage: 'Copy message',
    /** The menu of a file, folder or thread link in an answer, opened by a right click or a long press. */
    openLink: 'Open',
    copyPath: 'Copy path',
    copyThreadAddress: 'Copy conversation address',
    copyLink: 'Copy link',
    /** A chat file link's click and menu (lib/file-open.svelte.ts). {machine} is a machine's name. */
    fileLink: {
      reveal: 'Show in folder',
      copyRelative: 'Copy relative path',
      notFoundOn: 'Not found on {machine}',
      notFoundHere: 'Not found on this computer',
      outside: 'Outside the project on {machine}',
      elsewhere: 'Only the computer that holds this file can open it',
      launchTitle: 'Launch {name}?',
      launchBody: '{path} is a program: it runs on this computer with your rights. Launch it only if you trust where it comes from.',
      launch: 'Launch'
    },
    editMessage: 'Edit and send again from here',
    retry: 'Retry this answer',
    /** A failed turn's error card while its automatic resume counts down: send it now. */
    resumeNow: 'Resume now',
    fork: 'Fork from here',
    forkHere: 'Fork into a new conversation',
    forkWorktree: 'Fork into a new worktree',
    /** A prompt's exact time, under its bubble: `Sent Tue 28 Sep 2026, 10:31:05`. */
    sentAt: 'Sent {time}',
    error: 'Error',
    errorTitle: "The agent couldn't continue",
    errorSubscriptionTitle: 'No subscription available',
    errorSubscriptionHint: 'Connect an account or wait for its quota to reset.',
    errorRateTitle: 'Rate limit reached',
    errorRateHint: 'The provider is limiting requests for now. Send your message again in a few minutes.',
    errorServerTitle: 'The provider is unavailable',
    errorServerHint: 'Try again in a moment.',
    errorDetails: 'Technical details',
    failedAttempts: '{count} failed attempts',
    /**
     * The note under an answer listing the choices its agent made that the user
     * did not ask for (a ```decisions fence, `lib/unasked-choices.ts`). A row's
     * button puts `prompt` in the composer, never sent by itself.
     */
    choices: {
      title: "Choices you didn't ask for",
      one: "1 choice you didn't ask for",
      many: "{count} choices you didn't ask for",
      or: 'or',
      takeOther: 'Take the other reading',
      prompt: 'Take the other reading: {other}'
    },
    /** A Mermaid block of an answer, drawn (`lib/rich-markdown.ts`). */
    diagram: {
      label: 'Diagram',
      showCode: 'Code',
      showDiagram: 'Diagram',
      /** The toggle back to a ```steps, ```options, ```bars or ```stats block from its code. */
      showBlock: 'Block',
      /** Screen-reader cue on a `* ` highlighted item in a native block when not a single active step. */
      highlighted: 'Highlighted',
      enlarge: 'Enlarge',
      failed: 'This diagram could not be drawn: {reason}',
      unavailable: 'The diagram could not be drawn here.'
    },
    /** A ```view block of an answer, its HTML shown as a page (`lib/view-block.ts`). The reasons end `failed`. */
    viewBlock: {
      label: 'View',
      showView: 'View',
      failed: 'This view could not be shown: {reason}',
      unavailable: 'The view could not be shown here.',
      timeout: 'it did not load in time',
      silent: 'its page did not start',
      navigated: 'it left its own page'
    },
    /** What stands in for a diagram, a formula or a view an answer is still writing. */
    drawingPending: 'Drawing…',
    /** The tooltip of a formula Temml could not read, its source left as written. */
    formulaFailed: 'This formula could not be read: {reason}'
  }
} as const;
