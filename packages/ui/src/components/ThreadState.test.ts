import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ThreadId, ThreadSummary } from '@boite/contracts';
import ThreadState from './ThreadState.svelte';
import { projectRollup, threadState } from '../lib/thread-state';
import { threadTone, workflowTone } from '../lib/status-tone';
import { workingChildren, type WorkingChildren } from '../lib/thread-rows';
import { SIDEBAR_DEFAULT } from '../lib/prefs';

type Shown = Pick<ThreadSummary, 'status' | 'unread' | 'runningSince' | 'requestSince' | 'backgroundWork' | 'lastUserMessageAt' | 'createdAt' | 'backgroundWait' | 'pullRequestWatches'> & { archived?: boolean };

const NOW = Date.UTC(2026, 8, 28, 10, 0, 0);
let running: Record<string, unknown> | null = null;
/** A project's rollup over its conversations, each with its helpers' state. */
const rollup = <T extends Parameters<typeof threadState>[0]>(threads: T[], helpers: (thread: T) => Parameters<typeof threadState>[1] = () => 0) =>
  projectRollup(threads.map(thread => threadState(thread, helpers(thread))));

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  vi.useRealTimers();
});

function draw(thread: Partial<Shown>, subagents: WorkingChildren | null = null, more: { team?: WorkingChildren | null; mark?: boolean } = {}): HTMLElement {
  const shown: Shown = { status: 'idle', unread: false, runningSince: null, backgroundWork: null, lastUserMessageAt: NOW - 120_000, createdAt: NOW - 600_000, ...thread };
  running = mount(ThreadState, { target: document.body, props: { thread: shown, now: NOW, subagents, ...more } });
  flushSync();
  return document.body.firstElementChild as HTMLElement;
}

test('a parent whose turn ended waits on its working sub-agents, their count in its tooltip', () => {
  vi.useFakeTimers({ now: NOW });
  const children = [
    { id: 'child-1', parentThreadId: 'parent', status: 'running', runningSince: NOW - 90_000 },
    { id: 'child-2', parentThreadId: 'parent', status: 'queued', runningSince: null },
    { id: 'child-3', parentThreadId: 'parent', status: 'idle', runningSince: null },
    { id: 'child-4', parentThreadId: 'parent', status: 'running', runningSince: NOW - 10_000, archived: true },
    { id: 'parent', parentThreadId: null, status: 'idle', runningSince: null }
  ] as unknown as ThreadSummary[];
  const working = workingChildren(children);
  expect([...working.keys()]).toEqual(['parent']);
  expect(working.get('parent' as ThreadId)).toEqual({ count: 2, since: NOW - 90_000, asking: 0, blocked: 0, timed: 1, startSum: NOW - 90_000 });

  const state = draw({ status: 'idle', unread: true, backgroundWork: { kinds: ['shell'], since: NOW } }, working.get('parent' as ThreadId)!);
  expect(state.dataset['state']).toBe('delegating');
  // Passive waits never spin: delegating pulses its bot icon beside the clock (with no chip passed here).
  expect(state.querySelector('.work-ring')).toBeNull();
  expect(state.querySelector('.dot')).toBeNull();
  expect(state.querySelector('.lucide-bot.pulse')).not.toBeNull();
  expect(state.querySelector('.word')).toBeNull();
  expect(state.querySelector('[data-testid="thread-elapsed"]')?.textContent).toBe('1m 30s');
  expect(state.getAttribute('role')).toBe('img');
  expect(state.getAttribute('title')).toBe('Waiting on 2 sub-agents\n1m 30s');
  // Its own turn or a question for the user still come first.
  expect(threadState({ status: 'running', unread: false }, 2)).toBe('working');
  expect(threadState({ status: 'waiting', unread: false }, 2)).toBe('waiting');
  expect(threadState({ status: 'idle', unread: false }, 0)).toBeNull();
  expect(rollup([{ status: 'idle', unread: true }, { status: 'idle', unread: false }], thread => thread.unread ? 0 : 1)).toEqual({ kind: 'delegating', count: 1 });
});

test('each status reads as one state, and a thread at rest the user saw has none', () => {
  expect(threadState({ status: 'running', unread: false })).toBe('working');
  expect(threadState({ status: 'waiting', unread: true })).toBe('waiting');
  expect(threadState({ status: 'error', unread: false })).toBe('error');
  expect(threadState({ status: 'queued', unread: false })).toBe('queued');
  expect(threadState({ status: 'idle', unread: true })).toBe('done');
  expect(threadState({ status: 'idle', unread: false })).toBeNull();
});

