import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { Thread, ThreadActivity } from '@boite/contracts';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { Store } from '../lib/store.svelte';
import { undo } from '../lib/undo.svelte';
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

test('a retired goal can be cleared but has no resume or reply action', () => {
  render({ goal: { objective: 'Migrate', status: 'paused', iterations: 1, error: 'Removed', blocked: true, retired: true }, loop: null, tasks: [] });
  expect(document.querySelector('[data-testid=activity-goal-resume]')).toBeNull();
  expect(document.querySelector('[data-testid=activity-goal-blocked]')).toBeNull();
  expect(document.querySelector('[data-testid=activity-goal]')?.textContent).toContain('Migrate');
  expect(document.querySelector('[data-testid=activity-goal-finish]')).not.toBeNull();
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

test('the button a click put under the pointer has no tooltip until the pointer leaves it', async () => {
  const store = render({ goal: null, tasks: [], loop: { prompt: 'tick', intervalMs: 5000, maxIterations: null, status: 'active', iterations: 1, nextRunAt: null, error: null, history: [] } });
  const call = vi.fn().mockResolvedValue({ ...store.openThread!.activity, loop: { ...store.openThread!.activity!.loop, status: 'paused' } });
  vi.spyOn(store, 'client', 'get').mockReturnValue({ call } as unknown as Store['client']);
  document.querySelector('[aria-label=Pause]')!.dispatchEvent(new MouseEvent('click', { bubbles: true, detail: 1 }));
  await vi.waitFor(() => expect(document.querySelector('[aria-label=Resume]')).not.toBeNull());
  // The webview would draw the words it read under the pointer at the next click: none, rather than the old ones.
  expect(document.querySelector('[aria-label=Resume]')!.hasAttribute('title')).toBe(false);
  document.querySelector('[aria-label=Resume]')!.dispatchEvent(new PointerEvent('pointerleave'));
  flushSync();
  expect(document.querySelector('[aria-label=Resume]')!.getAttribute('title')).toBe('Resume');
});

test('why the core paused a goal is said in the words of the reader', async () => {
  await setLocaleSetting('fr');
  onTestFinished(() => setLocaleSetting('en'));
  const goal = (error: string) => ({ goal: { objective: 'Finir le panier', status: 'paused' as const, iterations: 20, error }, loop: null, tasks: [] });
  const store = render(goal('Paused after 20 turns without a completion claim. Resume to continue.'));
  const said = () => document.querySelector('.error')!.textContent;
  expect(said()).toBe("En pause après 20 tours sans que l'agent dise avoir fini. Reprenez pour continuer.");
  flushSync(() => { store.openThread!.activity!.goal!.error = 'Core restarted. Resume to continue.'; });
  expect(said()).toBe('Boite a redémarré. Reprenez pour continuer.');
  flushSync(() => { store.openThread!.activity!.goal!.error = 'credit exhausted'; });
  expect(said()).toBe('credit exhausted');
});

test('the pace of a loop is said with the units of the reader', async () => {
  await setLocaleSetting('fr');
  onTestFinished(() => setLocaleSetting('en'));
  const loop = (intervalMs: number) => ({ goal: null, tasks: [], loop: { prompt: 'Relire', intervalMs, maxIterations: null, status: 'active' as const, iterations: 1, nextRunAt: null, error: null,
    history: [{ iteration: 1, turnId: 'a', status: 'done' as const, summary: 'Relu', startedAt: 1, finishedAt: 2 }] } });
  const store = render(loop(60_000));
  toggle().click();
  flushSync();
  const said = () => document.querySelector('.cadence')!.textContent!.replace(/\s/g, ' ');
  expect(said()).toBe('Intervalle : 1 min');
  for (const [ms, text] of [[7_200_000, '2 h'], [30_000, '30 s']] as const) {
    flushSync(() => { store.openThread!.activity!.loop!.intervalMs = ms; });
    expect(said()).toBe(`Intervalle : ${text}`);
  }
});
