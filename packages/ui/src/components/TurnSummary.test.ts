import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { BackgroundTask, Message, ThreadProgress, Turn } from '@boite/contracts';
import TurnSummary from './TurnSummary.svelte';
// Drawn on demand: compiled here, not inside the wait of the test that opens it.
import './DayUsage.svelte';
import MessageTurnSummary from './MessageTurnSummary.svelte';
import type { Store } from '../lib/store.svelte';
import { clockTime } from '../lib/format';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  vi.useRealTimers();
});

const STARTED = new Date(2026, 8, 24, 10, 26, 30).getTime();

function turn(overrides: Partial<Turn> = {}): Turn {
  return {
    id: 'turn-1',
    threadId: 't-1',
    status: 'done',
    queuedAt: STARTED,
    startedAt: STARTED,
    finishedAt: STARTED + 281_000,
    usage: { inputTokens: 1000, outputTokens: 500, cacheReadTokens: 40_000, cacheWriteTokens: 0, costUsdEquivalent: 0.1 },
    error: null,
    ...overrides
  };
}

test('a token tip reads its own machine on demand and distinguishes missing reports from zero', async () => {
  const call = vi.fn(async (_method: string, { edges }: { edges: number[] }) => ({
    edges, threads: [], rows: [
      { bucket: 0, turns: 2, reported: 0 },
      { bucket: 1, providerId: 'echo', model: 'Demo', turns: 1, reported: 1, usage: turn().usage }
    ]
  }));
  const store = { client: { call }, connection: 'ready', core: { hostname: 'Studio' } } as unknown as Store;
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), store } });
  flushSync();
  expect(call).not.toHaveBeenCalled();
  document.querySelector<HTMLButtonElement>('[data-testid=turn-tokens]')!.click();
  await vi.waitFor(() => expect(text('daily-usage')).toContain('Demo'));
  expect(text('daily-usage')).toContain('Studio');
  expect(text('daily-usage')).toContain('Not reported');
  expect(text('daily-usage')).toContain('41.5K');
  expect(call).toHaveBeenCalledTimes(1);
  const [method, { edges }] = call.mock.calls[0]!;
  expect(method).toBe('usage.history');
  expect(new Date(edges[1]!).getHours()).toBe(0);
  expect(edges.every((edge, i) => !i || edge > edges[i - 1]!)).toBe(true);
});

const compactExecution: NonNullable<Turn['execution']> = {
  providerId: 'echo', accountId: 'echo', model: null, effort: null, speed: null,
  permissionMode: 'default', sessionId: 'session', sessionGeneration: 0,
  selectionVersion: 0, operation: 'compact', automatic: true,
};

function text(testid: string): string | null {
  return document.querySelector(`[data-testid=${testid}]`)?.textContent ?? null;
}

test('a silent running turn reports work without implying an answer is being written', () => {
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Check the files' }] } as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'ready', openThread: { id: 't-1', status: 'running', turns: [] } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  expect(document.querySelector('[data-testid=typing-indicator]')).toBeNull();
  expect(text('turn-elapsed')).toMatch(/^Working for /);
  expect(document.querySelector('[data-testid=turn-summary] .spinner')).not.toBeNull();
});

test('the startup phase is visible until the agent begins working', () => {
  vi.useFakeTimers();
  vi.setSystemTime(STARTED + 8_000);
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Check the files' }] } as Message;
  const show = (phase: 'starting' | 'thinking') => {
    if (running) unmount(running, { outro: false });
    running = mount(MessageTurnSummary, { target: document.body, props: {
      store: { connection: 'ready', clockOffset: 0, openThread: {
        id: 't-1', status: 'running', turns: [],
        progress: { turnId: 'turn-1', phase, detail: null, at: STARTED, since: STARTED },
      } } as unknown as Store,
      threadId: 't-1', turn: turn({ status: 'running', finishedAt: null, usage: null }), message, messages: [message],
    } });
    flushSync();
  };
  show('starting');
  expect(text('turn-elapsed')).toBe('Starting agent · 8s');
  expect(document.querySelector('[data-testid=turn-summary]')?.getAttribute('aria-label')).toBe('Starting agent');
  expect(document.querySelector('[data-testid=turn-summary]')?.getAttribute('title')).toBe('Starting agent');
  show('thinking');
  expect(text('turn-elapsed')).toBe('Working for 8s');
});