test('a question asked without stopping reads as needing the user, whether the turn still runs or ended', () => {
  expect(threadState({ status: 'running', unread: false, openQuestions: 1 })).toBe('waiting');
  expect(threadState({ status: 'idle', unread: false, openQuestions: 2, backgroundWork: { kinds: ['shell'], since: NOW } })).toBe('waiting');
  expect(threadState({ status: 'running', unread: false, openQuestions: 0 })).toBe('working');
  expect(rollup([{ status: 'running', unread: false }, { status: 'running', unread: false, openQuestions: 1 }])).toEqual({ kind: 'waiting', count: 1 });
});

test('a finished turn whose agent still runs something is not at rest, read or not', () => {
  const monitor = { kinds: ['monitor' as const], since: NOW };
  expect(threadState({ status: 'idle', unread: false, backgroundWork: monitor })).toBe('monitoring');
  expect(threadState({ status: 'idle', unread: true, backgroundWork: monitor })).toBe('monitoring');
  expect(threadState({ status: 'idle', unread: false, backgroundWork: { kinds: ['monitor', 'shell'], since: NOW } })).toBe('background');
  expect(threadState({ status: 'idle', unread: true, backgroundWork: { kinds: [], since: NOW } })).toBe('done');
  // A running turn says working whatever it left in the background.
  expect(threadState({ status: 'running', unread: false, backgroundWork: monitor })).toBe('working');
});

test('a parent row shows how many sub-agents it has at work, in every state, and only its children ask in the chip', () => {
  vi.useFakeTimers({ now: NOW });
  const two: WorkingChildren = { count: 2, since: NOW - 90_000, asking: 0 };
  // Idle, waiting on them: the elapsed clock and the pulsing robot chip, no spinner or redundant word.
  let state = draw({ status: 'idle' }, two, { team: two });
  let chip = state.querySelector<HTMLElement>('[data-testid="thread-subagents"]');
  expect(chip?.dataset['count']).toBe('2');
  expect(chip?.textContent?.trim()).toBe('2');
  expect(chip?.classList.contains('pulse')).toBe(true);
  expect(state.querySelector('.work-ring')).toBeNull();
  // The chip stands for the word: no "Sub-agents" beside the robot.
  expect(state.querySelector('.word')).toBeNull();
  expect(state.getAttribute('title')).toBe('Waiting on 2 sub-agents\n1m 30s\n2 sub-agents at work');
  // Its own turn running beside them still counts them, and the chip stays still while the ring turns.
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  state = draw({ status: 'running', runningSince: NOW - 5_000 }, two, { team: two });
  expect(state.dataset['state']).toBe('working');
  expect(state.querySelector('.work-ring.turning')).not.toBeNull();
  const runningChip = state.querySelector<HTMLElement>('[data-testid="thread-subagents"]');
  expect(runningChip?.getAttribute('data-count')).toBe('2');
  expect(runningChip?.classList.contains('pulse')).toBe(false);
  // The thread's own question is folded into `subagents` (rowAsks), never into the chip: it counts its children only.
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  state = draw({ status: 'idle' }, { ...two, asking: 1 }, { team: two });
  chip = state.querySelector<HTMLElement>('[data-testid="thread-subagents"]');
  expect(state.dataset['state']).toBe('waiting');
  expect(chip?.classList.contains('asking')).toBe(false);
  // A child that asks turns the chip amber; with none at work it counts the askers.
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  const asks: WorkingChildren = { count: 0, since: null, asking: 1 };
  state = draw({ status: 'idle' }, asks, { team: asks });
  chip = state.querySelector<HTMLElement>('[data-testid="thread-subagents"]');
  expect(chip?.dataset['count']).toBe('1');
  expect(chip?.classList.contains('asking')).toBe(true);
  // A list that holds the mark alone (Activity, the palette) leaves the chip out and pulses the bot icon instead.
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  state = draw({ status: 'idle' }, two, { team: two, mark: true });
  expect(state.querySelector('[data-testid="thread-subagents"]')).toBeNull();
  expect(state.querySelector('.lucide-bot.pulse')).not.toBeNull();
});

