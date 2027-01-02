import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import type { AgentRoutine } from '@boite/contracts';
import { dateTime, describeSchedule, localZone, nextWakeLine, previewNext, routineName, routineState, routineTitle } from './schedule';
import { setLocaleSetting } from './i18n.svelte';

const zone = localZone();
// Tuesday 2026-10-06, 10:00 local.
const now = new Date(2026, 9, 6, 10, 0).getTime();
beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(now); });
afterEach(() => { vi.useRealTimers(); });

test('a schedule reads as one sentence, in the words a person would use', () => {
  expect(describeSchedule({ kind: 'interval', everyMinutes: 60 })).toBe('Every hour');
  expect(describeSchedule({ kind: 'interval', everyMinutes: 120 })).toBe('Every 2 hours');
  expect(describeSchedule({ kind: 'interval', everyMinutes: 45 })).toBe('Every 45 minutes');
  expect(describeSchedule({ kind: 'interval', everyMinutes: 2880 })).toBe('Every 2 days');
  expect(describeSchedule({ kind: 'daily', time: '09:00', timezone: zone })).toBe('Every day at 9:00 AM');
  expect(describeSchedule({ kind: 'daily', time: '09:00', timezone: zone, days: [1, 2, 3, 4, 5] })).toBe('Weekdays at 9:00 AM');
  expect(describeSchedule({ kind: 'daily', time: '10:30', timezone: zone, days: [0, 6] })).toBe('Weekends at 10:30 AM');
  expect(describeSchedule({ kind: 'daily', time: '18:00', timezone: zone, days: [5, 1] })).toBe('Every Monday and Friday at 6:00 PM');
  expect(describeSchedule({ kind: 'once', at: new Date(2026, 9, 7, 9, 0).getTime() })).toBe('Once, tomorrow at 9:00 AM');
  // A routine saved on a machine in another zone names it.
  const away = zone === 'Asia/Tokyo' ? 'Europe/Paris' : 'Asia/Tokyo';
  expect(describeSchedule({ kind: 'daily', time: '09:00', timezone: away })).toBe(`Every day at 9:00 AM (${away})`);
});

test('the form previews the next run on a picked weekday, later today or on a later day', () => {
  expect(previewNext({ kind: 'daily', time: '11:00', timezone: zone })).toBe(new Date(2026, 9, 6, 11, 0).getTime());
  expect(previewNext({ kind: 'daily', time: '09:00', timezone: zone })).toBe(new Date(2026, 9, 7, 9, 0).getTime());
  // Tuesday at 10:00: Monday's 09:00 is next week.
  expect(previewNext({ kind: 'daily', time: '09:00', timezone: zone, days: [1] })).toBe(new Date(2026, 9, 12, 9, 0).getTime());
  expect(previewNext({ kind: 'once', at: now - 1 })).toBeNull();
});

test('calendar reminders describe and preview their actual timezone and calendar date', () => {
  const monthly = { kind: 'monthly' as const, day: 31, time: '09:00', timezone: 'Europe/Paris' };
  const yearly = { kind: 'yearly' as const, month: 11, day: 14, time: '09:00', timezone: 'Asia/Tokyo' };
  expect(describeSchedule(monthly)).toBe(`Every month on day 31 at 9:00 AM${zone === monthly.timezone ? '' : ' (Europe/Paris)'}`);
  expect(describeSchedule(yearly)).toBe(`Every year on November 14 at 9:00 AM${zone === yearly.timezone ? '' : ' (Asia/Tokyo)'}`);
  expect(previewNext(monthly, Date.parse('2027-01-31T08:00:00Z'))).toBe(Date.parse('2027-03-31T07:00:00Z'));
  expect(previewNext(yearly, Date.parse('2026-11-14T00:00:00Z'))).toBe(Date.parse('2027-11-14T00:00:00Z'));
});

test('a routine names itself from its first words and says where it stands', () => {
  expect(routineName('Sum up the new issues.\nThen post them.')).toBe('Sum up the new issues.');
  expect(routineName('Read every new message in the shared inbox and tell me which ones need an answer today')).toBe('Read every new message in the shared inbox and tell me...');
  const routine = { schedule: { kind: 'once', at: now + 60_000 }, enabled: true, nextAt: now + 60_000, lastScheduledAt: null } as AgentRoutine;
  expect(routineState(routine)).toEqual({ kind: 'next', text: 'Next: today at 10:01 AM' });
  expect(routineState({ ...routine, enabled: false, nextAt: null }).kind).toBe('paused');
  expect(routineState({ ...routine, lastScheduledAt: now, nextAt: null }).kind).toBe('done');
});

test('the next wake reads its time first, without the closing period of a name, and the morning brief in the language of the moment', async () => {
  expect(nextWakeLine({ label: 'Sum up the build status.', at: now + 60_000 })).toBe('Next: 10:01 AM, Sum up the build status');
  expect(nextWakeLine({ label: 'Morning brief', at: now + 24 * 3_600_000 })).toMatch(/^Next: tomorrow at 10:00 AM, Morning brief$/);
  await setLocaleSetting('fr');
  try {
    expect(routineTitle('Morning brief')).not.toBe('Morning brief');
    expect(nextWakeLine({ label: 'Morning brief', at: now + 60_000 })).toMatch(/^Réveil à 10.01.*, /);
    // French drops the zero of a 'numeric' hour, and has a word for the first of a month.
    expect(describeSchedule({ kind: 'daily', time: '09:00', timezone: zone })).toContain('09:00');
    expect(dateTime(new Date(2027, 0, 1, 9, 5).getTime(), now)).toBe('ven. 1er janv. 2027 à 09:05');
    expect(dateTime(new Date(2027, 0, 11, 9, 5).getTime(), now)).toBe('lun. 11 janv. 2027 à 09:05');
    expect(describeSchedule({ kind: 'yearly', month: 5, day: 1, time: '18:00', timezone: zone })).toContain('1er mai');
    expect(describeSchedule({ kind: 'monthly', day: 1, time: '18:00', timezone: zone })).toBe('Le 1er de chaque mois à 18:00');
  } finally { await setLocaleSetting('system'); }
});
