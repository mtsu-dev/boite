export const strings = {

  /** Usage, Whip: the cracks of the Whip per day, conversation and model (`components/WhipStats.svelte`). */
  whips: {
    button: 'Whip',
    show: 'Show the Whip tally',
    hide: 'Back to usage',
    total: { one: '{count} crack in {days} days', many: '{count} cracks in {days} days' },
    today: 'Today',
    bestDay: 'Best day',
    streak: 'Streak',
    streakDays: { one: '{count} day', many: '{count} days' },
    allTime: 'All time',
    none: 'None yet',
    series: 'Cracks',
    chartLabel: 'Whip cracks per day',
    threads: 'Most whipped conversations',
    models: 'Most whipped models',
    top: 'Favourite target',
    cracks: { one: '{count} crack', many: '{count} cracks' },
    lastCrack: 'last {when}',
    unattributed: { one: '{count} crack with no conversation open', many: '{count} cracks with no conversation open' },
    empty: 'No crack in {days} days. Throw the Whip from the bottom controls and flick it over a conversation: every crack lands here.',
    loading: 'Reading the cracks',
    unsupported: 'This machine does not keep a Whip tally yet. Update Boite on it.',
    open: 'Open {thread}'
  }
} as const;