test('passive waits pulse a state-specific icon beside the clock; words stay for non-live states and paused or untimed waits', () => {
  vi.useFakeTimers({ now: NOW });
  const inspect = (thread: Partial<Shown>) => {
    const state = draw(thread);
    const out = {
      word: state.querySelector('.word')?.textContent,
      elapsed: state.querySelector('[data-testid="thread-elapsed"]')?.textContent,
      ring: state.querySelector('.work-ring') !== null,
      turning: state.querySelector('.work-ring.turning') !== null,
      pulse: state.querySelector('.pulse')?.getAttribute('class') ?? null,
    };
    unmount(running!, { outro: false });
    running = null;
    document.body.innerHTML = '';
    return out;
  };
  expect(inspect({ status: 'running', runningSince: NOW - 5_000 })).toMatchObject({ word: undefined, elapsed: '5s', turning: true, pulse: null });
  expect(inspect({ status: 'running', runningSince: null })).toMatchObject({ word: 'Working', elapsed: undefined, turning: true, pulse: null });
  expect(inspect({ status: 'queued' })).toMatchObject({ word: 'Queued', elapsed: undefined, ring: true, turning: false, pulse: null });
  expect(inspect({ backgroundWork: { kinds: ['shell', 'monitor'], since: NOW } })).toMatchObject({ word: undefined, elapsed: '0s', ring: false });
  expect(inspect({ backgroundWork: { kinds: ['shell', 'monitor'], since: NOW } }).pulse).toContain('lucide-terminal');
  expect(inspect({ backgroundWork: { kinds: ['shell', 'workflow'], since: NOW } }).pulse).toContain('bg-dot');
  expect(inspect({ backgroundWork: { kinds: ['agent'], since: NOW } }).pulse).toContain('lucide-bot');
  expect(inspect({ backgroundWork: { kinds: ['other'], since: NOW } }).pulse).toContain('bg-dot');
  const seen = { checkedAt: NOW, head: 'abc1234', base: 'def5678', checks: { total: 3, running: 0, failed: 0 }, conflicting: false, queue: { position: 2 } };
  const watch = { url: 'https://github.com/example/repo/pull/7', repository: 'example/repo', number: 7, since: NOW - 300_000, seen, paused: null };
  const mq = inspect({ requestSince: NOW - 60_000, pullRequestWatches: [watch] });
  expect(mq).toMatchObject({ word: undefined, elapsed: '1m 00s', ring: false });
  expect(mq.pulse).toContain('lucide-git-merge');
  const ci = inspect({ requestSince: NOW - 60_000, pullRequestWatches: [{ ...watch, seen: { ...seen, checks: { total: 3, running: 1, failed: 0 }, queue: undefined } }] });
  expect(ci).toMatchObject({ word: undefined, elapsed: '1m 00s', ring: false });
  expect(ci.pulse).toContain('lucide-git-pull-request');
  const paused = draw({ pullRequestWatches: [{ ...watch, paused: { reason: 'rate-limit', until: NOW + 60_000, message: 'limit' } }] });
  expect(paused.querySelector('.word')?.textContent).toBe('Watching PR');
  expect(paused.querySelector('[data-testid=thread-elapsed]')).toBeNull();
  expect(paused.querySelector('.lucide-git-pull-request')).not.toBeNull();
  expect(paused.querySelector('.pulse')).toBeNull();
  expect(paused.title).toContain('GitHub rate limit');
  unmount(running!, { outro: false });
  running = null;
  const mixed = draw({ pullRequestWatches: [
    { ...watch, paused: { reason: 'unreachable', until: NOW + 60_000, message: 'no response' } },
    { ...watch, url: 'https://github.com/example/repo/pull/34', number: 34, since: NOW - 120_000, seen: { ...seen, checks: { total: 3, running: 1, failed: 0 }, queue: undefined } },
  ] });
  expect(mixed.querySelector('.word')).toBeNull();
  expect(mixed.querySelector('.lucide-git-pull-request.pulse')).not.toBeNull();
  expect(mixed.querySelector('[data-testid=thread-elapsed]')?.textContent).toBe('2m 00s');
  expect(mixed.title).toContain('#34');
  expect(mixed.title).not.toContain('#7');
});

