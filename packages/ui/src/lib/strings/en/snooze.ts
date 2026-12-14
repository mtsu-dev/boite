export const strings = {

  /** A thread put off until later: hidden from the lists until a chosen time, then back unread. */
  snooze: {
    /** The thread menu's row that opens the choices. */
    menu: 'Hide until later',
    /** The choices' way back names the level it stands on. */
    title: 'Hide until',
    hour: 'In an hour',
    evening: 'This evening',
    morning: 'Tomorrow morning',
    week: 'Next week',
    custom: 'Pick a date and time',
    /** On a hidden thread's menu: lists it again at once. */
    showNow: 'Show now',
    /** Under Show now and on a hidden row: `{when}` reads "tomorrow at 09:00". */
    back: 'Back {when}',
    /** The fold under Recent that lists the hidden threads. */
    group: 'Hidden until later',
    dateAndTime: 'Date and time',
    hide: 'Hide',
    /** The picked time is gone or more than a year ahead. */
    invalid: 'Pick a time in the future, within a year.',
  }
} as const;
