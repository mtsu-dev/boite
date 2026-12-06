export const strings = {
  /** A mochi's decision card (`boite ask --decide`): exactly what goes, what does not, and the user's answer. */
  decisions: {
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
    /** A mochi's Mail trigger plan (`boite mochi mail plan`): the core composes it, the app draws it in the user's language. */
    mail: {
      title: 'Set up a Mail trigger',
      clientCreate: 'In your Google account: a Google Cloud project with the Gmail API on and a Desktop OAuth client in Personal mode, made in Boite\'s browser, accepting Google\'s terms for it',
      clientExisting: 'The Google OAuth client Boite already holds: nothing new in your Google account',
      scope: 'Read-only Gmail access (gmail.readonly), kept by Boite on this machine: no mail is ever sent, deleted, archived or marked',
      mailboxConnected: 'Mailbox: {address}, already connected',
      mailboxNew: 'Mailbox: the Google account you pick on Google\'s page, from the card that follows',
      trigger: 'Mail trigger "{name}": {filter}, at most one wake every {cooldown}',
      filters: { all: 'every mail but spam, trash, drafts and what the mailbox sends', 'no-bulk': 'every mail but promotions, newsletters, spam, trash, drafts and what the mailbox sends' },
      prompt: 'Its prompt ({count} characters): "{text}"',
      notDone: 'Nothing else in your Google account; no mail sent, deleted or changed',
    },
  }
} as const;