test('a turn that its person stopped says so for as long as its agent takes to end, even one that waits for them', () => {
  vi.useFakeTimers();
  vi.setSystemTime(STARTED + 8_000);
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Check the files' }] } as Message;
  for (const status of ['running', 'waiting']) {
    running = mount(MessageTurnSummary, { target: document.body, props: {
      store: { connection: 'ready', clockOffset: 0, stopping: 'turn-1', openThread: { id: 't-1', status, turns: [] } } as unknown as Store,
      threadId: 't-1', turn: turn({ status: 'running', finishedAt: null, usage: null }), message, messages: [message],
    } });
    flushSync();
    expect(text('turn-elapsed')).toBe('Stopping · 8s');
    unmount(running, { outro: false });
    running = null;
  }
});

test('while an approval or a question waits on the user, the turn says no "Working for": the card that asks is the one status', () => {
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Push the branch' }] } as Message;
  const show = (status: string) => {
    if (running) unmount(running, { outro: false });
    running = mount(MessageTurnSummary, { target: document.body, props: {
      store: { connection: 'ready', openThread: { id: 't-1', status, turns: [] } } as unknown as Store,
      threadId: 't-1', turn: turn({ status: 'running', finishedAt: null, usage: null }), message, messages: [message],
    } });
    flushSync();
  };
  show('waiting');
  expect(document.querySelector('[data-testid=turn-summary]')).toBeNull();
  expect(document.body.textContent).not.toContain('Working');
  // Answered, the turn works again and says so with its time.
  show('running');
  expect(text('turn-elapsed')).toMatch(/^Working for /);
});

test('the steps open while the turn waits on the user, compacts its context or runs on a machine out of reach', () => {
  const live = turn({ status: 'running', finishedAt: null, usage: null });
  const progress = { turnId: 'turn-1', phase: 'compacting', detail: null, at: STARTED, since: STARTED } as unknown as ThreadProgress;
  for (const [open, name] of [[false, 'Show the steps'], [true, 'Hide the steps']] as const) for (const state of [{ waiting: true }, { progress }, { heard: STARTED }]) {
    const toggle = vi.fn();
    running = mount(TurnSummary, { target: document.body, props: { turn: live, ...state, steps: { words: '', open, toggle } } });
    flushSync();
    expect(text('turn-steps')).toBe(name);
    expect(document.querySelector('[data-testid=turn-elapsed]')).toBeNull();
    document.querySelector<HTMLButtonElement>('[data-testid=turn-steps]')!.click();
    expect(toggle).toHaveBeenCalledOnce();
    unmount(running, { outro: false });
    running = null;
  }
});

test('a running turn on a machine out of reach says how old its last update is, with no spinner, no running clock and no Stop', () => {
  const now = Date.now();
  const tasks: BackgroundTask[] = [{ id: 'bash-1', kind: 'shell', description: 'render', toolId: 'tool-1', startedAt: now - 1_700_000 }];
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Render the frames' }] } as Message;
  const progress = { turnId: 'turn-1', phase: 'tool', detail: 'Bash', at: now - 28 * 60_000 - 5_000 };
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'closed', booted: true, clockOffset: 0, openThread: { id: 't-1', status: 'running', updatedAt: now - 40 * 60_000, turns: [{ id: 'turn-1' }], progress, background: tasks } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', startedAt: now - 30 * 60_000, finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  expect(text('turn-last-update')).toBe('Last update 28m ago');
  expect(document.querySelector('[data-testid=turn-elapsed]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-progress]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-summary] .spinner')).toBeNull();
  // Nothing reaches the machine: its background work is named, not offered to stop.
  expect(text('turn-background')).toBe('1 shell still running');
  expect(document.querySelector('[data-testid=turn-background-stop]')).toBeNull();
});