test('a delegated agent waiting on its own background work pulses its mark and counts time; work that never woke it reads interrupted', () => {
  vi.useFakeTimers({ now: NOW });
  const since = NOW - 12 * 60_000;
  const waiting = draw({ backgroundWork: { kinds: ['shell'], since }, backgroundWait: { state: 'waiting', for: 'test_emotes', since, until: null } });
  expect(waiting.dataset['state']).toBe('background');
  expect(waiting.querySelector('.work-ring')).toBeNull();
  expect(waiting.querySelector('.lucide-terminal.pulse')).not.toBeNull();
  expect(waiting.textContent?.trim()).toBe('12m 00s');
  expect(waiting.getAttribute('title')).toBe('In background for 12m 00s\nWaiting on test_emotes');
  // The task just ended and the wake turn has not started: still at work, not done.
  expect(threadState({ status: 'idle', unread: true, backgroundWait: { state: 'waiting', for: 'test_emotes', since, until: NOW + 30_000 } })).toBe('background');
  unmount(running!, { outro: false });
  running = null;
  const interrupted = draw({ unread: true, backgroundWait: { state: 'interrupted', for: 'test_emotes', reason: 'core-restarted', at: NOW } });
  expect(interrupted.dataset['state']).toBe('interrupted');
  expect(interrupted.textContent?.trim()).toBe('Stopped');
  expect(interrupted.getAttribute('title')).toBe('Stopped\ntest_emotes ended without reporting back: Boite or the PC restarted');
  expect(rollup([{ status: 'idle', unread: true }, { status: 'idle', unread: false, backgroundWait: { state: 'interrupted', for: 'x', reason: 'error', at: NOW } }])).toEqual({ kind: 'interrupted', count: 1 });
});

test('a parent counts a child waiting on its background work among its working sub-agents', () => {
  const child = (id: string, fields: Partial<ThreadSummary>) => ({ id: id as ThreadId, parentThreadId: 'p' as ThreadId, archived: false, status: 'idle', runningSince: null, ...fields }) as ThreadSummary;
  const working = workingChildren([
    child('a', { backgroundWait: { state: 'waiting', for: 'test_emotes', since: NOW - 60_000, until: null } }),
    child('b', { backgroundWait: { state: 'interrupted', for: 'build', reason: 'error', at: NOW } }),
    child('c', {}),
  ]);
  expect(working.get('p' as ThreadId)).toEqual({ count: 1, since: NOW - 60_000, asking: 0, blocked: 0, timed: 1, startSum: NOW - 60_000 });
});

test('a parent at work reads working, and one whose child asks reads Needs you, with no count on the row', () => {
  vi.useFakeTimers({ now: NOW });
  const child = (id: string, fields: Partial<ThreadSummary>) => ({ id: id as ThreadId, parentThreadId: 'p' as ThreadId, archived: false, status: 'running', runningSince: NOW - 30_000, ...fields }) as ThreadSummary;
  // Its own turn runs: the row counts the turn's time, the thread view lists the children.
  const working = draw({ status: 'running', runningSince: NOW - 65_000 }, { count: 2, since: NOW - 30_000, asking: 0 });
  expect(working.dataset['state']).toBe('working');
  expect(working.textContent?.trim()).toBe('1m 05s');
  expect(working.getAttribute('title')).toBe('Working for 1m 05s');
  unmount(running!, { outro: false });
  running = null;

  // A question asked without stopping, and a turn stopped on a card: both ask, busy or not; an archived child is gone.
  const asking = workingChildren([
    child('a', { openQuestions: 1 }),
    child('b', { status: 'waiting' }),
    child('c', { status: 'idle', runningSince: null, openQuestions: 1 }),
    child('d', { status: 'waiting', archived: true }),
  ]).get('p' as ThreadId)!;
  expect(asking).toEqual({ count: 2, since: NOW - 30_000, asking: 3, blocked: 1, timed: 2, startSum: 2 * (NOW - 30_000) });
  const parent = draw({ status: 'running', runningSince: NOW - 65_000 }, asking);
  expect(parent.dataset['state']).toBe('waiting');
  expect(parent.textContent).toContain('Needs you');
  expect(parent.textContent).not.toMatch(/\d/);
  // Only the parent's own failure outranks a child's question, in the row and the folded project alike.
  expect(threadState({ status: 'error', unread: false }, asking)).toBe('error');
  expect(threadState({ status: 'idle', unread: false }, { count: 0, asking: 1 })).toBe('waiting');
  expect(rollup([{ status: 'running', unread: false }, { status: 'idle', unread: false }], thread => thread.status === 'idle' ? asking : 0)).toEqual({ kind: 'waiting', count: 1 });
});

