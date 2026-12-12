import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Thread, ThreadActivity } from '@boite/contracts';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { Store } from '../lib/store.svelte';
import { undo, UNDO_MS } from '../lib/undo.svelte';
import ThreadActivityView from './ThreadActivity.svelte';

let view: ReturnType<typeof mount> | undefined;
afterEach(() => {
  if (view) unmount(view, { outro: false });
  view = undefined;
  vi.restoreAllMocks();
  document.body.innerHTML = '';
});
function render(activity: ThreadActivity | null) {
  const store = new Store();
  store.connection = 'ready';
  store.openThread = { id: 'thread', activity } as Thread;
  view = mount(ThreadActivityView, { target: document.body, props: { store } });
  flushSync();
  return store;
}
const tasks = () => [
  { id: 'one', text: 'Inspect the parser', status: 'completed' as const },
  { id: 'two', text: 'Check the result', status: 'in_progress' as const }
];
function toggle() { return document.querySelector<HTMLButtonElement>('[data-testid=activity-tasks-toggle]')!; }

test('hover keeps tasks collapsed and only explicit disclosure opens them', () => {
  render({ goal: null, loop: null, tasks: tasks() });
  document.querySelector('section')!.dispatchEvent(new Event('pointerenter'));
  flushSync();
  expect(toggle().getAttribute('aria-expanded')).toBe('false');
  expect(document.querySelector('progress')!.value).toBe(1);
  expect(toggle().textContent).toContain('Check the result');
  toggle().click();
  flushSync();
  expect(toggle().getAttribute('aria-expanded')).toBe('true');
  toggle().dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  flushSync();
  expect(toggle().getAttribute('aria-expanded')).toBe('false');
});

test('completed goal is shown once, then dismissed tasks return when the agent adds work', () => {
  const store = render({ goal: { objective: 'Fix the parser', status: 'complete', iterations: 2, error: null }, loop: null, tasks: tasks().map(task => ({ ...task, status: 'completed' })) });
  expect(document.body.textContent!.match(/Fix the parser/g)).toHaveLength(1);
  expect(document.querySelector('[aria-label=Resume]')).toBeNull();
  flushSync(() => { store.openThread!.activity!.goal!.dismissed = true; store.openThread!.activity!.tasksDismissed = true; });
  expect(document.querySelector('section')!.classList.contains('hidden')).toBe(true);
  flushSync(() => { store.openThread!.activity!.tasksDismissed = false; store.openThread!.activity!.tasks = tasks(); });
  expect(document.querySelector('section')!.classList.contains('hidden')).toBe(false);
  expect(toggle().textContent).toContain('Check the result');
});

test('loop presents iteration progress and recent results without repeating its prompt or inventing a cadence', () => {
  render({ goal: null, tasks: [], loop: { prompt: 'Say pong', intervalMs: 0, maxIterations: 2, status: 'complete', iterations: 2, nextRunAt: null, error: null, history: [
    { iteration: 1, turnId: 'a', status: 'done', summary: 'First pong', startedAt: 1, finishedAt: 2 },
    { iteration: 2, turnId: 'b', status: 'done', summary: 'Second pong', startedAt: 3, finishedAt: 4 }
  ] } });
  expect(document.body.textContent).toContain('Iteration 2 of 2');
  expect(document.body.textContent).not.toContain('Say pong');
  expect(document.body.textContent).not.toContain('Every');
  toggle().click();
  flushSync();
  const entries = [...document.querySelectorAll('.history li')].map(el => el.textContent);
  expect(entries[0]).toContain('Second pong');
  expect(entries[1]).toContain('First pong');
});

test('pause targets the owning store and disabled control prevents duplicate requests', async () => {
  const store = render({ goal: { objective: 'Fix parser', status: 'active', iterations: 1, error: null }, loop: null, tasks: [] });
  const call = vi.fn().mockResolvedValue({ ...store.openThread!.activity, goal: { ...store.openThread!.activity!.goal, status: 'paused' } });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  const pause = document.querySelector<HTMLButtonElement>('[aria-label=Pause]')!;
  pause.focus();
  pause.click();
  flushSync();
  expect(pause.disabled).toBe(true);
  pause.click();
  expect(call).toHaveBeenCalledTimes(1);
  await Promise.resolve();
  flushSync();
  expect(call).toHaveBeenCalledWith('threads.activity.control', { threadId: 'thread', kind: 'goal', action: 'pause' });
  await vi.waitFor(() => expect(document.querySelector('[aria-label=Resume]')).not.toBeNull());
  // A new button, never the Pause one retitled: a tooltip shown on it would go on saying Pause.
  expect(document.querySelector('[aria-label=Resume]')).not.toBe(pause);
  expect(pause.isConnected).toBe(false);
  // The keyboard stays on the control it pressed.
  expect(document.activeElement).toBe(document.querySelector('[aria-label=Resume]'));
});