test('a stale estimate stays quiet: offline, the last update line comes first in its message, and what the turn said follows in the secondary tier', async () => {
  const { readFileSync } = await import('node:fs');
  // jsdom lays nothing out: read the rules from each component's own style block.
  const style = (file: string) => readFileSync(`${import.meta.dirname}/${file}`, 'utf8').split('<style>')[1] ?? '';
  const now = Date.now();
  const message = { id: 'answer', role: 'assistant', turnId: 'turn-1', parts: [{ type: 'text', text: 'Frames 1 to 1312 are done. About 40 minutes left.' }] } as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'closed', booted: true, clockOffset: 0, openThread: { id: 't-1', status: 'running', updatedAt: now - 8 * 60_000, turns: [{ id: 'turn-1' }], background: [] } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', startedAt: now - 20 * 60_000, finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  const line = document.querySelector<HTMLElement>('[data-testid=turn-summary]')!;
  expect(text('turn-last-update')).toBe('Last update 8m ago');
  expect(line.classList.contains('stale')).toBe(true);
  // The message is a flex column (MessageList): the stale line, in the reading ink, goes ahead of the words it dates
  // once the machine stays away. A link that drops for a second moves and resizes nothing.
  const summary = style('TurnSummary.svelte').match(/\.summary\.stale \{([^}]*)\}/)?.[1] ?? '';
  expect(summary).toContain('color: var(--color-foreground)');
  expect(summary).toContain('animation: away-first 0s var(--dur-away) forwards');
  expect(summary).not.toMatch(/order|margin/);
  expect(style('TurnSummary.svelte')).toMatch(/@keyframes away-first \{ to \{ order: -1;/);
  expect(style('MessageList.svelte').match(/\n {2}\.message \{([^}]*)\}/)?.[1]).toMatch(/display: flex;[\s\S]*flex-direction: column/);
  // What the turn said (the estimate) reads after it, smaller and muted: history, not the current state.
  const words = style('AssistantMessage.svelte');
  expect(words).toMatch(/\.stale \.part\[data-kind='text'\] \{[^}]*color: var\(--color-muted-foreground\)/);
  expect(words).toMatch(/\.stale \.part\[data-kind='text'\] :global\(\.prose\) \{ animation: away-history 0s var\(--dur-away\) forwards; \}/);
  expect(words).toMatch(/@keyframes away-history \{ to \{ font-size: var\(--text-sm\)/);
  // Back online, the line is the turn's clock again, under its words.
  unmount(running, { outro: false });
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'ready', connectionShown: 'ready', booted: true, clockOffset: 0, openThread: { id: 't-1', status: 'running', updatedAt: now, turns: [{ id: 'turn-1' }], background: [] } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', startedAt: now - 20 * 60_000, finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')!.classList.contains('stale')).toBe(false);
});

test('a finished turn reads how long it worked, when it was done and what it spent', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn() } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 4m 41s');
  expect(text('turn-finished-at')).toBe(`done ${clockTime(STARTED + 281_000)}`);
  expect(text('turn-tokens')).toContain('tokens');
  expect(document.querySelector('[data-testid=turn-background]')).toBeNull();
  // Settled: no working mark, and no tick either, the time already says it ended.
  expect(document.querySelector('[data-testid=turn-summary] :is(.spinner, svg.lucide-check)')).toBeNull();
});

test('a failed turn keeps its duration and timestamps without claiming it completed successfully', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ status: 'error' }) } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 4m 41s');
  expect(text('turn-finished-at')).toBe(`failed ${clockTime(STARTED + 281_000)}`);
  expect(document.querySelector('[data-testid=turn-summary]')?.getAttribute('aria-label')).toBe('Failed');
});