test('a monitoring thread counts from its oldest task with a pulsing radar and says what still runs in its tooltip', () => {
  vi.useFakeTimers({ now: NOW });
  const state = draw({ status: 'idle', unread: true, backgroundWork: { kinds: ['monitor', 'monitor'], since: NOW - 125_000 } });
  expect(state.dataset['state']).toBe('monitoring');
  expect(state.classList.contains('monitoring')).toBe(true);
  expect(state.querySelector('.work-ring')).toBeNull();
  expect(state.querySelector('.lucide-radar.pulse')).not.toBeNull();
  expect(state.textContent?.trim()).toBe('2m 05s');
  expect(state.getAttribute('title')).toBe('Monitoring for 2m 05s\n2 monitors still running');

  vi.advanceTimersByTime(1_000);
  flushSync();
  expect(state.textContent?.trim()).toBe('2m 06s');
  expect(state.getAttribute('title')).toBe('Monitoring for 2m 06s\n2 monitors still running');
});

test('monitoring and the turn that resumes after it keep counting from the user request', () => {
  vi.useFakeTimers({ now: NOW });
  const request = NOW - 1_800_000;
  const watching = draw({ status: 'idle', requestSince: request, backgroundWork: { kinds: ['monitor'], since: NOW - 60_000 } });
  expect(watching.getAttribute('aria-label')).toMatch(/^Monitoring/);
  expect(watching.getAttribute('title')).toBe('Monitoring for 30m 00s\n1 monitor still running');
  unmount(running!, { outro: false });
  running = null;
  const resumed = draw({ status: 'running', runningSince: NOW - 5_000, requestSince: request });
  expect(resumed.getAttribute('title')).toBe('Working for 30m 00s');
  unmount(running!, { outro: false });
  running = null;
  // A request start later than the running turn's, from a clock skew, falls back to the turn's.
  const skewed = draw({ status: 'running', runningSince: NOW - 5_000, requestSince: NOW - 1_000 });
  expect(skewed.getAttribute('title')).toBe('Working for 5s');
  unmount(running!, { outro: false });
  running = null;
  // A shell left running may predate the request: it keeps its own start.
  const shell = draw({ status: 'idle', requestSince: request, backgroundWork: { kinds: ['shell'], since: NOW - 5_000 } });
  expect(shell.getAttribute('title')).toBe('In background for 5s\n1 shell still running');
});

test('a shell left running reads as background work, pulsing a terminal icon rather than spinning', () => {
  vi.useFakeTimers({ now: NOW });
  const state = draw({ status: 'idle', backgroundWork: { kinds: ['shell', 'monitor'], since: NOW - 5_000 } });
  expect(state.dataset['state']).toBe('background');
  expect(state.querySelector('.work-ring')).toBeNull();
  expect(state.querySelector('.lucide-terminal.pulse')).not.toBeNull();
  expect(state.getAttribute('title')).toBe('In background for 5s\n1 shell, 1 monitor still running');
});

test('a working row holds a still ring, the open thread the one spinner, and counts from its turn start, second by second', () => {
  vi.useFakeTimers({ now: NOW });
  const state = draw({ status: 'running', runningSince: NOW - 65_000 });
  expect(state.dataset['state']).toBe('working');
  // A list holds many rows at work: none of their marks moves.
  expect(state.querySelector('.work-ring')).not.toBeNull();
  expect(state.querySelector('svg, .spinner, .pulse')).toBeNull();
  // The row says how long the turn has run, second by second: the clock is its word.
  expect(state.textContent?.trim()).toBe('1m 05s');
  expect(state.getAttribute('title')).toBe('Working for 1m 05s');

  vi.advanceTimersByTime(2_000);
  flushSync();
  expect(state.textContent?.trim()).toBe('1m 07s');
  expect(state.getAttribute('title')).toBe('Working for 1m 07s');
});

