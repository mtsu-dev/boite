import { expect, test, vi } from 'vitest';
import { idleWork, whenIdle } from './idle';

test('an idle task can be cancelled before it runs', () => {
  vi.useFakeTimers();
  try {
    const task = vi.fn();
    whenIdle(task)();
    vi.advanceTimersByTime(2000);
    expect(task).not.toHaveBeenCalled();
    whenIdle(task);
    vi.advanceTimersByTime(2000);
    expect(task).toHaveBeenCalledTimes(1);
  } finally {
    vi.useRealTimers();
  }
});

test('long work gives the page back every few milliseconds, and ends at once when the page is hidden', () => {
  vi.useFakeTimers();
  try {
    let steps = 0;
    // Each step takes a millisecond.
    const work = (function* () { while (steps < 100) { steps += 1; vi.setSystemTime(Date.now() + 1); vi.advanceTimersByTime(1); yield; } })();
    idleWork(work, 350);
    vi.advanceTimersByTime(349);
    expect(steps).toBe(0);
    vi.advanceTimersByTime(21);
    expect(steps).toBeGreaterThan(0);
    expect(steps).toBeLessThan(20);
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
    document.dispatchEvent(new Event('visibilitychange'));
    expect(steps).toBe(100);
    hidden.mockRestore();
  } finally {
    vi.useRealTimers();
  }
});