test('a stopped turn says so on its line at rest, not the words of a finished one', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ status: 'stopped' }) } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Stopped after 4m 41s');
  // "Stopped after" said it: the time follows alone, never "stopped" twice.
  expect(text('turn-finished-at')).toBe(clockTime(STARTED + 281_000));
  expect(document.querySelector('[data-testid=turn-summary]')?.classList.contains('settled')).toBe(false);
});

test('a stopped turn with no time of its own still says it stopped, beside the time it did', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ status: 'stopped', startedAt: null }) } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-elapsed]')).toBeNull();
  expect(text('turn-finished-at')).toBe(`stopped ${clockTime(STARTED + 281_000)}`);
});

test('a turn that carries on after monitoring counts from the user request, its own share on hover', () => {
  // The user's request worked 30 minutes before Boite woke the agent for this one.
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), workedBefore: 1_800_000 } });
  flushSync();
  const shown = document.querySelector('[data-testid=turn-elapsed]');
  expect(shown?.textContent).toBe('Worked for 34m 41s in total');
  expect(shown?.getAttribute('title')).toBe('This reply alone: 4m 41s');
});

test('the time a card waited on the user is not the agent\'s work: the line says it apart', () => {
  // 4m 41s in all, 2m 30s of it on the user's answer to a permission.
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ waited: 150_000 }) } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 2m 11s');
  expect(text('turn-waited')).toBe('waited 2m 30s for you');
});

test('a turn resumed after a restart counts none of the wait the stopped turn before it stood on', () => {
  // The card waited 1h 12m until the restart stopped its turn; Boite resumed the request, which worked 20s more.
  const resume = { ...compactExecution, operation: 'resume' as const, automatic: undefined };
  const stopped = turn({ id: 'stopped', status: 'stopped', finishedAt: STARTED + 4_325_000, waited: 4_320_000 });
  const resumed = turn({ id: 'resumed', queuedAt: STARTED + 4_330_000, startedAt: STARTED + 4_330_000, finishedAt: STARTED + 4_350_000, execution: resume });
  const store = { connection: 'ready', clockOffset: 0, openThread: { id: 't-1', status: 'idle', turns: [stopped, resumed] } } as unknown as Store;
  const message = { id: 'answer', role: 'assistant', turnId: 'resumed', parts: [] } as unknown as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: { store, threadId: 't-1', turn: resumed, turns: [stopped, resumed], message, messages: [message] } });
  flushSync();
  // The resumed request's own 20s stand apart from the 25s of work in all.
  expect(text('turn-elapsed')).toBe('Worked for 25s in total');
  expect(document.querySelector('[data-testid=turn-waited]')).toBeNull();
});

test('a running turn the user answered counts its work from its thread\'s closed waits', () => {
  vi.useFakeTimers({ now: STARTED + 200_000 });
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Push the branch' }] } as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'ready', openThread: { id: 't-1', status: 'running', turns: [], waited: 180_000 } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Working for 20s');
  expect(text('turn-waited')).toBe('waited 3m 00s for you');
});

test('a request that spans turns names its total, says this reply\'s share beside it, and keeps both under a finger', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), workedBefore: 1_800_000 } });
  flushSync();
  // The line says which duration it reads: the request's, in total; this reply's own follows it.
  expect(text('turn-elapsed')).toBe('Worked for 34m 41s in total');
  expect(text('turn-own-time')).toBe('this reply 4m 41s');
  // No hover on a phone: the "i" that a finger opens says this reply's share too.
  expect(document.querySelector('[data-testid=turn-details]')?.getAttribute('data-tip-text')).toMatch(/^This reply alone: 4m 41s · done /);
});

test('a turn that is its whole request reads one plain duration, with no share and no total', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn() } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 4m 41s');
  expect(document.querySelector('[data-testid=turn-own-time]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-details]')?.getAttribute('data-tip-text')).not.toMatch(/This reply/);
});

