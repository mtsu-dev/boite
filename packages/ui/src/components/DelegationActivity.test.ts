import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { DelegatedAgent, Turn } from '@boite/contracts';
import DelegationActivity from './DelegationActivity.svelte';
import type { Store } from '../lib/store.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

const AT = new Date(2026, 10, 6, 10, 0, 0).getTime();

function agent(id: string, title: string, turn: Partial<Turn> | null, backgroundWait: DelegatedAgent['thread']['backgroundWait'] = null): DelegatedAgent {
  return {
    thread: { id, title, providerId: 'claude', status: 'idle', createdAt: AT, parentThreadId: 't-parent', backgroundWait },
    profileId: 'p', task: title, result: null,
    lastTurn: turn && { id: `${id}-turn`, threadId: id, status: 'done', queuedAt: AT, startedAt: AT, finishedAt: AT + 60_000, usage: null, error: null, ...turn }
  } as unknown as DelegatedAgent;
}

test('a failed or stopped subagent says why under its name, from its error, its interrupted work, or in words, and still opens its conversation', () => {
  const open = vi.fn(async () => undefined);
  const store = { pendingQuestions: [], pendingPermissions: [], subagentQuestions: () => [], modelOf: () => null, open } as unknown as Store;
  running = mount(DelegationActivity, { target: document.body, props: { store, agents: [
    agent('t-error', 'Fix the parser', { status: 'error', error: 'Rate limit reached\n  at request (sdk.js:12)' }),
    agent('t-cut', 'Build the preview release', { status: 'done' }, { state: 'interrupted', for: 'The build', reason: 'session-ended', at: AT + 30_000 }),
    agent('t-bare', 'Check the docs', { status: 'error', error: null }),
    agent('t-done', 'Read the tests', { status: 'done' })
  ] } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=delegation-activity]')!.click();
  flushSync();
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=delegation-agent]')];
  const cause = (row: HTMLElement) => row.querySelector('[data-testid=delegation-agent-cause]')?.textContent ?? null;
  // Work that ended without reporting back is a stop, the word Activity uses for it; an error is a failure.
  expect(rows.map((row) => row.dataset.state)).toEqual(['failed', 'stopped', 'failed', 'done']);
  expect(document.querySelector('[data-testid=delegation-progress]')?.textContent).toBe('1 done, 2 failed, 1 stopped');
  // One line: the error's first line, never the trace under it.
  expect(cause(rows[0]!)).toBe('Rate limit reached');
  // The words Activity uses for the same interrupted thread.
  expect(cause(rows[1]!)).toBe('The build ended without reporting back: the agent was stopped');
  expect(cause(rows[2]!)).toBe('Failed');
  expect(cause(rows[3]!)).toBeNull();
  // The cause is the row's own second line, not a child of the name's column, and its tooltip holds the whole text.
  const stopped = rows[1]!.querySelector<HTMLElement>('[data-testid=delegation-agent-cause]')!;
  expect(stopped.parentElement).toBe(rows[1]);
  expect(stopped.title).toBe('The build ended without reporting back: the agent was stopped');
  // Its danger mark is the family's icon size, not smaller than the spinner.
  expect(rows[0]!.querySelector<HTMLElement>('.fail')!.style.getPropertyValue('--fail')).toBe('14px');
  rows[0]!.click();
  expect(open).toHaveBeenCalledWith('t-error');
});