test('while a loop turn runs, the bar holds the one Stop: the loop pauses and the turn stops', async () => {
  const loop = { prompt: 'hello', intervalMs: 0, maxIterations: 10, status: 'active' as const, iterations: 6, nextRunAt: null, error: null, history: [] };
  const store = new Store();
  store.connection = 'ready';
  vi.spyOn(store, 'busy', 'get').mockReturnValue(true);
  store.openThread = { id: 'thread', activity: { goal: null, tasks: [], loop } } as unknown as Thread;
  view = mount(ThreadActivityView, { target: document.body, props: { store } });
  flushSync();
  const call = vi.fn().mockResolvedValue({ goal: null, tasks: [], loop: { ...loop, status: 'paused' } });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined);
  const button = document.querySelector<HTMLButtonElement>('[data-testid=activity-loop-pause]')!;
  expect(button.getAttribute('aria-label')).toBe('Stop the turn and pause the loop');
  button.click();
  await vi.waitFor(() => expect(stop).toHaveBeenCalledTimes(1));
  expect(call).toHaveBeenCalledWith('threads.activity.control', { threadId: 'thread', kind: 'loop', action: 'pause' });
});

test('the X on a loop whose turn runs stops that turn as it takes the loop off the bar', async () => {
  const loop = { prompt: 'tick', intervalMs: 5000, maxIterations: null, status: 'active' as const, iterations: 8, nextRunAt: null, error: null, history: [] };
  const store = new Store();
  store.connection = 'ready';
  vi.spyOn(store, 'busy', 'get').mockReturnValue(true);
  store.openThread = { id: 'thread', activity: { goal: null, tasks: [], loop } } as unknown as Thread;
  view = mount(ThreadActivityView, { target: document.body, props: { store } });
  flushSync();
  const call = vi.fn().mockResolvedValue({ goal: null, tasks: [], loop: { ...loop, status: 'paused' } });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  const stop = vi.spyOn(store, 'stop').mockResolvedValue(undefined);
  onTestFinished(() => undo.dismiss());
  document.querySelector<HTMLButtonElement>('[data-testid=activity-loop] [aria-label=Remove]')!.click();
  await vi.waitFor(() => expect(stop).toHaveBeenCalledTimes(1));
  expect(call).toHaveBeenCalledWith('threads.activity.control', { threadId: 'thread', kind: 'loop', action: 'pause' });
  await vi.waitFor(() => expect(document.querySelector('[data-testid=activity-loop]')).toBeNull());
});

test('a blocked goal asks for an answer and its reply button focuses the composer', () => {
  const box = document.createElement('textarea');
  box.dataset.testid = 'composer-input';
  render({ goal: { objective: 'Migrate', status: 'paused', iterations: 1, error: 'The agent reported a blocker. Reply to resume.', blocked: true }, loop: null, tasks: [] });
  document.body.append(box);
  const row = document.querySelector('[data-testid=activity-goal]')!;
  expect(row.getAttribute('data-blocked')).toBe('true');
    expect(document.querySelector('.error')).toBeNull();
  const hint = document.querySelector('[data-testid=activity-goal-blocked]')!;
  expect(hint.textContent).toContain('Waiting for your answer');
  expect(hint.textContent).toContain('Your next message resumes the goal');
  hint.querySelector('button')!.click();
  expect(document.activeElement).toBe(box);
});

