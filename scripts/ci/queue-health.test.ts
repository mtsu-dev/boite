import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { FLAKY_TITLE } from './flaky.ts';
import { flakyTests, health, MINIMUM, stoppedFirst, verdict, type Verdict } from './queue-health.ts';

test('a cancelled group failed only when one of its jobs did', () => {
  expect(verdict('success', [])).toBe('passed');
  expect(verdict('failure', [])).toBe('failed');
  // GitHub cancels the run of the group it removes for a failed check.
  expect(verdict('cancelled', ['success', 'failure', 'cancelled'])).toBe('failed');
  expect(verdict('cancelled', ['success', 'timed_out'])).toBe('failed');
  // Rebuilt behind another group's failure: no verdict of its own.
  expect(verdict('cancelled', ['success', 'cancelled', 'skipped', null])).toBeUndefined();
});

test('the job that may have hit its time limit is the first one cancelled', () => {
  const check = (name: string, conclusion: string | null, completed_at: string | null) => ({ name, conclusion, completed_at });
  const late = check('macOS', 'cancelled', '2026-12-17T17:22:55Z');
  const first = check('Linux arm64', 'cancelled', '2026-12-17T17:22:01Z');
  expect(stoppedFirst([check('Lint', 'success', '2026-12-17T17:10:00Z'), late, first, check('queued', null, null)])).toBe(first);
  expect(stoppedFirst([check('Lint', 'success', '2026-12-17T17:10:00Z')])).toBeUndefined();
});

test('the queue freezes below 70 % once it has enough verdicts', () => {
  const verdicts = (passed: number, failed: number): Verdict[] => [...Array<Verdict>(passed).fill('passed'), ...Array<Verdict>(failed).fill('failed')];
  expect(health(verdicts(2, 8))).toEqual({ passed: 2, failed: 8, rate: 0.2, frozen: true });
  expect(health(verdicts(6, 4))).toMatchObject({ rate: 0.6, frozen: true });
  expect(health(verdicts(7, 3))).toMatchObject({ rate: 0.7, frozen: false });
  expect(health(verdicts(8, 2))).toMatchObject({ rate: 0.8, frozen: false });
  // A quiet queue has no rate and stays open, even after failures.
  expect(health(verdicts(0, MINIMUM - 1))).toMatchObject({ rate: undefined, frozen: false });
  expect(health(verdicts(0, MINIMUM)).frozen).toBe(true);
});

test('flaky warnings count per test, whichever runner retried it', () => {
  const core = { path: 'packages/core/test/a.test.ts', title: FLAKY_TITLE, message: 'group > one failed, then passed alone: fix it or list it in scripts/ci/quarantine.json' };
  const ui = { path: 'packages/ui/src/b.test.ts', title: FLAKY_TITLE, message: 'two failed, then passed on retry: fix it' };
  const other = { path: '.github', title: 'Quarantined test retried', message: 'listed (known)' };
  expect(flakyTests([ui, core, other, core, { path: 'x', title: null, message: null }])).toEqual([
    '2 packages/core/test/a.test.ts > group > one', '1 packages/ui/src/b.test.ts > two',
  ]);
  // The UI suite's reporter writes the same title and ending without importing this folder.
  expect(readFileSync(join(import.meta.dir, '../../packages/ui/flaky-reporter.ts'), 'utf8')).toContain(`title=${FLAKY_TITLE}::\${test.fullName} failed, then passed on retry:`);
});