test('a running turn that carries a request on says it works in total', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ status: 'running', finishedAt: null }), workedBefore: 1_800_000 } });
  flushSync();
  expect(text('turn-elapsed')).toMatch(/^Working for .+ in total$/);
  expect(text('turn-own-time')).toMatch(/^this reply /);
});

test('a wake on a watched pull request the next day counts the work, not the night between', () => {
  // The user's turn worked 20 minutes; a cache ping went out while a reviewer worked; the pull request's watch woke the agent 18 hours later for 6 more.
  const execution = (operation: 'pull-request' | 'delegation' | 'keepalive') => ({ ...compactExecution, operation, automatic: undefined });
  const user = turn({ id: 'user', finishedAt: STARTED + 1_200_000 });
  const ping = turn({ id: 'ping', queuedAt: STARTED + 1_500_000, startedAt: STARTED + 1_500_000, finishedAt: STARTED + 1_510_000, execution: execution('keepalive') });
  const review = turn({ id: 'review', queuedAt: STARTED + 1_800_000, startedAt: STARTED + 1_800_000, finishedAt: STARTED + 2_100_000, execution: execution('delegation') });
  const wake = turn({ id: 'wake', queuedAt: STARTED + 64_800_000, startedAt: STARTED + 64_800_000, finishedAt: STARTED + 65_160_000, execution: execution('pull-request') });
  const store = { connection: 'ready', clockOffset: 0, openThread: { id: 't-1', status: 'idle', turns: [user, ping, review, wake] } } as unknown as Store;
  const message = { id: 'answer', role: 'assistant', turnId: 'wake', parts: [] } as unknown as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: { store, threadId: 't-1', turn: wake, turns: [user, ping, review, wake], message, messages: [message] } });
  flushSync();
  // 20 min, the 10 min the review ran in the background (the ping does not cut it), its 5 min turn, then the wake's own 6 min.
  expect(text('turn-elapsed')).toBe('Worked for 41m 00s in total');
  expect(document.querySelector('[data-testid=turn-elapsed]')?.getAttribute('title')).toBe('This reply alone: 6m 00s');
  expect(text('turn-own-time')).toBe('this reply 6m 00s');
});

test('another agent writing to a thread at rest the next day counts that turn alone', () => {
  const user = turn({ id: 'user', finishedAt: STARTED + 1_200_000 });
  const letter = turn({ id: 'letter', queuedAt: STARTED + 64_800_000, startedAt: STARTED + 64_800_000, finishedAt: STARTED + 65_160_000, execution: { ...compactExecution, operation: 'coordination', automatic: undefined, opensRequest: true } });
  const store = { connection: 'ready', clockOffset: 0, openThread: { id: 't-1', status: 'idle', turns: [user, letter] } } as unknown as Store;
  const message = { id: 'answer', role: 'assistant', turnId: 'letter', parts: [] } as unknown as Message;
  running = mount(MessageTurnSummary, { target: document.body, props: { store, threadId: 't-1', turn: letter, turns: [user, letter], message, messages: [message] } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 6m 00s');
  expect(document.querySelector('[data-testid=turn-elapsed]')?.getAttribute('title')).toBeNull();
});

test('a compaction keeps its own duration whatever request it follows', () => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn({ execution: compactExecution }), workedBefore: 1_800_000 } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Compacted in 4m 41s');
  expect(document.querySelector('[data-testid=turn-elapsed]')?.getAttribute('title')).toBeNull();
});

test.each([
  ['a finished turn', {}, [], true],
  ['a stopped turn', { status: 'stopped' }, [], false],
  ['a failed turn', { status: 'error' }, [], false],
  ['a running turn', { status: 'running', finishedAt: null, usage: null }, [], false],
  ['a finished turn with work left running', {}, [{ id: 'bash-1', kind: 'shell', description: 'bun run dev', toolId: 'tool-1', startedAt: STARTED }], false],
] as const)('%s waits for the pointer only when nothing in it needs attention', (_name, overrides, background, settled) => {
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(overrides as Partial<Turn>), background: [...background] as BackgroundTask[] } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')?.classList.contains('settled')).toBe(settled);
});