test('a reviewed goal shows one dot per verdict, the running review, and opens a reviewer conversation', () => {
  const store = render({ tasks: [], loop: null, goal: { objective: 'Fix the parser', status: 'active', iterations: 2, error: null, review: {
    phase: 'reviewing', maxRounds: 5, reviewerThreadId: 'reviewer-2', claimTurnId: 'turn-2', delivered: 1,
    verdicts: [{ round: 1, verdict: 'fail', summary: '- The parser test fails', threadId: 'reviewer-1', finishedAt: 1 }]
  } } });
  const open = vi.spyOn(store, 'open').mockResolvedValue(undefined as never);
  const goal = document.querySelector('[data-testid=activity-goal]')!;
  expect(goal.textContent).toContain('Reviewed goal');
  expect(goal.textContent).toContain('Reviewing');
  const dots = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=activity-goal-reviews] .verdict')];
  expect(dots.map(dot => dot.dataset.verdict)).toEqual(['fail', 'running']);
  expect(dots[0]!.title).toBe('Review 1: Fail');
  expect(document.querySelector('[data-testid=activity-goal-reviews]')!.textContent).toContain('Review 2 in progress');
  dots[0]!.click();
  dots[1]!.click();
  expect(open.mock.calls.map(call => call[0])).toEqual(['reviewer-1', 'reviewer-2']);
  toggle().click();
  flushSync();
  expect(toggle().textContent).toContain('Reviews');
  expect(document.querySelector('[data-testid=activity-reviews]')!.textContent).toContain('- The parser test fails');
});

test('a reviewed goal past its five reviews counts the extra round in the total', () => {
  const verdicts = Array.from({ length: 6 }, (_, i) => ({ round: i + 1, verdict: 'partial' as const, summary: '', threadId: `reviewer-${i + 1}`, finishedAt: i }));
  render({ tasks: [], loop: null, goal: { objective: 'Fix it', status: 'paused', blocked: true, iterations: 6, error: null, review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 5, verdicts } } });
  expect(document.querySelector('[data-testid=activity-goal-reviews]')!.textContent).toContain('Review 6 of 6 · Partial');
});

const checklistGoal = (): ThreadActivity => ({ tasks: tasks(), loop: null, goal: { objective: 'Fix the parser and add a test', status: 'active', iterations: 3, error: null,
  review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 0, verdicts: [] },
  checklist: { threadId: 'tracker-1', phase: 'idle', model: 'claude/claude-opus-5-5', effort: 'medium', error: null, items: [
    { id: 1, text: 'Fix the parser', source: 'Fix the parser', status: 'done' },
    { id: 2, text: 'Add a test', source: 'add a test', status: 'open', bounced: 2 },
  ] } } });

test('on the owner\'s app the checklist line opens the side panel\'s Tasks tab instead of unfolding over the chat', () => {
  const store = render(checklistGoal());
  const tasksTab = vi.spyOn(store.panel, 'openTasks').mockReturnValue(undefined as never);
  expect(toggle().dataset.panel).toBe('true');
  expect(toggle().title).toBe('Show the checklist in the side panel');
  expect(toggle().hasAttribute('aria-expanded')).toBe(false);
  expect(toggle().textContent).toContain('Add a test');
  expect(toggle().textContent).toContain('1/2 done');
  toggle().click();
  flushSync();
  expect(tasksTab).toHaveBeenCalledOnce();
  expect(document.querySelector('[data-testid=goal-checklist]')).toBeNull();
});

test('French counts one checked item in the singular and two in the plural', async () => {
  await setLocaleSetting('fr');
  try {
    render(checklistGoal());
    expect(document.querySelector('[data-testid=activity-checklist-count]')!.textContent).toBe('1/2 fait');
    unmount(view!, { outro: false });
    const both = checklistGoal();
    both.goal!.checklist!.items[1]!.status = 'done';
    render(both);
    expect(document.querySelector('[data-testid=activity-checklist-count]')!.textContent).toBe('2/2 faits');
  } finally { await setLocaleSetting('en'); }
});

