export const strings = {

  sidebar: {
    doneThreads: 'Done',
    /** Archived by hand to pick up later; done threads have their own group. */
    archivedGroup: 'Archived',
    workingThreads: 'Working',
    projectWorkingThreads: '{project}: {count} working',
    projectWaitingThreads: '{project}: {count} need you',
    projectFailedThreads: '{project}: {count} failed',
    projectMixedThreads: '{project}: {waiting} need you, {failed} failed',
    loadingProjects: 'Loading projects',
    threadListFailed: 'Could not load all conversations from {machine}.',
    threadListRetrying: 'Reloading conversations from {machine}.',
    projectDoneThreads: '{project}: {count} done',
    projectArchivedThreads: '{project}: {count} archived',
    projectDoneThreadsOne: '{project}: 1 done',
    projectArchivedThreadsOne: '{project}: 1 archived',
    /** The fold under the list for projects without a single conversation, and what choosing one does. */
    idleProjects: 'No conversations',
    /** The section on top of the Projects view: projects whose every conversation is at work, so nothing there waits on the user. */
    workingProjects: 'Working',
    workingProjectsHint: 'Every conversation in these projects is at work. A project moves down once one needs you.',
    /** The section under the open projects: conversations, none at work and none waiting on the user. */
    pausedProjects: 'Inactive',
    pausedProjectsHint: 'Nothing runs in these projects and nothing waits on you. A project moves up once a conversation starts or needs you.',
    idleProjectsHint: 'No conversation in these projects, running or stopped. Choose one to start a conversation.',
    filter: 'Filter',
    /** The Filter menu's group of switches: what the list folds away or shows. */
    filterDisplay: 'Display',
    /** A filter on, as a chip under the list's head (FilterChips.svelte): its press removes it. */
    filterClear: 'Remove the {name} filter',
    groupingOptions: 'Display options',
    /** The thread list's name, in the rail and over the list. */
    threads: 'Conversations',
    /** The phone's Mochis tab, read aloud: how many work now, and whether one needs the user. */
    surfaceWorking: '{count} at work',
    surfaceWaiting: '{count} at work, something needs you',
    /** The two ways the display options can list threads. */
    projectsView: 'Projects',
    recentView: 'Recent',
    /** The display options panel: its sections, and the short names its rows use under them. */
    /** A project card's quiet threads folded under one action (FoldMore.svelte); a press shows them in place. */
    moreThreads: 'Show {count} more',
    /** The same action once they show: a press folds them back. */
    lessThreads: 'Show less',
    displayView: 'View',
    /** The list head's two arrows: the views this window showed, as a mouse's back and forward buttons walk them. */
    history: 'History', historyBack: 'Back', historyForward: 'Forward',
    displayOrder: 'Sort by',
    groupWorkingRow: 'Working conversations',
    groupIdleRow: 'Inactive projects',
    showDoneRow: 'Done conversations',
    /** A line under each display switch, what turning it on does: a phone has no tooltip. */
    groupWorkingLine: 'Folds conversations at work',
    showDoneLine: 'Lists conversations marked done',
    groupIdleLine: 'Folds projects at rest',
    showDoneHint: 'Lists the conversations marked done after the live ones, in Projects and Recent. This device only.',
    autoArchiveMergedPrHint: 'After every PR merges or closes, Boite asks the agent whether the conversation is done. Applies to this project.',
    autoRemoveWorktreesHint: 'Once every conversation in a worktree is done or archived, and a subagent\'s as soon as its result is back, Boite deletes the worktree folder unless it holds uncommitted changes. When its last commit is on another branch, or a merged pull request has that exact commit, the branch goes too; otherwise the branch stays and the next message restores the folder. Applies to this project.',
    noActiveProjects: 'No conversations need attention.',
    markDone: 'Mark done',
    /** Why Mark done is off, beside its disabled row. */
    doneWhyWorking: 'Still working',
    doneWhyOffline: 'Not connected',
    doneWhyMoving: 'Moving',
    doneToast: 'Marked "{title}" done',
    /** The same, when done conversations are deleted after a while (Settings, Archived threads). */
    doneToastDeletes: 'Marked "{title}" done. Deleted on {date}',
    doneLoadFailed: 'Some completed conversations could not be loaded.',
    archivedLoadFailed: 'Some archived conversations could not be loaded.',
    /** The pull request under a done or archived conversation, which opens it on the forge. */
    prMerged: '#{number} merged',
    prClosed: '#{number} closed',
    prOpen: '#{number} open',
    /** Under a conversation a plugin with the `threads.archive` permission marked done. */
    archivedByPlugin: 'Archived by plugin {name}',
    reopenThread: 'Restore',
    reopenNamedThread: 'Restore "{title}"',
    doneNotice: 'This conversation is done',
    archivedNotice: 'This conversation is archived',
    /** Above the composer, or the done notice, of a thread whose worktree Boite removed. */
    contactHold: {
      title: 'Contact mail holds this conversation',
      toolsTitle: 'Contact mail restricts tools',
      toolsBody: 'Boite limits sensitive tools because this conversation has read messages from a contact.',
      body: 'Its history holds messages from {contacts}, sent outside a shared project. Boite cannot bound what that mail asks, so it refuses every turn here.',
      trust: 'Trust this history',
      trustTip: 'Trusting the history lifts the restrictions caused by that mail.',
      ownerOnly: 'Trust it from the computer that runs this Boite.'
    },
    worktreeGone: {
      title: 'This conversation\'s folder was cleaned up',
      merged: 'Boite removed this conversation\'s worktree {when}, after #{number} was merged.',
      clean: 'Boite removed this conversation\'s worktree {when}: every commit in it was already on another branch.',
      branchDeleted: 'Branch {branch} was deleted.',
      branchKept: 'Branch {branch} is still there.',
      done: 'This conversation is done and its folder was cleaned up.'
    },
    allProjects: 'All projects',
    filterProject: 'Filter by project',
    recentOrder: 'Last activity',
    customOrder: 'Custom order',
    moveProjectUp: 'Move project up',
    moveProjectDown: 'Move project down',
    /** The custom order's own folds, made and named by the user (the `project-categories` experiment). */
    projectCategory: 'Category',
    noCategory: 'No category',
    newCategory: 'New category',
    createCategory: 'Create',
    categoryName: 'Category name',
    categoryMenu: 'Category actions',
    renameCategory: 'Rename category',
    deleteCategory: 'Delete category',
    deleteCategoryTitle: 'Delete the category {category}?',
    deleteCategoryBody: 'Its projects stay in the list, in no category.',
    moveCategoryUp: 'Move category up',
    moveCategoryDown: 'Move category down',
    emptyCategory: 'No project here. Drag one onto this category, or choose it in a project menu.',
    /** Shown while a project in a category is dragged and no project sits outside one. */
    dropNoCategory: 'Drop here for no category',
    search: 'Search conversations, messages, projects and commands',
    newThread: 'New conversation',
    /** The phone header's new thread button where the row is narrow; its label stays `newThread`. */
    newShort: 'New',
    newThreadIn: 'New conversation in {project}',
    addProject: 'Add a project',
    noProjects: 'No project yet.',
    noThreads: 'No conversation yet.',
    allSnoozed: 'Every conversation here is hidden until later. Find it in Recent.',
    threadCountOne: '{count} conversation',
    threadCountMany: '{count} conversations',
    noMatch: 'Nothing matches.',
    unread: 'Unread',
    collapse: 'Hide sidebar',
    expand: 'Show sidebar',
    resize: 'Resize the sidebar, double-click to reset',
    settings: 'Settings',
    projectMenu: 'Project actions',
    copyPath: 'Copy path',
    /** The toast after Copy path, the path under it. */
    pathCopied: 'Path copied',
    copyThreadId: 'Copy conversation ID',
    openInTab: 'Open in a new tab',
    /** The strip of conversations kept open above the chat, for a screen reader. */
    threadTabs: 'Open conversations',
    closeThreadTab: 'Close {title}',
    threadTabUnread: '{title}, unread',
    threadTabUntitled: 'Untitled conversation',
    manageProject: 'Manage project',
    renameProject: 'Rename project',
    projectName: 'Project name',
    worktreeDefault: 'Worktree by default',
    autoArchiveMergedPr: 'Ask to finish after merge',
    autoRemoveWorktrees: 'Remove settled worktrees',
    /** The display menu's row to a project's rules for finished work (merge and worktree cleanup), and that page's heading. */
    afterWork: 'After work',
    afterWorkOf: 'After work in {project}',
    afterWorkOn: '{count} on',
    afterWorkHint: 'What Boite does once a conversation of this project is finished: after a merge, and with its worktree.',
    backToProjectMenu: 'Back',
    backToThreadMenu: 'Back',
    importSession: 'Import a session',
    /** Out of the list, not out of Boite: its threads keep running and a new one brings it back. */
    archiveProject: 'Archive project',
    refreshIcon: 'Refresh icon',
    projectArchivedToast: 'Archived {project}',
    /** After an archived project's row was chosen to start a thread: it is back in the list. */
    projectRestoredToast: 'Restored {project}',
    archivedProjects: 'Archived projects',
    restoreProject: 'Restore',
    restoreAndStart: 'Restore {project} and start a conversation',
    removeProject: 'Remove from Boite',
    /** On a project whose folder was deleted, moved or renamed outside Boite. */
    projectMissing: 'Folder not found',
    projectMissingBody: 'The folder {path} does not exist any more: it was deleted, moved or renamed. Put it back to keep working here, or remove the project from Boite.',
    projectMissingCheck: 'Check again',
    removeProjectTitle: 'Remove {project} from Boite?',
    removeProjectBody: 'Its conversations stop. Add the same folder again to recover their history and reopen the ones that were open. Files on disk stay in place.',
    removeEmptyProjectBody: 'It has no conversation yet. Add the same folder again to get it back. Files on disk stay in place.',
    remove: 'Remove',
    threadMenu: 'Conversation actions',
    /** A pencil on a thread's row: something typed in its box and not sent. */
    unsentDraft: 'Unsent draft',
    pullRequestKey: '{key} on the row opens it',
    retitle: 'Regenerate title',
    retitling: 'Writing a title',
    /** What a row shows in place of its time while the agent works or has news. */
    state: {
      working: 'Working',
      workingFor: 'Working for {elapsed}',
      waiting: 'Needs you',
      error: 'Failed',
      done: 'Done',
      queued: 'Queued',
      /** The turn ended, the agent waits on the agents it delegated to: their results wake it. */
      delegating: 'Sub-agents',
      delegatingOne: 'Waiting on 1 sub-agent',
      delegatingMany: 'Waiting on {count} sub-agents',
      /** The chip a parent's row carries while its delegated agents work, in every state: its title. */
      subagentsOne: '1 sub-agent at work',
      subagentsMany: '{count} sub-agents at work',
      /** The same chip once a sub-agent asks the user something: the parent reads Needs you. */
      subagentsAskingOne: '1 sub-agent needs you',
      subagentsAskingMany: '{count} sub-agents need you',
      /** The turn ended, the agent still watches something: a monitor it left going. */
      monitoring: 'Monitoring',
      monitoringFor: 'Monitoring for {elapsed}',
      /** The turn ended, the agent still runs a shell, a subagent or a workflow. */
      background: 'In background',
      backgroundFor: 'In background for {elapsed}',
      /** The turn ended, Boite watches pull requests for the agent and wakes it when they need it. */
      watching: 'Watching PR',
      watchingMany: 'Watching {count} PRs',
      /** A delegated agent's turn ended on its own background work, which wakes it: what it waits for. */
      awaiting: 'Waiting on {what}',
      /** That work ended without waking it: the agent stopped there, its result never came. */
      interrupted: 'Stopped',
      /** The word beside the work ring: what the agent waits on, as short as "Needs you" so the list keeps it. */
      workWord: {
        delegating: 'Sub-agents', monitoring: 'Monitoring', ci: 'CI running', mergeQueue: 'Merge queue',
        shell: 'Command', agent: 'Agent', workflow: 'Workflow', other: 'Background'
      },
      /** Its machine stopped answering while it worked: what it does now is unknown until the machine is back. */
      unreachableWas: 'Machine offline. Last known state: {state}',
      interruptedBy: '{what} ended without reporting back: {reason}',
      interruption: {
        'error': 'the task failed',
        'cancelled': 'the task was cancelled',
        'no-longer-reported': 'its process ended',
        'session-ended': 'the agent was stopped',
        'core-restarted': 'Boite or the PC restarted'
      }
    },
    /** A folded project's mark for the threads it hides: `2 threads: Needs you`. */
    rollupOne: '1 conversation: {state}',
    rollupMany: '{count} conversations: {state}',
    /** The list's foot: what the tightest subscription window has left, `6% of your weekly limit left` (`quotaLimitName`). */
    pin: 'Pin',
    unpin: 'Unpin',
    archive: 'Archive',
    /** Under Mark done, Archive and Delete in the thread header's menu: where the thread goes, read before the click. */
    goesTo: {
      doneDay: 'Done · Deleted after 1 day',
      doneDays: 'Done · Deleted after {count} days',
      doneForever: 'Done · No automatic deletion',
      archive: 'Archived until restored',
      delete: 'Deleted conversations',
      erase: 'Erases this incognito conversation for good',
    },
    deleteUnavailable: 'Update Boite on the machine hosting this conversation to delete it. The conversation has been kept.',
    deleteThreadTitle: 'Delete "{title}"?',
    undoUntilCleanup: 'Undo until cleanup',
    restoreDay: 'Restorable for 1 day',
    restoreDays: 'Restorable for {count} days',
    purgeNow: 'Purged at next cleanup',
    deleteThreadDay: 'Purged after 1 day',
    deleteThreadDays: 'Purged after {count} days',
    deleteThreadForever: 'No automatic purge',
    deleteThreadRestore: 'Settings > General',
    deleteThreadRestoreDevice: 'Settings > General on {machine}',
    restoreAnytime: 'You can restore it anytime in {path}.',
    restoreWithinDay: 'Restore it in {path} within 1 day.',
    restoreWithinDays: 'Restore it in {path} within {count} days.',
    undoBeforeCleanup: 'You can undo this until the next cleanup.',
    eraseAtCleanup: 'You can undo this until the next cleanup permanently deletes it.',
    auditCopy: 'After that, only an audit copy remains.',
    eraseHistoryDay: 'The history is erased after 1 day.',
    eraseHistoryDays: 'The history is erased after {count} days.',
    copyThreadLink: 'Copy conversation link',
    pauseGoal: 'Pause goal',
    resumeGoal: 'Resume goal',
    pauseLoop: 'Pause loop',
    resumeLoop: 'Resume loop',
    cleanupToast: '"{title}" deleted. Undo before cleanup.',
    deletedToast: 'Deleted "{title}". Restore it from Deleted conversations, in Settings, General.',
    deletedToastDevice: 'Deleted "{title}". Restore it from Deleted conversations, in Settings, General, on {machine}.',
    /** The toast after an archive, with its way back: the button and Ctrl+Z. */
    archivedBatch: 'Archived {count} conversations',
    archivedToast: 'Archived "{title}"',
    undo: 'Undo',
    undoHint: 'Undo (Ctrl+Z)',
    undoKeyHint: (action: string) => `${action} (Ctrl+Z)`,
    draft: 'New conversation',
    /** A draft row's menu: what is typed there and not sent goes. */
    deleteDraft: 'Delete draft',
    /** A draft sent while its machine was away: its conversation starts once the machine is back. */
    draftQueued: 'Starts when {machine} is back',
    draftStarting: 'Starting on {machine}',
    draftQueueFailed: 'Not started: {reason}',
    /** Its menu takes the queued prompt back into the draft, which then waits to be sent again. */
    cancelQueuedDraft: 'Cancel the start',
    /** The head of the desktop's list (SidebarMochis.svelte): the Mochis category, a card per mochi. */
    mochis: {
      heading: 'Mochis',
      /** The category's tooltip: what it gathers and in which order. */
      hint: 'Your mochis: the ones that need you first, then the ones at work. Under each, a press unfolds the conversations it still handles.',
      /** Under the category before the first mochi: what one is, since the tour does not show them. */
      none: 'No mochis yet. A mochi keeps its name, memory and routines, and works on its own.',
      /** The fold under the cards shown: the mochis at rest past the fourth. */
      moreResting: '{count} more at rest',
      /** A card's chip, and the category's beside its count, folded or not: a mochi waits on the user. */
      yourTurn: 'Your turn',
      /** The category chip's tooltip and spoken name. */
      yourTurnOne: '1 mochi needs you',
      yourTurnMany: '{count} mochis need you',
      /** The spoken name of the threads listed under a card. */
      desk: 'Conversations {name} handles',
      /** Those threads stacked in one line under the card: how many, then in the spoken name what they do ("Basil: 3 conversations, Needs you 1, Working 2"). */
      stack: '{name}: {what}',
      stackOne: '1 conversation',
      stackMany: '{count} conversations',
      /** The header's two ways in, folded or open: the mochis that ask something, those with replies not read yet. */
      toDo: 'To do',
      toRead: 'To read',
      toReadOne: '1 mochi has replies to read',
      toReadMany: '{count} mochis have replies to read',
      /** A remote machine's wake, in focus: the date here with its zone, then the time where its routine runs. */
      wakeZone: '{date} ({time} in {zone})',
    }
  }
} as const;
