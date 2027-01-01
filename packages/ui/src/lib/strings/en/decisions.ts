export const strings = {
  /** A mochi's decision card (`boite ask --decide`): exactly what goes, what does not, and the user's answer. */
  decisions: {
    diff: 'Changes',
    heading: 'Your call',
    goes: 'Exactly what goes:',
    notDone: 'Not done: {text}',
    go: 'Go ahead',
    review: 'Review',
    later: 'Not yet',
    went: 'Go given',
    heldBack: 'Not yet',
    dismissed: 'Dismissed',
    closed: 'Closed without an answer',
    /** The mochi took its card back before anyone answered. */
    withdrawn: 'Withdrawn by the mochi',
    /** A mochi's Mail trigger plan (`boite mochi mail plan`): the core composes it, the app draws it in the user's language. */
    mail: {
      title: 'Set up a Mail trigger',
      clientCreate: 'In your Google account: a Google Cloud project with the Gmail and Gmail MCP APIs on, and a Web OAuth client for an AI agent in Personal mode, made in Boite\'s browser under Google\'s terms',
      clientExisting: 'The Google OAuth client the Gmail connector already holds: nothing new in your Google account',
      scope: 'Gmail in MCP Servers, off for your conversations; read-only (gmail.readonly): no sending, no deleting, no labels',
      scopeConnector: 'Your Gmail connector "{name}", read-only (gmail.readonly): no sending, no deleting, no labels',
      mailboxConnected: 'Mailbox: the Google account it is signed in to, already connected',
      mailboxNew: 'Mailbox: the Google account you pick on Google\'s page, from the card that follows',
      trigger: 'Mail trigger "{name}": {filter}, at most one wake every {cooldown}',
      filters: { all: 'every mail but spam, trash, drafts and what the mailbox sends', 'no-bulk': 'every mail but Gmail\'s Promotions, spam, trash, drafts and what the mailbox sends' },
      prompt: 'Its prompt ({count} characters): "{text}"',
      sorted: 'Sorting by {model}: each mail is read alone first; in doubt or on failure, it wakes the mochi. Mails set aside are listed and told at its next wake; sorts count in its budget',
      unsorted: 'No sorting: each mail wakes the mochi',
      notDone: 'Nothing else in your Google account; no mail sent, deleted or changed',
    },
  }
} as const;
