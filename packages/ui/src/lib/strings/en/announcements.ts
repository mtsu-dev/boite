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
    /** What changed in the installed versions: one card for the version running, the others in the history. */
    versions: {
      translate: 'Translate',
      translating: 'Translating',
      original: 'Show original',
      translationFailed: 'Translation unavailable. Try again or check the title model in Settings.',
      /** Opens the list of past notes in place of the news. */
      history: 'History',
      historyHeading: 'Version history',
      noteHeading: 'Release notes',
      back: 'Back',
      /** `{date}` is the build's day, `December 11`. */
      nightly: '{date} Nightly',
      release: 'Release {version}',
      /** A version that is neither a Nightly nor a release, `2.0.0-beta.1`. */
      other: 'Version {version}',
      /** The second build of one day: `{title} · 2`. */
      sameDay: '{title} · {n}',
      /** The line under a Nightly's title: its exact number. */
      build: 'Boite {version}',
      /** The line under a release's title: its day, `December 4, 2026`. */
      released: 'Boite · {date}',
      /** The X on the card: the note leaves Activity on every device and stays in the history. */
      hide: 'Hide this note',
      hidden: 'Note hidden',
      undo: 'Undo',
      moreOne: 'Show the last change',
      moreMany: 'Show {count} more changes',
      less: 'Show less',
    },
  },
} as const;
