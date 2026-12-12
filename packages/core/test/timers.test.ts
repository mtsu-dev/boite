import { afterEach, expect, test } from 'bun:test';
import { DeadlineTimer } from '../src/timers';

const realDateNow = Date.now;
afterEach(() => { Date.now = realDateNow; });

test('DeadlineTimer uses monotonic time so a forward wall-clock jump cannot delay a shorter deadline', async () => {
  let firedAt = 0;
  const startedAt = performance.now();
  const timer = new DeadlineTimer(() => { firedAt = performance.now(); });
  try {
    timer.schedule(60_000);
    // Simulate an NTP/system clock jump forward by 10 minutes while a long timer is armed.
    Date.now = () => realDateNow() + 600_000;
    timer.schedule(15);
    await Bun.sleep(60);
    expect(firedAt).toBeGreaterThan(0);
    expect(firedAt - startedAt).toBeLessThan(500);
  } finally {
    timer.clear();
  }
});
