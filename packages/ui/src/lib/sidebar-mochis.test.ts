import { expect, test } from 'vitest';
import type { AgentWatch } from '@boite/contracts';
import { strings } from './strings';
import { asksCount, atRest, deskInHand, mochiGroup, mochiLine, moveInGroup, orderMochis, restingLabel, RESTING_SHOWN } from './sidebar-mochis';

test('the cards that need you come first, then the ones at work, then the rest, each group in the order it was given', () => {
  const entries = [
    { id: 'team', state: 'idle' as const },
    { id: 'nova', state: 'working' as const },
    { id: 'firebat', state: 'waiting' as const },
    { id: 'sleepy', state: 'paused' as const },
    { id: 'broken', state: 'failed' as const },
    { id: 'quiet', state: 'idle' as const },
    { id: 'next', state: 'queued' as const },
  ];
  const { shown, folded } = orderMochis(entries, entry => entry.state);
  expect(shown.map(entry => entry.id)).toEqual(['firebat', 'broken', 'nova', 'next', 'team', 'sleepy', 'quiet']);
  expect(folded).toEqual([]);
  expect(['waiting', 'failed', 'working', 'queued', 'idle', 'paused'].map(state => mochiGroup(state as never))).toEqual(['asks', 'asks', 'working', 'working', 'other', 'other']);
  expect(atRest('idle') && atRest('paused') && !atRest('working') && !atRest('failed')).toBe(true);
  // The category's count, shown even folded: the cards that ask something of you.
  expect(asksCount(entries.map(entry => entry.state))).toBe(2);
});

test('past four cards at rest the others fold under "N more at rest", unless a card has threads or is the one open', () => {
  const rest = (id: string, keep = false) => ({ id, state: 'idle' as const, keep });
  const entries = [rest('a'), rest('b'), { id: 'busy', state: 'working' as const, keep: false }, rest('c'), rest('d', true), rest('e'), rest('f'), rest('g'), rest('h', true)];
  const { shown, folded } = orderMochis(entries, entry => entry.state, entry => !entry.keep);
  expect(RESTING_SHOWN).toBe(4);
  // `d` and `h` hold threads (or are open): they never fold and count for nothing; `a` to `e` fill the four places.
  expect(shown.map(entry => entry.id)).toEqual(['busy', 'a', 'b', 'c', 'd', 'e', 'h']);
  expect(folded.map(entry => entry.id)).toEqual(['f', 'g']);
  expect(restingLabel(folded.length)).toBe('2 more at rest');
});

test("the line under a card's name says the step and its start, what it asks, why it failed, that it queues, or how it rests", () => {
  expect(mochiLine('working', { step: 'Runs bun test', since: 1000 })).toEqual({ tone: 'working', text: 'Runs bun test', since: 1000 });
  expect(mochiLine('working', {})).toEqual({ tone: 'working', text: strings.agents.state.working, since: null });
  expect(mochiLine('waiting', { asking: 'Restart the build?' })).toEqual({ tone: 'waiting', text: 'Restart the build?', since: null });
  expect(mochiLine('waiting', {}).text).toBe(strings.agents.state.waiting);
  expect(mochiLine('failed', { problem: 'Account removed' })).toEqual({ tone: 'failed', text: 'Account removed', since: null });
  expect(mochiLine('queued', {})).toEqual({ tone: 'queued', text: strings.agents.state.queued, since: null });
  // At rest the card still says something: its next wake, else Idle; paused says so over any wake.
  expect(mochiLine('idle', { step: 'ignored', wake: 'Next: Morning brief, 09:00' })).toEqual({ tone: 'rest', text: 'Next: Morning brief, 09:00', since: null });
  expect(mochiLine('idle', {}).text).toBe(strings.agents.state.idle);
  expect(mochiLine('paused', { wake: 'Next: Morning brief, 09:00' }).text).toBe(strings.agents.state.paused);
});

test("a card lists the desk threads its mochi started, was handed or follows while it still handles them, first launched first", () => {
  const watch = (threadId: string, origin: AgentWatch['origin'], state: AgentWatch['state'], createdAt: number, extra: Partial<AgentWatch> = {}): AgentWatch => ({
    agentId: 'nova', threadId, title: threadId, projectId: 'p', origin, since: createdAt, createdAt, state, stalledSince: null, lastActivityAt: createdAt, pullRequest: null, question: null, ...extra,
  });
  const watches = [
    watch('later', 'followed', 'idle', 30),
    watch('started', 'started', 'working', 10),
    watch('handed', 'entrusted', 'needs-you', 20),
    watch('touched', 'touched', 'working', 5),
    watch('finished', 'started', 'done', 1),
    watch('merged', 'started', 'idle', 2, { pullRequest: { number: 4, url: 'https://x.test/4', state: 'merged', checks: null } as AgentWatch['pullRequest'] }),
    watch('archived', 'entrusted', 'archived', 3),
    { ...watch('other', 'started', 'working', 4), agentId: 'iris' },
  ];
  expect(deskInHand(watches, 'nova').map(row => row.threadId)).toEqual(['started', 'handed', 'later']);
});

test('the keyboard moves a mochi past its visible neighbour, never past one drawn in another group', () => {
  // Asks: nova, broken. At rest: team, sleepy, quiet. The saved order interleaves them.
  const order = ['team', 'nova', 'sleepy', 'broken', 'quiet'];
  const resting = ['team', 'sleepy', 'quiet'];
  expect(moveInGroup(order, resting, 'quiet', 'back')).toEqual(['team', 'nova', 'quiet', 'sleepy', 'broken']);
  expect(moveInGroup(order, resting, 'team', 'ahead')).toEqual(['nova', 'sleepy', 'team', 'broken', 'quiet']);
  expect(moveInGroup(order, resting, 'quiet', 'first')).toEqual(['quiet', 'team', 'nova', 'sleepy', 'broken']);
  expect(moveInGroup(order, ['nova', 'broken'], 'nova', 'last')).toEqual(['team', 'sleepy', 'broken', 'nova', 'quiet']);
  expect(moveInGroup(order, resting, 'team', 'back')).toBeNull();
  expect(moveInGroup(order, resting, 'nova', 'ahead')).toBeNull();
});