test('work left in the background is counted by kind and can be stopped', () => {
  const tasks: BackgroundTask[] = [
    { id: 'bash-1', kind: 'shell', description: 'bun run dev:ui', toolId: 'tool-1', startedAt: STARTED },
    { id: 'bash-2', kind: 'shell', description: 'bun run dev:core', toolId: 'tool-2', startedAt: STARTED },
    { id: 'agent-1', kind: 'agent', description: 'review', toolId: 'tool-3', startedAt: STARTED }
  ];
  let stopped = 0;
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), background: tasks, stop: () => { stopped += 1; } } });
  flushSync();
  expect(text('turn-background')).toBe('2 shells, 1 agent still running');
  document.querySelector<HTMLButtonElement>('[data-testid=turn-background-stop]')!.click();
  expect(stopped).toBe(1);
});

test('a running turn shows no finish time and no stop for its background work', () => {
  const tasks: BackgroundTask[] = [{ id: 'bash-1', kind: 'shell', description: 'sleep 30', toolId: 'tool-1', startedAt: STARTED }];
  running = mount(TurnSummary, {
    target: document.body,
    props: { turn: turn({ status: 'running', finishedAt: null, usage: null }), activeTool: true, background: tasks, stop: () => {} }
  });
  flushSync();
  expect(text('turn-elapsed')).toMatch(/^Working for /);
  expect(document.querySelector('[data-testid=turn-finished-at]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-tokens]')).toBeNull();
  expect(text('turn-background')).toBe('1 shell still running');
  expect(document.querySelector('[data-testid=turn-background-stop]')).toBeNull();
});

test('a silent running phase shows the last real activity age without a trace action', () => {
  const now = Date.now();
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', startedAt: now - 120_000, finishedAt: null, usage: null }),
    progress: { turnId: 'turn-1', phase: 'retrying', detail: '2/5', at: now - 75_000 },
    activeTool: true,
  } });
  flushSync();
  expect(text('turn-progress')).toBe('Retrying request: 2/5');
  expect(text('turn-last-activity')).toBe('No new activity for 1m 15s');
  // The one button is the "i" that holds those facts.
  expect([...document.querySelectorAll<HTMLButtonElement>('[data-testid=turn-summary] button')].map((button) => button.dataset.testid)).toEqual(['turn-activity']);
});

test.each(['old-turn', null])('an older turn or old core (%s) supplies no inferred activity', id => {
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', finishedAt: null }),
    progress: id ? { turnId: id, phase: 'compacting', detail: 'old', at: STARTED } : undefined
  } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-progress]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-last-activity]')).toBeNull();
});

test('a finished turn ignores retained provider progress', () => {
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn(), progress: { turnId: 'turn-1', phase: 'tool', detail: 'Bash', at: STARTED }
  } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-progress]')).toBeNull();
  expect(text('turn-elapsed')).toBe('Worked for 4m 41s');
});

test('provider signals do not imply new execution progress or text', () => {
  const now = Date.now();
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', startedAt: now - 120_000, finishedAt: null, usage: null }),
    progress: { turnId: 'turn-1', phase: 'waiting', detail: null, at: now - 75_000, since: now - 90_000, providerAt: now },
  } });
  flushSync();
  expect(text('turn-progress')).toBe('Waiting for provider');
  expect(text('turn-last-activity')).toBe('No new activity for 1m 15s');
  expect(text('turn-provider-signal')).toBe('The provider last answered 0s ago');
  // The line itself says one fact, the time; the rest opens from its "i".
  const shown = [...document.querySelectorAll('[data-testid=turn-summary] .ui-label')].map((label) => label.textContent);
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatch(/^Working for 2m/);
  document.querySelector<HTMLButtonElement>('[data-testid=turn-activity]')!.click();
  flushSync();
  expect(text('turn-activity-text')).toBe('Waiting for provider · Turn total 2m 00s · Wait time 1m 30s · Next: provider response · No new activity for 1m 15s · The provider last answered 0s ago');
});