test('a reviewed goal\'s checklist takes the task line, counts what is done without dropped items and shows where an item came from', async () => {
  // A paired device has no Tasks tab: the list unfolds in the bar.
  const owner = vi.spyOn(Store.prototype, 'owner', 'get').mockReturnValue(false);
  onTestFinished(() => owner.mockRestore());
  const store = render({ tasks: tasks(), loop: null, goal: { objective: 'Fix the parser and add a test', status: 'active', iterations: 3, error: null,
    review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 0, verdicts: [] },
    checklist: { threadId: 'tracker-1', phase: 'idle', model: 'claude/claude-opus-5-5', effort: 'medium', error: null, items: [
      { id: 1, text: 'Fix the parser', source: 'Fix the parser', status: 'done' },
      { id: 2, text: 'Add a test', source: 'add a test', status: 'open', bounced: 2 },
      { id: 3, text: 'Rename the module', source: 'rename it', status: 'cancelled' },
      { id: 4, text: 'Keep the old API', source: 'keep the old API please', status: 'open', added: true },
    ] } } });
  const open = vi.spyOn(store, 'open').mockResolvedValue(undefined as never);
  // The user's list, not the agent's own plan: its first open item and its count.
  expect(toggle().dataset.checklist).toBe('true');
  expect(toggle().textContent).toContain('Add a test');
  expect(toggle().textContent).toContain('1/3 done');
  expect(toggle().textContent).not.toContain('Check the result');
  toggle().click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=goal-checklist-item]')).not.toBeNull());
  const rows = [...document.querySelectorAll<HTMLElement>('[data-testid=goal-checklist-item]')];
  // In the order asked: what is done, the item held for the review, then the next one; the dropped item waits folded.
  expect(rows.map(row => [row.dataset.state, row.querySelector('.text')!.textContent])).toEqual([
    ['done', 'Fix the parser'],
    ['held', 'Add a test'],
    ['next', 'Keep the old API'],
  ]);
  expect(rows[1]!.querySelector('[role=img]')!.getAttribute('aria-label')).toBe('Not confirmed after two tries, the final review decides');
  expect(rows[1]!.textContent).toContain('Not confirmed after two tries, the final review decides');
  expect(document.querySelector('[data-testid=activity-tasks]')).toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid=goal-checklist-dropped-toggle]')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=goal-checklist-dropped]')!.textContent).toContain('Rename the module');
  rows[2]!.querySelector<HTMLButtonElement>('button')!.click();
  flushSync();
  expect(document.querySelector('[data-testid=goal-checklist-source]')!.textContent).toBe('You wrote: "keep the old API please"');
  document.querySelector<HTMLButtonElement>('[data-testid=goal-checklist-open]')!.click();
  expect(open).toHaveBeenCalledWith('tracker-1');
});

test('the checklist line says when its tracker reads, and why there is no list', async () => {
  const owner = vi.spyOn(Store.prototype, 'owner', 'get').mockReturnValue(false);
  onTestFinished(() => owner.mockRestore());
  const goal = (phase: 'idle' | 'writing' | 'checking', items: number, error: string | null = null): ThreadActivity => ({ tasks: [], loop: null, goal: { objective: 'Ship it', status: 'active', iterations: 1, error: null,
    review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 0, verdicts: [] },
    checklist: { threadId: null, phase, model: null, effort: null, error, items: Array.from({ length: items }, (_, i) => ({ id: i + 1, text: `Item ${i + 1}`, source: '', status: 'open' as const })) } } });
  const line = () => toggle().querySelector('.current')!;
  render(goal('writing', 0));
  expect(line().textContent).toBe('Writing the checklist');
  expect(line().classList.contains('busy')).toBe(true);
  unmount(view!, { outro: false });
  render(goal('checking', 2));
  expect(line().textContent).toBe('Checking the last turn');
  unmount(view!, { outro: false });
  render(goal('idle', 0, 'The tracker wrote an empty checklist.'));
  expect(line().textContent).toBe('No checklist');
  toggle().click();
  await vi.waitFor(() => expect(document.querySelector('[data-testid=goal-checklist-error]')!.textContent).toBe('The tracker wrote an empty checklist.'));
});

test('an automatic goal says so in the goal bar and one click removes it', async () => {
  const store = render({ tasks: [], loop: null, goal: { objective: 'Fix the login page.', status: 'active', iterations: 0, error: null, auto: true,
    review: { phase: 'working', maxRounds: 5, reviewerThreadId: null, claimTurnId: null, delivered: 0, verdicts: [] } } });
  const goal = document.querySelector('[data-testid=activity-goal]')!;
  expect(goal.querySelector('.kind .wide')!.textContent).toBe('Automatic goal');
  expect(goal.querySelector('.kind .narrow')!.textContent).toBe('Auto');
  const call = vi.fn().mockResolvedValue({ tasks: [], loop: null, goal: null });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  onTestFinished(() => { vi.useRealTimers(); undo.dismiss(); });
  goal.querySelector<HTMLButtonElement>('[aria-label=Remove]')!.click();
  await vi.waitFor(() => expect(undo.current?.message).toBe('Removed goal "Fix the login page."'));
  vi.advanceTimersByTime(UNDO_MS);
  await Promise.resolve();
  expect(call).toHaveBeenCalledWith('threads.activity.control', { threadId: 'thread', kind: 'goal', action: 'remove' });
});

