import { afterEach, expect, test, vi } from 'vitest';
import { ATTENTION_IDLE_MS } from '@boite/contracts';
import { PRESENCE_POLL_MS, watchAttention, type Presence } from './attention';
import { REST_BEAT_MS } from './beat';

afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

test('a page counts as watched while shown, focused and used lately', () => {
  vi.useFakeTimers();
  let visibility: DocumentVisibilityState = 'visible', focused = true;
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
  const seen: boolean[] = [];
  const stop = watchAttention((value) => seen.push(value));
  expect(seen).toEqual([true]);
  // The phone locked, or the app went to the background.
  visibility = 'hidden'; document.dispatchEvent(new Event('visibilitychange'));
  visibility = 'visible'; document.dispatchEvent(new Event('visibilitychange'));
  // The desktop window behind another one.
  focused = false; window.dispatchEvent(new Event('blur'));
  focused = true; window.dispatchEvent(new Event('focus'));
  // iOS may suspend the page with no visibility change first.
  window.dispatchEvent(new Event('pagehide'));
  window.dispatchEvent(new Event('pageshow'));
  expect(seen).toEqual([true, false, true, false, true, false, true]);
  // A PC left alone stops counting; a key or a touch brings it back, and use keeps it.
  vi.advanceTimersByTime(ATTENTION_IDLE_MS / 2);
  window.dispatchEvent(new Event('pointermove'));
  vi.advanceTimersByTime(ATTENTION_IDLE_MS - 1);
  expect(seen.at(-1)).toBe(true);
  vi.advanceTimersByTime(1);
  expect(seen.at(-1)).toBe(false);
  window.dispatchEvent(new KeyboardEvent('keydown'));
  expect(seen.slice(7)).toEqual([false, true]);
  stop();
  visibility = 'hidden'; document.dispatchEvent(new Event('visibilitychange'));
  expect(seen).toHaveLength(9);
});

test('in the desktop shell, the window in front and the whole system\'s input decide', async () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  // The webview keeps saying it has focus behind other windows and on a locked screen.
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  let presence: Presence = { idleMs: 0, foreground: true };
  const seen: boolean[] = [], uses: number[] = [];
  const stop = watchAttention((value) => seen.push(value), (at) => uses.push(at), async () => presence);
  await vi.advanceTimersByTimeAsync(0);
  expect(seen).toEqual([true]);
  // Chris sends a message, then leaves the PC with Boite in front: no input anywhere.
  presence = { idleMs: ATTENTION_IDLE_MS, foreground: true };
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(seen).toEqual([true, false]);
  // Back, but in another application.
  presence = { idleMs: 0, foreground: false };
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(seen).toEqual([true, false]);
  // Boite in front again: its use is reported with the system's time of the last input.
  presence = { idleMs: 1_000, foreground: true };
  const before = uses.length;
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(seen).toEqual([true, false, true]);
  expect(uses.length).toBeGreaterThan(before);
  expect(Date.now() - uses.at(-1)!).toBe(1_000);
  stop();
});

test('behind another window the shell is asked once in ten seconds, and at once when a key says the page is back', async () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  let presence: Presence = { idleMs: 0, foreground: false };
  const source = vi.fn(async () => presence);
  const seen: boolean[] = [];
  const stop = watchAttention((value) => seen.push(value), undefined, source);
  await vi.advanceTimersByTimeAsync(0);
  source.mockClear();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(source).toHaveBeenCalledTimes(60_000 / REST_BEAT_MS);
  for (let turn = 0; turn < 10; turn++) window.dispatchEvent(new WheelEvent('wheel'));
  expect(source).toHaveBeenCalledTimes(60_000 / REST_BEAT_MS);
  presence = { idleMs: 0, foreground: true };
  window.dispatchEvent(new KeyboardEvent('keydown'));
  await vi.advanceTimersByTimeAsync(0);
  expect(seen.at(-1)).toBe(true);
  source.mockClear();
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(source).toHaveBeenCalledTimes(1);
  stop();
  expect(vi.getTimerCount()).toBe(0);
});

test('an older shell without presence leaves the page\'s own signals', async () => {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const seen: boolean[] = [];
  const stop = watchAttention((value) => seen.push(value), undefined, () => Promise.reject(new Error('unknown command')));
  await Promise.resolve(); await Promise.resolve();
  window.dispatchEvent(new Event('focus'));
  expect(seen).toEqual([true]);
  stop();
});

