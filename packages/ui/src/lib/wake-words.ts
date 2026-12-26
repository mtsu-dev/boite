import { fill, strings } from './strings';

type Opening = keyof typeof strings.chat.wakeOpening;

/** What the core opens a turn it began by itself with, in English (`turns/after.rs`, `limited.rs`, `resume.rs`, `alone.rs`). */
const OPENINGS: Record<string, Opening> = {
  'Resumed after a restart': 'restart',
  'Resumed after a crash': 'crash',
  'Resumed after an error': 'error',
  'Resumed after a compaction': 'compaction',
  'Resumed after background work was interrupted': 'work',
  'Resumed after the usage limit reset': 'limit',
  'Resumed after switching away from a usage limit': 'chosen',
  'Resumed with the selected account or model': 'chosen',
  'Resumed interrupted work': 'interrupted',
  'Scheduled wake': 'scheduled'
};

/** The same for a turn that paused for an agent's update (`turns/pause.rs`): the name of the agent, and its new version, stand in it. */
const UPDATES: [RegExp, Opening][] = [
  [/^Resumed: the (.+) update failed$/, 'updateFailed'],
  [/^Resumed: the (.+) update waits for other turns$/, 'updateWaits'],
  [/^Resumed: the (.+) update no longer waits$/, 'updateDropped'],
  [/^Resumed after the (.+) update$/, 'updated']
];

/** Such an opening in the reader's language, or null for any other words. */
export function wakeOpening(text: string): string | null {
  if (Object.hasOwn(OPENINGS, text)) return strings.chat.wakeOpening[OPENINGS[text]!];
  for (const [shape, opening] of UPDATES) {
    const name = shape.exec(text)?.[1];
    if (name) return fill(strings.chat.wakeOpening[opening], { name });
  }
  return null;
}

/** What the core says woke a mochi (`mochis/facts.rs`, `mochis/wakes.rs`). */
const MOCHI: Record<string, keyof typeof strings.chat.wakeMochi> = {
  'Just created': 'created',
  Reset: 'reset',
  'Instructions changed': 'instructions',
  'Just merged': 'merged',
  '1 project event': 'event'
};

/** That event in the reader's language, or null for any other words. */
export function mochiEvent(text: string): string | null {
  if (Object.hasOwn(MOCHI, text)) return strings.chat.wakeMochi[MOCHI[text]!];
  const count = /^(\d+) project events$/.exec(text)?.[1];
  return count ? fill(strings.chat.wakeMochi.events, { count }) : null;
}