test('the X pauses a goal and offers it back with Undo; Mark complete spins while it is sent', async () => {
  const goal = { objective: 'Write the release note', status: 'active' as const, iterations: 1, error: null };
  const store = render({ tasks: [], loop: null, goal });
  let answer: (value: ThreadActivity) => void = () => undefined;
  const call = vi.fn((_method: string, params: { action: string }) => params.action === 'complete'
    ? new Promise<ThreadActivity>((resolve) => { answer = resolve; })
    : Promise.resolve({ tasks: [], loop: null, goal: { ...goal, status: params.action === 'pause' ? 'paused' : 'active' } }));
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  onTestFinished(() => undo.dismiss());
  const bar = () => document.querySelector('[data-testid=activity-goal]');

  bar()!.querySelector<HTMLButtonElement>('[aria-label=Remove]')!.click();
  await vi.waitFor(() => expect(bar()).toBeNull());
  expect(call).toHaveBeenCalledWith('threads.activity.control', { threadId: 'thread', kind: 'goal', action: 'pause' });
  expect(call).not.toHaveBeenCalledWith('threads.activity.control', expect.objectContaining({ action: 'remove' }));
  expect(undo.current?.message).toBe('Removed goal "Write the release note"');
  await undo.take();
  flushSync();
  expect(call).toHaveBeenLastCalledWith('threads.activity.control', { threadId: 'thread', kind: 'goal', action: 'resume' });
  expect(bar()!.querySelector('.status')!.textContent).toBe('Active');

  const finish = bar()!.querySelector<HTMLButtonElement>('[data-testid=activity-goal-finish]')!;
  finish.click();
  flushSync();
  expect(finish.getAttribute('aria-busy')).toBe('true');
  expect(finish.querySelector('.spinner')).not.toBeNull();
  answer({ tasks: [], loop: null, goal: { ...goal, status: 'complete' } });
  await vi.waitFor(() => expect(bar()!.querySelector('.status')!.textContent).toBe('Complete'));
});

// French said "Active" for the masculine "Objectif": a goal's state now agrees with it, a loop's with "Boucle".
test('French states agree with the goal and with the loop', async () => {
  await setLocaleSetting('fr');
  try {
    render({ goal: { objective: 'Corriger', status: 'active', iterations: 1, error: null }, loop: { prompt: 'vérifier', intervalMs: 60_000, status: 'complete', iterations: 2, nextRunAt: null, error: null }, tasks: [] });
    expect(document.querySelector('[data-testid=activity-goal] .status')!.textContent).toBe('Actif');
    expect(document.querySelector('[data-testid=activity-loop] .status')!.textContent).toBe('Terminée');
  } finally { await setLocaleSetting('en'); }
});

test('the loop bar keeps the keyboard on Pause while its iterations start and end', () => {
  const loop = { prompt: 'kb2', intervalMs: 0, maxIterations: 400, status: 'active' as const, iterations: 3, nextRunAt: null, error: null, history: [] };
  const store = new Store();
  store.connection = 'ready';
  store.openThread = { id: 'thread', status: 'idle', activity: { goal: null, tasks: [], loop } } as unknown as Thread;
  view = mount(ThreadActivityView, { target: document.body, props: { store } });
  flushSync();
  const pause = document.querySelector<HTMLButtonElement>('[data-testid=activity-loop-pause]')!;
  pause.focus();
  flushSync(() => { store.openThread!.status = 'running'; });
  expect(document.activeElement).toBe(pause);
  expect(pause.getAttribute('aria-label')).toBe('Stop the turn and pause the loop');
  flushSync(() => { store.openThread!.status = 'idle'; });
  expect(document.activeElement).toBe(pause);
  expect(pause.getAttribute('aria-label')).toBe('Pause');
});

test('the button a click put under the pointer has no tooltip until the pointer leaves', async () => {
  const store = render({ goal: null, tasks: [], loop: { prompt: 'tick', intervalMs: 5000, maxIterations: null, status: 'active', iterations: 1, nextRunAt: null, error: null, history: [] } });
  const call = vi.fn().mockResolvedValue({ ...store.openThread!.activity, loop: { ...store.openThread!.activity!.loop, status: 'paused' } });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  document.querySelector('[aria-label=Pause]')!.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
  await vi.waitFor(() => expect(document.querySelector('[aria-label=Resume]')).not.toBeNull());
  // The webview would draw the words it read under the pointer at the next click: none, rather than the old ones.
  expect(document.querySelector('[aria-label=Resume]')!.hasAttribute('title')).toBe(false);
  document.querySelector('[data-testid=activity-loop]')!.dispatchEvent(new PointerEvent('pointerleave'));
  flushSync();
  expect(document.querySelector('[aria-label=Resume]')!.getAttribute('title')).toBe('Resume');
});
