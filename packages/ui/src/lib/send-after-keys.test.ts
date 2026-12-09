import { afterEach, expect, test, vi } from 'vitest';
import { sendAfterKeys } from './send-after-keys';

afterEach(() => { vi.useRealTimers(); });

test('a click on Send long after the last key sends at once', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  vi.advanceTimersByTime(1000);
  keys.send(send);
  expect(send).toHaveBeenCalledOnce();
});

test('a click on Send while typed keys are still landing waits for them, then sends once', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  keys.send(send);
  // A second click while it waits adds no second send.
  keys.send(send);
  expect(send).not.toHaveBeenCalled();
  // The keys the webview held back keep landing after the click.
  for (let index = 0; index < 5; index++) { vi.advanceTimersByTime(100); keys.typed(); }
  expect(send).not.toHaveBeenCalled();
  vi.advanceTimersByTime(300);
  expect(send).toHaveBeenCalledOnce();
});

test('keys that never stop do not hold the message for more than a few seconds', () => {
  vi.useFakeTimers();
  const keys = sendAfterKeys();
  const send = vi.fn();
  keys.typed();
  keys.send(send);
  for (let index = 0; index < 60 && !send.mock.calls.length; index++) { vi.advanceTimersByTime(100); keys.typed(); }
  expect(send).toHaveBeenCalledOnce();
});
