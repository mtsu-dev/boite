export const strings = {

  /** The incidents panel: a project's register of problems, which the owner and its agents report, take and resolve. */
  incidents: {
    /** The head: what the register holds now. */
    headActive: '{count} active',
    headActiveOne: '1 active',
    headUrgent: '{count} urgent',
    headUrgentOne: '1 urgent',
    project: 'Project {name}',
    noProject: 'This conversation has no project, so it has no incidents',
    off: 'Incidents are off. Turn them on in Settings, Experiments',
    loading: 'Reading the incidents',
    failed: 'The incidents could not be read',
    retry: 'Try again',
    /** The tabs. */
    active: 'Active',
    resolved: 'Resolved',
    all: 'All',
    search: 'Search: words, !12, p0',
    searchHint: 'Press / to search',
    clearFilters: 'Clear the filters',
    priorityFilter: 'Priority',
    tagFilter: 'Tag',
    reporterFilter: 'Reported by',
    anyone: 'Anyone',
    byOwner: 'You',
    byAgent: 'Agents',
    any: 'Any',
    emptyActive: 'Nothing is broken right now',
    emptyResolved: 'No incident was resolved yet',
    emptyFiltered: 'No incident matches',
    /** The statuses and priorities, as a row and the fiche read them. */
    status: { open: 'Open', in_progress: 'In progress', resolved: 'Resolved' },
    priority: { P0: 'P0, everything stops', P1: 'P1, urgent', P2: 'P2, normal', P3: 'P3, minor' },
    reports: 'Reported {count} times',
    /** The fiche. */
    back: 'Back to the list',
    reportedBy: 'Reported by {name}',
    takenBy: 'Taken by {name}',
    resolvedBy: 'Resolved by {name}',
    onMachine: 'On {machine}',
    openThread: 'Open the conversation it came from',
    noBody: 'No description',
    resolution: 'Resolution',
    history: 'History',
    /** One line of the history per action. */
    actions: {
      created: '{name} reported it',
      'reported-again': '{name} reported it again',
      edited: '{name} edited it',
      priority: '{name} set the priority {to}',
      tags: '{name} changed the tags',
      assigned: '{name} took it',
      unassigned: '{name} let it go',
      status: '{name} set it {to}',
      resolved: '{name} resolved it',
      reopened: '{name} reopened it',
      note: '{name} added a note'
    },
    /** The fiche's actions. */
    take: 'Take it',
    release: 'Let it go',
    resolve: 'Resolve',
    reopen: 'Reopen',
    resolutionLabel: 'How was it fixed?',
    resolutionShort: 'At least {count} characters',
    reopenLabel: 'Why does it come back?',
    confirmResolve: 'Mark resolved',
    confirmReopen: 'Reopen it',
    cancel: 'Cancel',
    /** The new incident form. */
    new: 'New incident',
    titleLabel: 'What is wrong?',
    bodyLabel: 'Details',
    tagsLabel: 'Tags, separated by spaces',
    create: 'Report it',
    duplicate: 'Already reported as !{id}: counted once more',
    keys: 'j k to move, Enter to open, Esc to go back'
  }
} as const;
