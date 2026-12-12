export const strings = {

  /** The Boite team's messages, Activity's last section (`components/ActivityNews.svelte`) and the dot on its entries. */
  announcements: {
    heading: 'News from Boite',
    unreadOne: 'News from Boite, 1 unread',
    unreadMany: 'News from Boite, {count} unread',
    blocked: 'Your organization turned off update checks, so Boite does not fetch these messages.',
    failed: 'Could not check for new messages. The last ones are shown.',
    open: 'Read more',
    /** A card's button: it leaves Activity on every device. */
    dismiss: 'Dismiss',
  },
} as const;
