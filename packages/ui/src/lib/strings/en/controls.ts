export const strings = {

  /** The buttons a device shows or puts away, on the Appearance page and in a button's right click. */
  controls: {
    heading: 'Buttons',
    headingHint: 'Pick a set at the top, or turn a button below on or off by itself. A hidden button stays reachable from the command palette and the keyboard shortcuts.',
    preset: 'Show',
    everyday: 'Essentials',
    developer: 'Every button',
    /** Lit, never picked: the switches below no longer match either set. */
    custom: 'My picks',
    /** One plain line under the set row: what the switches below now show. */
    presetResult: {
      everyday: 'The buttons most people use. The others wait in menus and the palette.',
      developer: 'Every optional button, in every place below.',
      custom: 'Your own mix, switched below. Pick a set to start over.'
    },
    /** How many of the switches below are on. */
    shownCount: '{shown} of {total} shown',
    header: 'Conversation header',
    composer: 'Message bar',
    sidebar: 'Sidebar',
    panel: 'Side panel menu',
    branch: 'Branch',
    context: 'Context gauge',
    hide: 'Hide this button',
    customize: 'Customize',
    allHidden: 'Every card is hidden on this device.'
  }
} as const;
