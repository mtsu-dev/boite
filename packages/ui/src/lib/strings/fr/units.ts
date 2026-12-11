import type { Translation } from '../../i18n.svelte';

export const fr: Translation = {

  units: {
    bytes: 'o',
    kilobytes: 'ko',
    megabytes: 'Mo',
    gigabytes: 'Go',
    milliseconds: 'ms',
    seconds: 's',
    tokens: 'jetons',
    tokenOne: 'jeton',
    days: 'jours',
    /** A day in a short clock: `2j 03h` of work. */
    day: 'j',
    elapsed: { seconds: '{s}\u00a0s', minutes: '{m}\u00a0min\u00a0{s}\u00a0s', hours: '{h}\u00a0h\u00a0{m}', days: '{d}\u00a0j\u00a0{h}\u00a0h' }
  }
};
