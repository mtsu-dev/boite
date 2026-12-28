import { expect, test } from 'vitest';
import type { QuotaWindow } from '@boite/contracts';
import { quotaEnds, quotaPace, type QuotaVerdict } from './quota-pace';
import { quotaTone } from './quota-reader.svelte';

const NOW = 1_800_000_000_000;
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const FIVE = 5 * HOUR;
const WEEK = 7 * 24 * HOUR;
const MONTH = 30 * 24 * HOUR;

/** A window of this length that ends in so long, and what is used of it. */
const of = (durationMs: number, endsIn: number, usedPercent: number) =>
  quotaPace({ id: 'w', label: 'W', usedPercent, resetsAt: NOW + endsIn, durationMs }, NOW);
const verdict = (...of_: Parameters<typeof of>): QuotaVerdict => of(...of_)!.verdict;

// The same cases are in the tests of `limits/pace.rs`.
test.each([['5 hours', FIVE], ['7 days', WEEK], ['a month', MONTH]])('a window of %s is told by an even use of its time', (_name, length) => {
  // Just begun, whatever was used.
  expect(of(length, length, 0)).toEqual({ line: 100, verdict: { kind: 'even' } });
  expect(verdict(length, length / 100 * 96, 40)).toEqual({ kind: 'early' });
  // Half of it.
  expect(of(length, length / 2, 50)).toEqual({ line: 50, verdict: { kind: 'even' } });
  expect([verdict(length, length / 2, 55), verdict(length, length / 2, 45)]).toEqual([{ kind: 'even' }, { kind: 'even' }]);
  expect(verdict(length, length / 2, 80)).toEqual({ kind: 'ahead', by: 30, endsAt: NOW + length / 8 });
  expect(verdict(length, length / 2, 30)).toEqual({ kind: 'spare', by: 20 });
  // Almost over.
  const last = verdict(length, length / 10, 96);
  expect(last).toEqual({ kind: 'ahead', by: expect.closeTo(6, 6), endsAt: expect.any(Number) });
  expect(last.kind === 'ahead' && last.endsAt < NOW + length / 10).toBe(true);
  expect(verdict(length, length / 10, 60)).toEqual({ kind: 'spare', by: expect.closeTo(30, 6) });
  // Nothing is left, and what is past says nothing.
  expect(verdict(length, length / 2, 100)).toEqual({ kind: 'spent' });
  expect([of(length, 0, 40), of(length, -MINUTE, 40)]).toEqual([null, null]);
  // The clock of the machine that says it is a few minutes ahead of this one, or its window is not that long.
  expect(of(length, length + 4 * MINUTE, 0)!.line).toBe(100);
  expect(of(length, length + 60 * MINUTE, 0)).toBeNull();
});

test('nothing is said without a length or a reset, and an older core names the usual lengths', () => {
  const window = (id: string, label: string, resetsAt: number | null = NOW + HOUR): QuotaWindow => ({ id, label, usedPercent: 50, resetsAt });
  expect(quotaPace(window('five_hour', '5 hours', null), NOW)).toBeNull();
  expect(quotaPace(window('window', 'Current'), NOW)).toBeNull();
  expect(quotaPace(window('credits', 'Credits'), NOW)).toBeNull();
  expect(quotaPace(window('five_hour', '5 hours'), NOW)?.line).toBe(20);
  // The month that ends on the first of March 2027 has 28 days.
  const march = Date.UTC(2027, 2, 1);
  expect(quotaPace(window('monthly', 'Monthly', march), march - 14 * 24 * HOUR)?.line).toBe(50);
});

test('the colour comes sooner when it ends before the window opens again, and red within the hour', () => {
  const tone = (length: number, endsIn: number, used: number) => quotaTone(used, quotaEnds(of(length, endsIn, used), NOW));
  expect(tone(WEEK, WEEK / 2, 50)).toBe('ok');
  expect(tone(WEEK, WEEK / 2, 65)).toBe('low');
  expect(tone(FIVE, 4 * HOUR, 40)).toBe('low');
  expect(tone(FIVE, 4 * HOUR, 60)).toBe('end');
  // It has just begun.
  expect(tone(FIVE, FIVE - MINUTE, 60)).toBe('ok');
});
