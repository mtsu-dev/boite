export const strings = {

  /** The project board in the drawer under the chat: the project's todos in four columns, tied to `/goal2`. */
  board: {
    tabs: 'Drawer',
    open: 'Project board',
    hide: 'Hide the board',
    columns: { todo: 'To do', doing: 'In progress', review: 'In review', done: 'Done' },
    /** The "i" after In progress. */
    doingHint: 'A card put here starts a /goal2 conversation with the card as its objective. Its bar is that goal\'s checklist.',
    add: 'Add a card',
    addPlaceholder: 'What needs doing',
    actions: 'Card actions',
    moveTo: 'Move to {column}',
    modelChanged: 'The agent changed. Move the card again to confirm the new model.',
    goalPresent: 'This conversation already has a goal. Open it to review the goal.',
    startTitle: 'Start an agent for this card?',
    startBody: '{card}\n\n{model} will work on this card. {reviewer} will review the result. Both use your quota.',
    defaultModel: 'Default model for {provider}',
    start: 'Start agent',
    returnTitle: 'Move back to To do?',
    returnBody: '{card}\n\nThe agent is still working. Detaching the card leaves the conversation running and using quota. Stopping it also pauses the goal and its review.',
    detach: 'Detach and keep running',
    stop: 'Stop and move',
    stopFailed: 'The agent has not stopped yet. The card is still linked.',
    openThread: 'Open its conversation',
    remove: 'Remove the card',
    reviewing: 'Under review',
    awaiting: 'Awaiting you',
    starting: 'Starting',
    /** A card in progress whose conversation has no goal: a start cut short, or the goal removed there. */
    stalled: 'Goal not running',
    resume: 'Start its goal',
    /** The dots under a phone's board, one per column. */
    pages: 'Columns',
    page: '{column}, {count}'
  }
} as const;
