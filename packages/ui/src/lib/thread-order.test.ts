import { expect, test } from 'vitest';
import { compareEntries, compareRecent, compareThreads } from './thread-order';
import { recentDays } from './recent-days';
import { dayBreaks, dayDate, dayHeads, dayLabel } from './day-breaks';

const base = { pinned: false, status: 'idle' as const, lastUserMessageAt: null, createdAt: 0 };

test('pinned first, then waiting, running, queued, idle, then the last message', () => {
  const rows = [
    { ...base, id: 'old-idle', lastUserMessageAt: 1 },
    { ...base, id: 'new-idle', lastUserMessageAt: 9 },
    { ...base, id: 'running', status: 'running' as const },
    { ...base, id: 'queued', status: 'queued' as const },
    { ...base, id: 'waiting', status: 'waiting' as const, lastUserMessageAt: 2 },
    { ...base, id: 'pinned', pinned: true, createdAt: 5 }
  ];
  expect(rows.sort(compareThreads).map((t) => t.id)).toEqual(['pinned', 'waiting', 'running', 'queued', 'new-idle', 'old-idle']);
});

test('one status order: the user\'s turn (a question asked at work, a helper that asks), then a failure, then work', () => {
  const rows = [
    { ...base, id: 'running', status: 'running' as const, lastUserMessageAt: 9 },
    { ...base, id: 'failed', status: 'error' as const, lastUserMessageAt: 8 },
    { ...base, id: 'asks-at-work', status: 'running' as const, openQuestions: 1, lastUserMessageAt: 1 },
    { ...base, id: 'helper-asks', status: 'running' as const, lastUserMessageAt: 2 }
  ];
  const store = { subagents: (id: string) => (id === 'helper-asks' ? { count: 1, asking: 1 } : 0) };
  const entries = rows.map(thread => ({ thread, machine: { store } }));
  expect(entries.sort(compareEntries).map(entry => entry.thread.id)).toEqual(['helper-asks', 'asks-at-work', 'failed', 'running']);
  // Without the helpers, a thread's own state decides.
  expect(rows.sort(compareThreads).map(t => t.id)).toEqual(['asks-at-work', 'failed', 'running', 'helper-asks']);
});

test('Recent reads in strict time order under its pins: a thread that asks keeps its place by time', () => {
  const store = { subagents: () => 0 as const };
  const rows = [
    { ...base, id: 'asks-old', status: 'waiting' as const, lastUserMessageAt: 1 },
    { ...base, id: 'quiet-new', lastUserMessageAt: 9 },
    { ...base, id: 'working-mid', status: 'running' as const, lastUserMessageAt: 5 },
    { ...base, id: 'pinned-old', pinned: true, lastUserMessageAt: 0 }
  ].map(thread => ({ thread, machine: { store } }));
  expect(rows.sort(compareRecent).map(entry => entry.thread.id)).toEqual(['pinned-old', 'quiet-new', 'working-mid', 'asks-old']);
});

test('Recent keeps its pins on top and heads the rest by day, the day the user last spoke in each', () => {
  const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime();
  const entry = (id: string, spoke: number, pinned = false) => ({ id, thread: { pinned, lastUserMessageAt: spoke, createdAt: at(1, 1) } });
  const rows = [entry('pin', at(1, 9), true), entry('a', at(9, 14)), entry('b', at(8, 20)), entry('c', at(8, 7))];
  expect(recentDays(rows).map(row => 'day' in row ? new Date(row.day).getDate() : row.id)).toEqual(['pin', 9, 'a', 8, 'b', 'c']);
  // Everything from one day: no head, the pin and the day's rows as they were.
  expect(recentDays([rows[0]!, rows[1]!])).toEqual([rows[0], rows[1]]);
});

const NOW = new Date(2026, 9, 31, 12, 0).getTime();
const at = (day: number, hour: number) => new Date(2026, 9, day, hour).getTime();

test('a divider opens each new local day, and the first message only when it is not from today', () => {
  const timeline = [
    { id: 'a', createdAt: at(29, 15) }, { id: 'b', createdAt: at(29, 23) },
    { id: 'c', createdAt: at(30, 0) }, { id: 'd', createdAt: at(31, 10) }, { id: 'e', createdAt: at(31, 11) },
  ];
  expect([...dayBreaks(timeline, NOW).keys()]).toEqual(['a', 'c', 'd']);
  expect([...dayBreaks(timeline.slice(3), NOW).keys()]).toEqual([]);
});

test('a message stamped before the one above it opens no day: Yesterday never follows Today', () => {
  const timeline = [{ id: 'a', createdAt: at(31, 0) }, { id: 'b', createdAt: at(30, 23) }, { id: 'c', createdAt: at(31, 1) }];
  expect([...dayBreaks(timeline, NOW).keys()]).toEqual([]);
  expect([...dayBreaks([{ id: 'x', createdAt: at(29, 9) }, ...timeline], NOW).keys()]).toEqual(['x', 'a']);
});

test('a day reads today, yesterday, or spelled out with its year when it is another', () => {
  expect(dayLabel(at(31, 9), NOW)).toBe('Today');
  expect(dayLabel(at(30, 23), NOW)).toBe('Yesterday');
  expect(dayLabel(at(29, 9), NOW)).toMatch(/Thursday.*29|29.*Thursday/);
  expect(dayLabel(new Date(2025, 11, 31).getTime(), NOW)).toMatch(/2025$/);
});

test('the machine-readable day is the local day the chip names, not the UTC one', () => {
  const zone = process.env.TZ;
  process.env.TZ = 'Asia/Tokyo';
  try {
    // 00:30 in Tokyo is still the day before in UTC.
    expect(dayDate(new Date(2026, 9, 31, 0, 30).getTime())).toBe('2026-10-31');
  } finally {
    if (zone === undefined) delete process.env.TZ; else process.env.TZ = zone;
  }
});

test('a list newest first gets a day head above the first row of each day, once it spans more than one', () => {
  const now = new Date(2026, 11, 9, 15).getTime();
  const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime();
  const rows = [{ id: 'a', at: at(9, 14) }, { id: 'b', at: at(9, 9) }, { id: 'c', at: at(8, 20) }, { id: 'd', at: at(2, 10) }];
  const drawn = dayHeads(rows, row => row.at).map(item => 'day' in item ? dayLabel(item.day, now) : item.id);
  expect(drawn).toEqual(['Today', 'a', 'b', 'Yesterday', 'c', expect.stringContaining('2'), 'd']);
  // One day only: a head would only repeat what every row's time says.
  expect(dayHeads(rows.slice(0, 2), row => row.at)).toEqual(rows.slice(0, 2));
  expect(dayHeads([], () => 0)).toEqual([]);
});