test('shared presence watchers poll once, pause polling while hidden, and throttle rapid pointermove while attentive', async () => {
  vi.useFakeTimers();
  let visibility: DocumentVisibilityState = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const presence: Presence = { idleMs: 0, foreground: true };
  const source = vi.fn(async () => presence);
  const activeA = vi.fn();
  const seenA: boolean[] = [], seenB: boolean[] = [];

  const stopA = watchAttention((v) => seenA.push(v), activeA, source, 60_000);
  const stopB = watchAttention((v) => seenB.push(v), undefined, source, 120_000);
  await vi.advanceTimersByTimeAsync(0);
  expect(source).toHaveBeenCalledTimes(1);
  expect(seenA).toEqual([true]);
  expect(seenB).toEqual([true]);

  // One poll per interval shared across both watchers.
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(source).toHaveBeenCalledTimes(2);

  // Rapid pointermove burst while already attentive is throttled.
  activeA.mockClear();
  for (let i = 0; i < 20; i++) {
    vi.advanceTimersByTime(10);
    window.dispatchEvent(new Event('pointermove'));
  }
  expect(activeA.mock.calls.length).toBeLessThanOrEqual(2);

  // Hiding stops the presence poll completely until visible again.
  const callsBeforeHide = source.mock.calls.length;
  visibility = 'hidden';
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS * 4);
  expect(source).toHaveBeenCalledTimes(callsBeforeHide);
  expect(seenA.at(-1)).toBe(false);
  expect(seenB.at(-1)).toBe(false);

  visibility = 'visible';
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(0);
  expect(source).toHaveBeenCalledTimes(callsBeforeHide + 1);
  expect(seenA.at(-1)).toBe(true);
  expect(seenB.at(-1)).toBe(true);

  stopA();
  stopB();
});

test('a stale presence rejection does not overwrite a newer reading or disable polling, and disposers are idempotent', async () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);

  let rejectFirst!: (error: Error) => void;
  let calls = 0;
  const source = vi.fn(() => {
    calls += 1;
    if (calls === 1) return new Promise<Presence>((_, reject) => { rejectFirst = reject; });
    return Promise.resolve<Presence>({ idleMs: 0, foreground: false });
  });

  const seen: boolean[] = [];
  const stop1 = watchAttention((v) => seen.push(v), undefined, source, 60_000);
  expect(source).toHaveBeenCalledTimes(1);

  // Trigger a newer reading that resolves with foreground: false before the first rejects.
  await vi.advanceTimersByTimeAsync(PRESENCE_POLL_MS);
  expect(source).toHaveBeenCalledTimes(2);
  expect(seen.at(-1)).toBe(false);

  rejectFirst(new Error('stale ipc error'));
  await Promise.resolve();
  await Promise.resolve();
  expect(seen.at(-1)).toBe(false);

  // Polling stays alive on the next tick.
  await vi.advanceTimersByTimeAsync(REST_BEAT_MS);
  expect(source).toHaveBeenCalledTimes(3);

  // Stop and remount; calling the stale stop1 again must not evict the new hub or double polls.
  stop1();
  const stop2 = watchAttention(() => {}, undefined, source, 60_000);
  stop1();
  const stop3 = watchAttention(() => {}, undefined, source, 60_000);
  await vi.advanceTimersByTimeAsync(0);
  const countAfterRemount = source.mock.calls.length;
  await vi.advanceTimersByTimeAsync(REST_BEAT_MS);
  expect(source).toHaveBeenCalledTimes(countAfterRemount + 1);

  stop2();
  stop3();
});
test('a pointer that stands still while the page changes under it is no use', () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const seen: boolean[] = [];
  const stop = watchAttention((value) => seen.push(value));
  const pointer = (x: number, y: number) => window.dispatchEvent(new MouseEvent('pointermove', { screenX: x, screenY: y }));
  pointer(400, 300);
  // WebKit sends a pointermove at the same place each time the content under a resting pointer moves (a ticking clock, a scroll).
  for (let i = 0; i < ATTENTION_IDLE_MS / 1000; i++) {
    vi.advanceTimersByTime(1000);
    pointer(400, 300);
  }
  expect(seen).toEqual([true, false]);
  // A pointer that moves is use again.
  pointer(401, 300);
  expect(seen).toEqual([true, false, true]);
  stop();
});
