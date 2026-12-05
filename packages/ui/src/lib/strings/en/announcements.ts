export const strings = {

  /** The Boite team's messages, Activity's first rows (`components/ActivityNews.svelte`) and the dot on its entries. */
  announcements: {
    heading: 'News from Boite',
    unreadOne: 'News from Boite, 1 unread',
    unreadMany: 'News from Boite, {count} unread',
    /** Said after a row's title while its dot shows. */
    unread: 'unread',
    blocked: 'Your organization turned off update checks, so Boite does not fetch these messages.',
    failed: 'Could not check for new messages. The last ones are shown.',
    open: 'Read more',
    /** Past the newest one, the read ones wait behind this fold. */
    earlier: 'Earlier news ({count})',
    fewer: 'Show less',
  },
} as const;
