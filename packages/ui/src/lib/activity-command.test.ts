import { expect } from 'vitest';
import { test } from '../test/fake-client';
import { strings } from './strings';
import { composerActivity as activityCommand, isComposerActivity as isActivityCommand } from '@boite/contracts';

test('goal and loop commands preserve text and parse duration units', () => {
  expect(activityCommand('/goal Ship the fix\nand verify it')).toEqual({ goal: { objective: 'Ship the fix\nand verify it' } });
  expect(activityCommand('/loop 2h Check the build')).toEqual({ loop: { prompt: 'Check the build', intervalMs: 7_200_000 } });
  expect(activityCommand('/loop 2 Check the build')).toEqual({ loop: { prompt: 'Check the build', intervalMs: 0, maxIterations: 2 } });
  // How a loop's turns record their cadence (core `activity-prompt.ts`), so /undo puts back a command that runs.
  expect(activityCommand('/loop 2x Check the build')).toEqual({ loop: { prompt: 'Check the build', intervalMs: 0, maxIterations: 2 } });
  expect(activityCommand('/loop 1.5s Check the build')).toEqual({ loop: { prompt: 'Check the build', intervalMs: 1500 } });
  expect(activityCommand('/loop teste une loop de 2 itération ou tu dis le mot pong')).toEqual({ loop: { prompt: 'teste une loop de 2 itération ou tu dis le mot pong', intervalMs: 0, maxIterations: 2 } });
  expect(activityCommand('/goalkeeper test')).toBeNull();
  expect(activityCommand('ordinary message')).toBeNull();
});

test('empty commands and invalid loop intervals are refused before sending', () => {
  for (const text of ['/goal', '/loop', '/loop Check the build', '/loop 0s test', '/loop 25h test', '/loop 2d test', '/loop 5m', '/loop 0 pong', '/loop 1001 pong']) {
    expect(() => activityCommand(text)).toThrow();
  }
});

test('/goal-reviewed starts a reviewed goal, and its old name /goal2 still does', () => {
  expect(activityCommand('/goal-reviewed Ship the fix')).toEqual({ goal: { objective: 'Ship the fix', review: true } });
  expect(isActivityCommand('/goal-reviewed Ship the fix')).toBe(true);
  expect(() => activityCommand('/goal-reviewed')).toThrow('/goal-reviewed: expected an objective or loop cadence and prompt');
  expect(activityCommand('/goal-reviewedx Ship the fix')).toBeNull();
});

test('/goal2 is a reviewed goal with no experiment on', () => {
  expect(activityCommand('/goal2 Ship the fix')).toEqual({ goal: { objective: 'Ship the fix', review: true } });
  expect(isActivityCommand('/goal2 Ship the fix')).toBe(true);
  expect(() => activityCommand('/goal2')).toThrow('/goal2: expected an objective or loop cadence and prompt');
  expect(activityCommand('/goal Ship the fix')).toEqual({ goal: { objective: 'Ship the fix' } });
});

// A /loop with no count left a red card over the thread until it was closed by hand.
test('a /loop typed without a count is a hint that clears itself, not a lasting error', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  await store.open('t-trace');
  expect(await store.send('/loop keep going', 't-trace', [], [])).toBe(false);
  expect(store.error).toBe(strings.activity.loopUsage);
  expect(store.errorSeverity).toBe('minor');
});
