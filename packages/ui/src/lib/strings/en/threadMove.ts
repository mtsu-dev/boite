export const strings = {

  /** Moving a thread to another project: the menu entry, its project picker and the question about background work. */
  threadMove: {
    machine: {
      menu: 'Move to another machine',
      search: 'Search machines',
      noMatch: 'No matching machine',
      loading: 'Looking for matching projects…',
      empty: 'No other machine can receive this project',
      confirmTitle: 'Move this conversation to {machine}?',
      confirmBody: 'Boite carries the Git work and recent conversation. If a turn is running, the move waits for it to finish. Sending another message cancels a waiting move.',
      confirm: 'Move conversation',
      proposed: 'The agent suggests moving this conversation',
      waiting: 'Moves to {machine} when this turn ends',
      moving: 'Moving the conversation and work to {machine}',
      confirming: 'Waiting for {machine} to confirm the move',
      failed: 'Could not move to {machine}',
      moved: 'This conversation continues on {machine}',
      choose: 'Choose a machine',
      dismiss: 'Dismiss',
      open: 'Open conversation',
    },
    moveTo: 'Move to project',
    /** A draft's own folder in Drafts becomes a project, the thread in it. */
    makeProject: 'Make its folder a project',
    /** A project put away, in the picker: moving a thread there brings it back. */
    archivedProject: '{project} (archived)',
    noOtherProject: 'No other project',
    /** Why the entry is out while a sub-thread works: the parent's turn end is no time to move it. */
    stopFirst: 'A subagent is working; stop it before moving this conversation',
    /** The confirm for a thread whose turn runs: the move waits for the turn to end. */
    runningTitle: 'Move when this turn ends',
    /** `{folder}` is the folder the thread leaves, `{project}` the one it goes to. */
    runningBody: 'The agent is working in {folder}. The conversation moves to {project} when the current turn ends.',
    runningConfirm: 'Move after this turn',
    /** Same, when the agent also runs something in the background: stop it with the move, or keep it running. */
    runningBackgroundBody: 'The agent is working in {folder}. The conversation moves to {project} when the current turn ends. Something it started keeps running in the background: stop it then, or keep it running there until the agent starts its next turn in {project}.',
    /** Under the thread's title in the sidebar and the header until the move happens. */
    pending: 'Moves to {project} after this turn',
    cancelMove: 'Cancel move',
    monitorsTitle: 'Monitors still running',
    backgroundTitle: 'Work still running in the background',
    /** `{folder}` is the folder the thread leaves, `{project}` the one it goes to. */
    backgroundBody: 'The agent still runs something in {folder}. Stop it now, or keep it running there until the agent starts its next turn in {project}.',
    stopMonitors: 'Stop monitors',
    stopWork: 'Stop it',
    keep: 'Keep them',
    /** Said by a project while a thread is dragged over it. */
    dropHere: 'Move the conversation to {project}',
    /** Under the card a dragged row becomes, while no project would take it. */
    dragHint: 'Drop on another project'
  }
} as const;
