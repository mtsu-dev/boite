import { afterEach, expect, test, vi } from 'vitest';
import { appUpdater } from './app-update.svelte';
import { watchUpdates } from './update-watch';

afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

test('an app that starts in the tray, where nothing is drawn, looks for its updates too', () => {
  vi.useFakeTimers();
  vi.spyOn(globalThis, 'requestAnimationFrame').mockReturnValue(1);
  const stopped = vi.fn(), start = vi.spyOn(appUpdater, 'start').mockReturnValue(stopped);
  const stop = watchUpdates(() => []);
  vi.advanceTimersByTime(10_000);
  expect(start).toHaveBeenCalledTimes(1);
  stop();
  expect(stopped).toHaveBeenCalledTimes(1);
});

test('a window on screen looks for them once its first picture is drawn, and once only', () => {
  vi.useFakeTimers();
  let draw: FrameRequestCallback = () => undefined;
  vi.spyOn(globalThis, 'requestAnimationFrame').mockImplementation((callback) => { draw = callback; return 1; });
  const start = vi.spyOn(appUpdater, 'start').mockReturnValue(() => undefined);
  const stop = watchUpdates(() => []);
  vi.advanceTimersByTime(500);
  expect(start).not.toHaveBeenCalled();
  draw(0);
  vi.advanceTimersByTime(10_000);
  expect(start).toHaveBeenCalledTimes(1);
  stop();
});

test('a window that closes before its first picture leaves nothing behind', () => {
  vi.useFakeTimers();
  vi.spyOn(globalThis, 'requestAnimationFrame').mockReturnValue(1);
  const start = vi.spyOn(appUpdater, 'start').mockReturnValue(() => undefined);
  watchUpdates(() => [])();
  vi.advanceTimersByTime(10_000);
  expect(start).not.toHaveBeenCalled();
});
