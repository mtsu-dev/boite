export const strings = {
  /** A mochi's mailbox access card: its button opens Google's page in the user's browser. */
  mailAccess: {
    heading: 'Mailbox access',
    title: 'Connect your mailbox',
    body: 'Boite reads this mailbox read-only and wakes the mochi on each new mail. Nothing is sent, deleted or changed.',
    hint: 'You sign in on Google\'s page; the mochi never sees your password.',
    connect: 'Connect',
    later: 'Not now',
    opened: 'Finish on Google\'s page, in your browser: this card closes once the mailbox is connected.',
    elsewhere: 'Connect from the computer that runs Boite: Google\'s page sends you back to it.',
    connected: 'Connected',
    heldBack: 'Not now',
    closed: 'Closed without an answer',
  }
} as const;
