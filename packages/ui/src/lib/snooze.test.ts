import { expect, onTestFinished, test, vi } from 'vitest';
import { pickedSnooze, snoozeBack, snoozeChoiceItems, snoozeItem, snoozeTime } from './snooze';

/** A Wednesday, in this device's time. */
const at = (day: number, hours: number, minutes = 0) => new Date(2026, 11, day, hours, minutes).getTime();
const wednesday = at(9, 10, 30);

test('each choice brings the thread back at a time said in this device clock', () => {
  expect(snoozeTime('hour', wednesday)).toBe(wednesday + 3_600_000);
  expect(snoozeTime('evening', wednesday)).toBe(at(9, 18));
  expect(snoozeTime('morning', wednesday)).toBe(at(10, 9));
  // Next week starts on Monday morning.
  expect(snoozeTime('week', wednesday)).toBe(at(14, 9));
  // On a Monday it is the Monday after, and past midnight tomorrow morning is still the next day's.
  expect(snoozeTime('week', at(14, 8))).toBe(at(21, 9));
  expect(snoozeTime('morning', at(9, 23, 50))).toBe(at(10, 9));
});

test('This evening leaves the choices once it is no later than In an hour', () => {
  expect(snoozeTime('evening', at(9, 17, 30))).toBeNull();
  expect(snoozeTime('evening', at(9, 19))).toBeNull();
  const ids = (now: number) => snoozeChoiceItems(now).map(item => item.id);
  expect(ids(wednesday)).toEqual(['back', 'snooze:hour', 'snooze:evening', 'snooze:morning', 'snooze:week', 'snooze:custom']);
  expect(ids(at(9, 19))).toEqual(['back', 'snooze:hour', 'snooze:morning', 'snooze:week', 'snooze:custom']);
  // Each preset says when it brings the thread back, without naming again a day its label names.
  const hint = (id: string) => snoozeChoiceItems(wednesday).find(item => item.id === id)?.hint;
  expect(hint('snooze:morning')).toMatch(/^9:00\sAM$/);
  expect(hint('snooze:evening')).toMatch(/^6:00\sPM$/);
  expect(hint('snooze:hour')).toMatch(/^today at /);
});

test('a pick stands for its time, and Pick a date and time asks for one', () => {
  expect(pickedSnooze('snooze:morning', wednesday)).toBe(at(10, 9));
  expect(pickedSnooze('snooze:custom', wednesday)).toBeNull();
  expect(snoozeBack(at(10, 9), wednesday)).toMatch(/^Back tomorrow/);
});

test('a hidden thread offers Show now, a listed one the choices', () => {
  expect(snoozeItem({ snoozedUntil: null, archived: false }, wednesday)).toMatchObject({ id: 'snooze', submenu: true });
  expect(snoozeItem({ snoozedUntil: at(10, 9), archived: false }, wednesday)).toMatchObject({ id: 'unsnooze', label: 'Show now' });
});

test('the rows of a list hold their menus without writing one time of them', () => {
  const written = vi.spyOn(Intl.DateTimeFormat.prototype, 'resolvedOptions');
  onTestFinished(() => written.mockRestore());
  const row = snoozeItem({ snoozedUntil: null, archived: false }, wednesday);
  expect(written).not.toHaveBeenCalled();
  expect(row.items?.map(item => item.id)).toContain('snooze:hour');
  expect(written).toHaveBeenCalled();
});