test('a compaction turn identifies maintenance even before provider progress arrives', () => {
  vi.useFakeTimers({ now: STARTED + 9_000 });
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', finishedAt: null, usage: null, execution: compactExecution }), activeTool: true,
  } });
  flushSync();
  const summary = document.querySelector('[data-testid=turn-summary]');
  expect(summary?.getAttribute('aria-label')).toBe('Compacting conversation');
  expect(text('compaction-elapsed')).toBe('Elapsed: 9s');
  expect(document.querySelector('[data-testid=typing-indicator]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-elapsed]')).toBeNull();
  expect(document.querySelector('[role=progressbar]')).toBeNull();
  vi.advanceTimersByTime(2_000);
  flushSync();
  expect(text('compaction-elapsed')).toBe('Elapsed: 11s');
});

test('mid-turn compaction hides reply activity without labelling the whole turn as compaction time', () => {
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', finishedAt: null }),
    progress: { turnId: 'turn-1', phase: 'compacting', detail: null, at: Date.now(), providerAt: Date.now() + 1 },
  } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')?.getAttribute('aria-label')).toBe('Compacting conversation');
  expect(document.querySelector('[data-testid=typing-indicator]')).toBeNull();
  expect(document.querySelector('[data-testid=compaction-elapsed]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-last-activity]')).toBeNull();
  expect(document.querySelector('[data-testid=turn-provider-signal]')).toBeNull();
});

test('mid-turn compaction counts from when the compacting phase began', () => {
  vi.useFakeTimers({ now: STARTED + 300_000 });
  running = mount(TurnSummary, { target: document.body, props: {
    turn: turn({ status: 'running', finishedAt: null }),
    progress: { turnId: 'turn-1', phase: 'compacting', detail: null, at: Date.now() - 1_000, since: Date.now() - 83_000, providerAt: Date.now() },
  } });
  flushSync();
  expect(text('compaction-elapsed')).toBe('Elapsed: 1m 23s');
  vi.advanceTimersByTime(2_000);
  flushSync();
  expect(text('compaction-elapsed')).toBe('Elapsed: 1m 25s');
});

test('a device whose clock runs behind its core still counts a compaction from its start', () => {
  // The desktop app read 11 s behind the server it watched: a compaction begun 5 s ago read "Elapsed: 0s".
  const core = STARTED + 300_000;
  vi.useFakeTimers({ now: core - 11_000 });
  const message = { id: 'prompt', role: 'user', turnId: 'turn-1', parts: [{ type: 'text', text: 'Implement depth of field' }] } as Message;
  const progress = { turnId: 'turn-1', phase: 'compacting', detail: null, at: core - 5_000, since: core - 5_000, providerAt: core - 5_000 };
  running = mount(MessageTurnSummary, { target: document.body, props: {
    store: { connection: 'ready', clockOffset: 11_000, openThread: { id: 't-1', status: 'running', turns: [], progress } } as unknown as Store,
    threadId: 't-1', turn: turn({ status: 'running', startedAt: core - 5_000, finishedAt: null, usage: null }), message, messages: [message],
  } });
  flushSync();
  expect(text('compaction-elapsed')).toBe('Elapsed: 5s');
  vi.advanceTimersByTime(2_000);
  flushSync();
  expect(text('compaction-elapsed')).toBe('Elapsed: 7s');
});

test.each([
  ['done', 'Older messages summarized to make room', 'Compacted in 4m 41s'],
  ['error', 'Compaction failed', 'Elapsed: 4m 41s'],
  ['stopped', 'Compaction stopped', 'Elapsed: 4m 41s'],
] as const)('a %s compaction reports its outcome without calling it work', (status, label, elapsed) => {
  running = mount(TurnSummary, { target: document.body, props: {turn:turn({status,execution:compactExecution})} });
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')?.getAttribute('aria-label')).toBe(label);
  expect(text('turn-elapsed')).toBe(elapsed);
  if (status !== 'done') expect(text('compaction-result')).toBe(label);
});

