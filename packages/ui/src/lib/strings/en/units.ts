export const strings = {

  units: {
    bytes: 'B',
    kilobytes: 'kB',
    megabytes: 'MB',
    gigabytes: 'GB',
    milliseconds: 'ms',
    seconds: 's',
    tokens: 'tokens',
    tokenOne: 'token',
    days: 'days',
    /** A day in a short clock: `2d 03h` of work. */
    day: 'd',
    /** A stopwatch's reading (`lib/format.ts` elapsed): a turn's footer, a tool, a subagent. */
    elapsed: { seconds: '{s}s', minutes: '{m}m {s}s', hours: '{h}h {m}m', days: '{d}d {h}h' }
  }
} as const;
