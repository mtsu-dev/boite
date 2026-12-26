import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { REST_BEAT_MS, beat } from './beat';

const root = document.documentElement;
let visibility: DocumentVisibilityState = 'visible';
/** Observers of the page answer once the code that changed it is done. */
const rest = async (yes: boolean): Promise<void> => { root.toggleAttribute('data-at-rest', yes); await Promise.resolve(); };
const show = (state: DocumentVisibilityState): void => { visibility = state; document.dispatchEvent(new Event('visibilitychange')); };

beforeEach(() => {
  vi.useFakeTimers();
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
});
afterEach(() => { root.removeAttribute('data-at-rest'); vi.useRealTimers(); vi.restoreAllMocks(); });

test('a page nobody looks at wakes the processor once in ten seconds, and a hidden one never', async () => {
  const beats: (number | null)[] = [];
  const stop = beat((waited) => beats.push(waited), 1_000);
  await vi.advanceTimersByTimeAsync(3_000);
  expect(beats).toEqual([null, 1_000, 1_000, 1_000]);
  beats.length = 0;
  await rest(true);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(beats).toEqual(Array(6).fill(REST_BEAT_MS));
  beats.length = 0;
  show('hidden');
  expect(vi.getTimerCount()).toBe(0);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(beats).toEqual([]);
  show('visible');
  expect(beats).toEqual([null]);
  stop();
  expect(vi.getTimerCount()).toBe(0);
});

test('the person who comes back finds it looked at once, then each second again', async () => {
  const beats: (number | null)[] = [];
  await rest(true);
  const stop = beat((waited) => beats.push(waited), 1_000);
  await vi.advanceTimersByTimeAsync(4_000);
  expect(beats).toEqual([null]);
  await rest(false);
  expect(beats).toEqual([null, REST_BEAT_MS]);
  await vi.advanceTimersByTimeAsync(2_000);
  expect(beats).toEqual([null, REST_BEAT_MS, 1_000, 1_000]);
  stop();
  await rest(true);
  expect(vi.getTimerCount()).toBe(0);
});
