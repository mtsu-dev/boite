import { expect, test } from 'vitest';
import { strings } from './strings';
import { atRest, mochiLine, moveInGroup, restingLabel, splitMochis } from './sidebar-mochis';

test('a mochi that works, queues, waits on you or failed keeps a row; one idle or paused folds into a face, each in its order', () => {
  const entries = [
    { id: 'team', state: 'idle' as const },
    { id: 'nova', state: 'working' as const },
    { id: 'firebat', state: 'waiting' as const },
    { id: 'sleepy', state: 'paused' as const },
    { id: 'broken', state: 'failed' as const },
    { id: 'quiet', state: 'idle' as const },
    { id: 'next', state: 'queued' as const },
  ];
  const { rows, resting } = splitMochis(entries, entry => entry.state);
  expect(rows.map(entry => entry.id)).toEqual(['nova', 'firebat', 'broken', 'next']);
  expect(resting.map(entry => entry.id)).toEqual(['team', 'sleepy', 'quiet']);
  expect(atRest('idle') && atRest('paused') && !atRest('working')).toBe(true);
});

test("the live line says the step and its start, what the mochi asks, why it failed or that it queues", () => {
  expect(mochiLine('working', { step: 'Runs bun test', since: 1000 })).toEqual({ tone: 'working', text: 'Runs bun test', since: 1000 });
  expect(mochiLine('working', {})).toEqual({ tone: 'working', text: strings.agents.state.working, since: null });
  expect(mochiLine('waiting', { asking: 'Restart the build?' })).toEqual({ tone: 'waiting', text: 'Restart the build?', since: null });
  expect(mochiLine('waiting', {})?.text).toBe(strings.agents.state.waiting);
  expect(mochiLine('failed', { problem: 'Account removed' })).toEqual({ tone: 'failed', text: 'Account removed', since: null });
  expect(mochiLine('queued', {})).toEqual({ tone: 'queued', text: strings.agents.state.queued, since: null });
  expect(mochiLine('idle', { step: 'ignored' })).toBeNull();
  expect(restingLabel(3)).toBe('3 at rest');
});

test('the keyboard moves a mochi past its visible neighbour, never past one drawn in the other group', () => {
  // Rows: nova, broken. Faces: team, sleepy, quiet. The saved order interleaves them.
  const order = ['team', 'nova', 'sleepy', 'broken', 'quiet'];
  const faces = ['team', 'sleepy', 'quiet'];
  expect(moveInGroup(order, faces, 'quiet', 'back')).toEqual(['team', 'nova', 'quiet', 'sleepy', 'broken']);
  expect(moveInGroup(order, faces, 'team', 'ahead')).toEqual(['nova', 'sleepy', 'team', 'broken', 'quiet']);
  expect(moveInGroup(order, faces, 'quiet', 'first')).toEqual(['quiet', 'team', 'nova', 'sleepy', 'broken']);
  expect(moveInGroup(order, ['nova', 'broken'], 'nova', 'last')).toEqual(['team', 'sleepy', 'broken', 'nova', 'quiet']);
  expect(moveInGroup(order, faces, 'team', 'back')).toBeNull();
  expect(moveInGroup(order, faces, 'nova', 'ahead')).toBeNull();
});