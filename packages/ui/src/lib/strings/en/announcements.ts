export const strings = {

  /** The Boite team's messages behind the rail's megaphone button (`components/AnnouncementsButton.svelte`). */
  announcements: {
    trigger: 'News from Boite',
    unreadOne: 'News from Boite, 1 unread',
    unreadMany: 'News from Boite, {count} unread',
    heading: 'News from Boite',
    close: 'Close',
    empty: 'Nothing yet. Messages from the Boite team will show up here.',
    blocked: 'Your organization turned off update checks, so Boite does not fetch these messages.',
    failed: 'Could not check for new messages. The last ones are shown.',
    open: 'Read more',
    newItem: 'New',
  },
} as const;