test('every state that matters says its word beside a mark of its own shape: the amber dot, the failure\'s "!" disc, the ring; news says Done without a mark', () => {
  vi.useFakeTimers({ now: NOW });
  for (const [thread, kind, word, mark] of [
    [{ status: 'waiting' }, 'waiting', 'Needs you', '.dot'],
    [{ status: 'error' }, 'error', 'Failed', '.fail'],
    [{ status: 'running', runningSince: NOW - 65_000 }, 'working', '1m 05s', '.work-ring'],
    [{ status: 'queued' }, 'queued', 'Queued', '.work-ring'],
    [{ status: 'idle', unread: true }, 'done', 'Done', null]
  ] as const) {
    const state = draw(thread);
    expect(state.dataset['state']).toBe(kind);
    expect(state.querySelector('svg, .spinner')).toBeNull();
    if (mark) expect(state.querySelectorAll('.dot, .fail, .work-ring')).toHaveLength(1);
    if (mark) expect(state.querySelector(mark)).not.toBeNull();
    else expect(state.querySelector('.dot, .work-ring')).toBeNull();
    expect(state.textContent?.trim()).toMatch(new RegExp(`^${word}$`));
    unmount(running!, { outro: false });
    running = null;
  }
});

test('a mark column (Activity, the palette) draws every state as its mark alone, the words kept in their name', () => {
  for (const [thread, kind, mark, name] of [
    [{ status: 'waiting' }, 'waiting', '.dot', /^Needs you$/],
    [{ status: 'error' }, 'error', '.fail', /^Failed$/],
    [{ status: 'running', runningSince: NOW - 65_000 }, 'working', '.work-ring', /^Working for /],
  ] as const) {
    running = mount(ThreadState, { target: document.body, props: { thread: { unread: false, runningSince: null, backgroundWork: null, lastUserMessageAt: NOW, createdAt: NOW, ...thread }, now: NOW, mark: true } });
    flushSync();
    const state = document.body.firstElementChild as HTMLElement;
    expect(state.dataset['state']).toBe(kind);
    expect(state.textContent?.trim()).toBe('');
    expect(state.getAttribute('role')).toBe('img');
    expect(state.getAttribute('aria-label')).toMatch(name);
    expect(state.querySelector(mark)).not.toBeNull();
    unmount(running!, { outro: false });
    running = null;
  }
});