test('a right-to-left title takes its own direction, so a cut keeps its start and the ellipsis lands at its end', () => {
  const store = { pendingQuestions: [], pendingPermissions: [], subagentQuestions: () => [], modelOf: () => null, open: vi.fn() } as unknown as Store;
  running = mount(DelegationActivity, { target: document.body, props: { store, agents: [agent('t-rtl', 'مراجعة شاملة للتحليل اللغوي', { status: 'done' })] } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=delegation-activity]')!.click();
  flushSync();
  const name = document.querySelector<HTMLElement>('[data-testid=delegation-agent] .name')!;
  expect(name.textContent).toBe('مراجعة شاملة للتحليل اللغوي');
  expect(name.dir).toBe('auto');
});

test('a cause reads on two lines across the row at a 390 px phone and on a desktop, then ends on a word: no one-line rule and no narrow column hold it', async () => {
  // jsdom applies no component CSS: read the rules as Svelte compiles them, for the row and the run's card.
  const { compile } = await import('svelte/compiler');
  const { readFileSync } = await import('node:fs');
  const rules = (file: string) => {
    const source = readFileSync(`${import.meta.dirname}/${file}`, 'utf8').replace(/<script lang="ts">[\s\S]*?<\/script>/, '<script></script>');
    return compile(source, { filename: file, cssHash: () => 'c' }).css?.code ?? '';
  };
  for (const file of ['DelegationActivity.svelte', 'ActivityCard.svelte']) {
    const css = rules(file);
    // Every rule for the cause, at every width (the phone's media block included): two lines, wrapping, never one.
    const causes = [...css.matchAll(/\.cause\.c \{([^}]*)\}/g)].map((match) => match[1]!);
    expect(causes.length, file).toBeGreaterThan(0);
    expect(causes[0], file).toContain('white-space: normal');
    expect(causes[0], file).toContain('line-clamp: 2');
    for (const rule of causes) expect(rule, file).not.toMatch(/nowrap|line-clamp: 1|text-overflow/);
  }
  // A subagent's row: the cause spans the name, state and time columns on its own line, the width a 390 px
  // phone gives the whole row, rather than the name's column beside the state and the time.
  const css = rules('DelegationActivity.svelte');
  expect(css.match(/\.agent\.c \{([^}]*)\}/)?.[1]).toContain('display: grid');
  expect(css.match(/\.cause\.c \{([^}]*)\}/)?.[1]).toContain('grid-column: 2 / -1');
  const store = { pendingQuestions: [], pendingPermissions: [], subagentQuestions: () => [], modelOf: () => null, open: async () => undefined } as unknown as Store;
  running = mount(DelegationActivity, { target: document.body, props: { store, agents: [
    agent('t-cut', 'Build the preview release', { status: 'done' }, { state: 'interrupted', for: 'Release build', reason: 'session-ended', at: AT + 30_000 })
  ] } });
  flushSync();
  const cause = document.querySelector<HTMLElement>('[data-testid=delegation-agent-cause]')!;
  expect(cause.classList.contains('cause')).toBe(true);
  expect(cause.closest('.name, .words')).toBeNull();
  expect(cause.textContent).toBe('Release build ended without reporting back: the agent was stopped');
});

test('a subagent row names its model and reasoning level, as the dock and the panel do', () => {
  const store = {
    pendingQuestions: [], pendingPermissions: [], subagentQuestions: () => [], open: async () => undefined,
    modelOf: () => ({ name: 'Echo', effort: { default: 'medium', levels: [{ id: 'medium', label: 'Medium' }, { id: 'high', label: 'High' }] } })
  } as unknown as Store;
  const child = agent('t-run', 'Foot child', { status: 'running', finishedAt: null, execution: { providerId: 'claude', model: 'echo', effort: 'high' } } as Partial<Turn>);
  running = mount(DelegationActivity, { target: document.body, props: { store, agents: [child, agent('t-plain', 'No level', { status: 'done' })] } });
  flushSync();
  document.querySelector<HTMLButtonElement>('[data-testid=delegation-activity]')!.click();
  flushSync();
  const rows = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=delegation-agent]')];
  expect(rows[0]!.querySelector('[data-testid=delegation-agent-model]')?.textContent).toBe('Echo');
  expect(rows[0]!.querySelector('[data-testid=delegation-agent-effort]')?.textContent).toBe('High');
  // The chip says what it is, so the model and the level beside it read apart.
  expect(rows[0]!.querySelector<HTMLElement>('[data-testid=delegation-agent-effort]')?.title).toBe('Reasoning level: High');
  // Without a level of its own, the model's default reads, as in the dock.
  expect(rows[1]!.querySelector('[data-testid=delegation-agent-effort]')?.textContent).toBe('Medium');
});

test('unfolded at the bottom of the chat, the card scrolls the chat so its rows show above the message box', () => {
  const frames: FrameRequestCallback[] = [];
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => frames.push(callback));
  vi.stubGlobal('cancelAnimationFrame', () => { frames.length = 0; });
  try {
    const store = { pendingQuestions: [], pendingPermissions: [], subagentQuestions: () => [], modelOf: () => null } as unknown as Store;
    const chat = document.createElement('div');
    chat.style.overflowY = 'auto';
    document.body.append(chat);
    running = mount(DelegationActivity, { target: chat, props: { store, agents: ['a', 'b', 'c', 'd', 'e', 'f'].map((id) => agent(`t-${id}`, `Child ${id}`, { status: 'done' })) } });
    flushSync();
    // The card's head sits at the chat's foot: its rows open 180 px under the edge.
    chat.getBoundingClientRect = () => new DOMRect(0, 0, 400, 300);
    const card = document.querySelector<HTMLElement>('[data-testid=delegation-activity]')!;
    card.parentElement!.getBoundingClientRect = () => new DOMRect(0, 260 - chat.scrollTop, 400, 220);
    chat.scrollTo = ((options: ScrollToOptions) => { chat.scrollTop = options.top ?? 0; }) as typeof chat.scrollTo;
    card.click();
    flushSync();
    for (const callback of frames.splice(0)) callback(performance.now());
    expect(chat.scrollTop).toBe(180);
  } finally { vi.unstubAllGlobals(); }
});
