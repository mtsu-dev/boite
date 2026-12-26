import { AlarmClock, AlarmClockOff, CalendarClock, Moon, Sun, Sunrise } from '@lucide/svelte';
import { threadSnoozed, type ThreadId, type ThreadSummary } from '@boite/contracts';
import type { MenuItem } from './menu';
import { clock, dateTime } from './schedule';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';

/*
 * Putting a thread off until later (`threads.snooze`): the times a person
 * picks from, said in their own clock, and the thread menu's rows for them.
 */

export type SnoozeChoice = 'hour' | 'evening' | 'morning' | 'week';

/** The evening a thread comes back to, and the morning. */
const EVENING_HOUR = 18;
const MORNING_HOUR = 9;
const HOUR_MS = 3_600_000;

/** When a choice brings the thread back, in this device's time; null when the choice makes no sense now (this evening, once it is evening). */
export function snoozeTime(choice: SnoozeChoice, now = Date.now()): number | null {
  const at = new Date(now);
  if (choice === 'hour') return now + HOUR_MS;
  if (choice === 'evening') {
    at.setHours(EVENING_HOUR, 0, 0, 0);
    // An evening less than an hour away is no later than In an hour.
    return at.getTime() - now > HOUR_MS ? at.getTime() : null;
  }
  if (choice === 'morning') {
    at.setDate(at.getDate() + 1);
    at.setHours(MORNING_HOUR, 0, 0, 0);
    return at.getTime();
  }
  // Next week starts on Monday; on a Monday, the one after.
  const days = ((8 - at.getDay()) % 7) || 7;
  at.setDate(at.getDate() + days);
  at.setHours(MORNING_HOUR, 0, 0, 0);
  return at.getTime();
}

const GLYPHS: Record<SnoozeChoice, MenuItem['glyph']> = { hour: AlarmClock, evening: Moon, morning: Sunrise, week: Sun };

/** The rows a thread's menu opens to put it off, each saying when it comes back, under a way back. */
export function snoozeChoiceItems(now = Date.now()): MenuItem[] {
  const choices = (['hour', 'evening', 'morning', 'week'] as const).flatMap(choice => {
    const at = snoozeTime(choice, now);
    if (at === null) return [];
    // This evening and Tomorrow morning already name the day: their hint is the time alone.
    const hint = choice === 'evening' ? clock(`${EVENING_HOUR}:00`) : choice === 'morning' ? clock(`${MORNING_HOUR}:00`) : dateTime(at, now);
    return [{ id: `snooze:${choice}`, label: strings.snooze[choice], glyph: GLYPHS[choice], hint }];
  });
  return [
    { id: 'back', label: strings.snooze.title, title: strings.sidebar.backToThreadMenu, back: true },
    ...choices,
    { id: 'snooze:custom', label: strings.snooze.custom, glyph: CalendarClock },
  ];
}

/** The thread menu's row: the choices for a listed thread, Show now for a hidden one. */
export function snoozeItem(thread: Pick<ThreadSummary, 'snoozedUntil' | 'archived'>, now = Date.now()): MenuItem {
  if (threadSnoozed(thread)) {
    return { id: 'unsnooze', label: strings.snooze.showNow, glyph: AlarmClockOff, hint: snoozeBack(thread.snoozedUntil!, now) };
  }
  // Every row in a list holds its menu ready: the times are written when the choices are shown, not before.
  return { id: 'snooze', label: strings.snooze.menu, glyph: AlarmClock, submenu: true, hint: '›', get items() { return snoozeChoiceItems(now); } };
}

/** "Back tomorrow at 09:00". */
export function snoozeBack(until: number, now = Date.now()): string {
  return fill(strings.snooze.back, { when: dateTime(until, now) });
}

/** The time a picked row stands for: a preset's, or null for one that needs the date and time asked. */
export function pickedSnooze(action: string, now = Date.now()): number | null {
  const choice = action.slice('snooze:'.length);
  return choice === 'hour' || choice === 'evening' || choice === 'morning' || choice === 'week' ? snoozeTime(choice, now) : null;
}

/**
 * Hide the thread until `until`, or list it again with null; true once its
 * machine took it. The row follows the `thread.updated` the core sends before
 * its answer, as every other client's does.
 */
export async function snoozeThread(store: Store, threadId: ThreadId, until: number | null): Promise<boolean> {
  const { client, clientGeneration } = store;
  if (!client) return false;
  try {
    await client.call('threads.snooze', { threadId, until });
    return true;
  } catch (error) {
    if (store.client === client && store.clientGeneration === clientGeneration) store.reportError(error);
    return false;
  }
}