/** The list's thresholds (ThreadState.svelte's style): the row text width under which each language drops the word. */
function wordThresholds(): { en: number; fr: number } {
  const css = readFileSync(resolve('src/components/ThreadState.svelte'), 'utf8');
  const en = css.match(/@container thread-row \(max-width: ([\d.]+)px\)\s*\{\s*\.fit[^{]*\.word[^{]*\{\s*display: none/);
  const fr = css.match(/@container thread-row \(max-width: ([\d.]+)px\)\s*\{\s*:global\(html:lang\(fr\)\) \.fit[^{]*\.word[^{]*\{\s*display: none/);
  return { en: Number(en?.[1]), fr: Number(fr?.[1]) };
}
/** What a list row's text loses to the list's edges: the scroll's 6 px, the card's 4 px and the row's 9 px of padding and border, each side (measured in the showcase). */
const LIST_EDGES = 38;

test('the desktop list keeps every row\'s word at its default width in every view, a thread open included, in both languages', () => {
  // The list keeps the user's width whatever the main column shows (RailFrame.svelte), so the default decides.
  const { en, fr } = wordThresholds();
  expect(en).toBeGreaterThan(0);
  expect(fr).toBeGreaterThanOrEqual(en);
  expect(SIDEBAR_DEFAULT - LIST_EDGES).toBeGreaterThan(fr);
});

test('a desktop list row below its threshold keeps the mark and its clock, the word in its accessible name', () => {
  vi.useFakeTimers({ now: NOW });
  // The word goes only where the title would keep under about 12 characters a line: 198 px of row text in English, 218 in French, a 236 or 256 px list.
  const { en, fr } = wordThresholds();
  expect(en).toBeCloseTo(198, 0);
  expect(fr).toBeCloseTo(218, 0);
  for (const [thread, name, word] of [
    [{ status: 'waiting' }, /^Needs you$/, 'Needs you'],
    [{ status: 'error' }, /^Failed$/, 'Failed'],
    [{ status: 'queued' }, /^Queued$/, 'Queued'],
  ] as const) {
    running = mount(ThreadState, { target: document.body, props: { thread: { unread: false, runningSince: null, backgroundWork: null, lastUserMessageAt: NOW, createdAt: NOW, ...thread }, now: NOW, fit: true } });
    flushSync();
    const state = document.body.firstElementChild as HTMLElement;
    expect(state.classList.contains('fit')).toBe(true);
    expect(state.getAttribute('role')).toBe('img');
    expect(state.getAttribute('aria-label')).toMatch(name);
    // The word the rule hides is drawn, never read twice: the name already holds it.
    const shown = state.querySelector('.word');
    expect(shown?.textContent).toBe(word);
    expect(shown?.getAttribute('aria-hidden')).toBe('true');
    unmount(running!, { outro: false });
    running = null;
  }
  // Timed passive waits keep their pulsing icon and clock without a word, so they never lose information at narrow widths.
  running = mount(ThreadState, { target: document.body, props: { thread: { status: 'idle', unread: false, runningSince: null, backgroundWork: { kinds: ['shell'], since: NOW - 65_000 }, lastUserMessageAt: NOW, createdAt: NOW }, now: NOW, fit: true } });
  flushSync();
  const bg = document.body.firstElementChild as HTMLElement;
  expect(bg.querySelector('.word')).toBeNull();
  expect(bg.querySelector('.lucide-terminal.pulse')).not.toBeNull();
  expect(bg.querySelector('[data-testid="thread-elapsed"]')?.textContent).toBe('1m 05s');
  unmount(running!, { outro: false });
  running = null;
});

test('an archived thread carries no live state, a turn still running included', () => {
  const state = draw({ status: 'running', runningSince: NOW - 65_000, archived: true } as Partial<Shown>);
  expect(state.dataset['testid']).toBeUndefined();
  expect(state.querySelector('.work-ring')).toBeNull();
  expect(state.textContent?.trim()).toMatch(/\d/);
});

test('a thread at rest shows when it was last used', () => {
  const when = draw({});
  expect(when.dataset['testid']).toBeUndefined();
  expect(when.classList.contains('when')).toBe(true);
  expect(when.textContent?.trim().length).toBeGreaterThan(0);
});

test('a folded project names its most urgent state and how many threads share it', () => {
  const idle = { status: 'idle' as const, unread: false };
  expect(rollup([idle, idle])).toBeNull();
  expect(rollup([{ status: 'idle', unread: true }, idle])).toEqual({ kind: 'done', count: 1 });
  expect(rollup([{ status: 'running', unread: false }, { status: 'running', unread: false }, { status: 'idle', unread: true }])).toEqual({ kind: 'working', count: 2 });
  expect(rollup([{ status: 'running', unread: false }, { status: 'error', unread: false }])).toEqual({ kind: 'error', count: 1 });
  expect(rollup([{ status: 'error', unread: false }, { status: 'waiting', unread: false }])).toEqual({ kind: 'waiting', count: 1 });
  expect(rollup([{ status: 'idle', unread: true, backgroundWork: { kinds: ['monitor'], since: NOW } }, { status: 'idle', unread: true }])).toEqual({ kind: 'monitoring', count: 1 });
  // Threads waiting for a slot are work to come: they show, after work under way and before news.
  expect(rollup([{ status: 'queued', unread: false }, { status: 'queued', unread: false }])).toEqual({ kind: 'queued', count: 2 });
  expect(rollup([{ status: 'queued', unread: false }, { status: 'idle', unread: true }])).toEqual({ kind: 'queued', count: 1 });
});

test('threads, workflow runs and steps share one status mark vocabulary', () => {
  expect(threadTone('idle', true).tone).toBe('unread');
  expect(threadTone('running', true).tone).toBe('running');
  // A failed run or step draws a thread's error; a step not started yet, an idle ring.
  expect(workflowTone('failed', true).tone).toBe('error');
  expect(workflowTone('waiting').tone).toBe('idle');
  expect(workflowTone('skipped').tone).toBe('skipped');
});

test('a thread at rest watching pull requests pulses a PR or merge-queue icon with its elapsed time until the pull request merges or closes', () => {
  vi.useFakeTimers({ now: NOW });
  const watch = { url: 'https://github.com/example/repo/pull/7', repository: 'example/repo', number: 7, since: NOW - 300_000, seen: null, paused: null };
  const shown = { status: 'idle' as const, unread: true, runningSince: null, backgroundWork: null, lastUserMessageAt: NOW - 120_000, createdAt: NOW - 600_000 };
  running = mount(ThreadState, { target: document.body, props: { thread: { ...shown, requestSince: NOW - 600_000, pullRequestWatches: [watch, { ...watch, number: 9 }] }, now: NOW } });
  flushSync();
  const state = document.body.firstElementChild as HTMLElement;
  expect(state.dataset['state']).toBe('watching');
  // The row counts from the request with a pulsing PR icon (no spinner); the numbers stay in the tooltip, the card's own line links the PR.
  expect(state.querySelector('.work-ring')).toBeNull();
  expect(state.querySelector('.lucide-git-pull-request.pulse')).not.toBeNull();
  expect(state.textContent?.trim()).toBe('10m 00s');
  expect(state.getAttribute('title')).toBe('Watching 2 PRs\n#7, #9\n10m 00s');
  // Its own turn still comes first; a finished watch leaves the thread done.
  expect(threadState({ status: 'running', unread: false, pullRequestWatches: [watch] })).toBe('working');
  expect(threadState({ status: 'idle', unread: true, pullRequestWatches: [] })).toBe('done');
  // Checks still running: watching. All settled: the pull request still waits on a review or its merge, so the agent still waits on it.
  const seen = { checkedAt: NOW, head: 'abc1234', base: 'main', conflicting: false };
  expect(threadState({ status: 'idle', unread: true, pullRequestWatches: [{ ...watch, seen: { ...seen, checks: { total: 20, running: 3, failed: 0 } } }] })).toBe('watching');
  const settled = { ...watch, seen: { ...seen, checks: { total: 20, running: 0, failed: 0 } } };
  expect(threadState({ status: 'idle', unread: true, pullRequestWatches: [settled] })).toBe('watching');
  expect(threadState({ status: 'idle', unread: false, pullRequestWatches: [settled] })).toBe('watching');
  // Never Done while it is open: the same pulsing PR mark, counting from the watch.
  unmount(running, { outro: false });
  const open = draw({ unread: true, pullRequestWatches: [settled] });
  expect([open.dataset['state'], open.textContent?.trim()]).toEqual(['watching', '5m 00s']);
  expect(open.querySelector('.lucide-git-pull-request.pulse')).not.toBeNull();
  expect(open.getAttribute('title')).toBe('Watching PR\n#7\n5m 00s');
  unmount(running!, { outro: false });
  running = null;
  // In the merge queue its checks run on the merge group: still watching with a pulsing merge icon until it merges or leaves the queue.
  const queued = { ...watch, seen: { ...settled.seen, queue: { position: 2 } } };
  expect(threadState({ status: 'idle', unread: false, pullRequestWatches: [queued] })).toBe('watching');
  expect(threadState({ status: 'idle', unread: false, pullRequestWatches: [{ ...queued, seen: { ...queued.seen, queue: null } }] })).toBe('watching');
  // Its watch ends on merge or close: only then is it done.
  expect(threadState({ status: 'idle', unread: true, pullRequestWatches: [] })).toBe('done');
  running = mount(ThreadState, { target: document.body, props: { thread: { ...shown, requestSince: NOW - 600_000, pullRequestWatches: [queued] }, now: NOW } });
  flushSync();
  const mqState = document.body.firstElementChild as HTMLElement;
  expect(mqState.querySelector('.work-ring')).toBeNull();
  expect(mqState.querySelector('.lucide-git-merge.pulse')).not.toBeNull();
  expect(mqState.textContent?.trim()).toBe('10m 00s');
  expect(mqState.getAttribute('title')).toBe('Watching PR\n#7 (Merge queue, position 2)\n10m 00s');
  expect(rollup([{ status: 'idle', unread: true }, { status: 'idle', unread: false, pullRequestWatches: [watch] }])).toEqual({ kind: 'watching', count: 1 });
});


test('a row at work turns its ring, so the list shows which agents are busy; a queued turn and an unreached machine stay still', () => {
  vi.useFakeTimers({ now: NOW });
  expect(draw({ status: 'running', runningSince: NOW - 5_000 }).querySelector('.work-ring.turning')).not.toBeNull();
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  const queued = draw({ status: 'queued' });
  expect(queued.querySelector('.work-ring')).not.toBeNull();
  expect(queued.querySelector('.turning')).toBeNull();
  unmount(running!, { outro: false });
  document.body.innerHTML = '';
  running = mount(ThreadState, { target: document.body, props: { thread: { status: 'running', unread: false, runningSince: NOW - 5_000, backgroundWork: null, lastUserMessageAt: NOW, createdAt: NOW } as Shown, now: NOW, away: true } });
  flushSync();
  expect(document.querySelector('.turning')).toBeNull();
});