test('the time a turn worked opens its steps, and what they were waits in the tooltip: nothing stands between it and the buttons', async () => {
  const { createRawSnippet } = await import('svelte');
  const actions = createRawSnippet(() => ({ render: () => '<span data-testid="message-actions"></span>' }));
  const toggle = vi.fn();
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), actions, steps: { words: 'Ran 2 commands', open: false, toggle } } });
  flushSync();
  const steps = document.querySelector<HTMLButtonElement>('[data-testid=turn-steps]')!;
  expect(steps.textContent).toBe('Worked for 4m 41s');
  expect(steps.title).toContain('Ran 2 commands');
  expect(steps.getAttribute('aria-expanded')).toBe('false');
  steps.click();
  expect(toggle).toHaveBeenCalledOnce();
  // What a pointer brings up comes after the buttons: no dot at rest separates two things of which one is not drawn.
  const metas = document.querySelector('[data-testid=turn-metas]')!;
  expect(steps.compareDocumentPosition(document.querySelector('[data-testid=message-actions]')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(document.querySelector('[data-testid=message-actions]')!.compareDocumentPosition(metas) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect([...document.querySelectorAll('[data-testid=turn-summary] .dot')].every(dot => metas.contains(dot))).toBe(true);
});

test('on a phone, a settled answer whose buttons wait for a tap draws no empty row under it, and one with steps keeps them', async () => {
  const { createRawSnippet } = await import('svelte');
  const actions = createRawSnippet(() => ({ render: () => '<span data-testid="message-actions"><button data-testid="message-copy"></button></span>' }));
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), tucked: true, actions } });
  flushSync();
  expect(document.querySelector('[data-testid=turn-summary]')).toBeNull();
  expect(document.querySelector('[data-testid=message-copy]')).toBeNull();
  unmount(running, { outro: false });
  // Tapped or latest, the row holds how long it worked beside the buttons.
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), tucked: false, actions } });
  flushSync();
  expect(text('turn-elapsed')).toBe('Worked for 4m 41s');
  expect(document.querySelector('[data-testid=turn-summary] [data-testid=message-copy]')).not.toBeNull();
  unmount(running, { outro: false });
  running = mount(TurnSummary, { target: document.body, props: { turn: turn(), tucked: true, steps: { words: 'Ran 2 commands', open: false, toggle: () => {} } } });
  flushSync();
  expect(text('turn-steps')).toBe('Worked for 4m 41s');
});

test('what a screen reader hears of a turn changes with its phase, never with its clocks', () => {
  vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval', 'setTimeout', 'clearTimeout'] });
  const now = Date.now();
  const spoken = () => [...document.querySelectorAll('[role=status], [aria-live]')].map(region => (region.getAttribute('aria-label') ?? '') + '|' + region.textContent);
  const shown = (props: { turn: Turn; heard?: number }) => {
    if (running) unmount(running, { outro: false });
    running = mount(TurnSummary, { target: document.body, props });
    flushSync();
  };
  const working = turn({ status: 'running', startedAt: now - 5_000, finishedAt: null, usage: null });
  shown({ turn: working });
  const clock = text('turn-elapsed');
  expect.soft(spoken()).toEqual(['|Working']);
  vi.advanceTimersByTime(3_000);
  flushSync();
  expect(text('turn-elapsed')).not.toBe(clock);
  expect.soft(spoken()).toEqual(['|Working']);
  // Out of reach, the line counts how old it is: said once, not at each minute.
  shown({ turn: working, heard: now });
  expect.soft(spoken()).toEqual(['|Offline']);
  vi.advanceTimersByTime(180_000);
  flushSync();
  expect(text('turn-last-update')).toContain('3m');
  expect.soft(spoken()).toEqual(['|Offline']);
  shown({ turn: turn() });
  expect.soft(spoken()).toEqual(['|Done']);
});
