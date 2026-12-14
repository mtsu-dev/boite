import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { AGENT_MORNING_NAME, AGENT_MORNING_PROMPT, type AgentRoutine } from '@boite/contracts';
import type { AgentsView } from '../../lib/agents.svelte';
import { routineName } from '../../lib/schedule';
import { strings } from '../../lib/strings';
import RoutineCard from './RoutineCard.svelte';

let view: ReturnType<typeof mount> | null = null;
afterEach(() => { if (view) void unmount(view); view = null; document.body.innerHTML = ''; });

const morning = {
  id: 'routine-morning', revision: 1, createdAt: 1, updatedAt: 1, agentId: 'agent-1', name: AGENT_MORNING_NAME, prompt: AGENT_MORNING_PROMPT,
  schedule: { kind: 'daily', time: '09:00', timezone: 'UTC' }, enabled: true, check: null, nextAt: null, lastTurnId: null, lastScheduledAt: null, lastOutcome: null, builtin: 'morning',
} as AgentRoutine;
const stub = { snapshot: { profiles: [], status: [] }, store: { owner: true }, pending: false } as unknown as AgentsView;

test('the morning brief Boite gives reads as a description for the user, never the prompt written for the mochi', () => {
  for (const compact of [false, true]) {
    view = mount(RoutineCard, { target: document.body, props: { view: stub, routine: morning, compact } });
    flushSync();
    const text = document.body.textContent ?? '';
    expect(text).toContain(strings.agents.writes.morningName);
    expect(text).not.toContain('[quiet]');
    expect(text).not.toContain('boite threads');
    expect(document.querySelector('[title*="[quiet]"]')).toBeNull();
    void unmount(view); view = null; document.body.innerHTML = '';
  }
});

test('a routine named after its first words keeps its whole instruction a hover away, in the row and on the card', () => {
  const prompt = 'Check the inbox every day and summarize new mail in three lines, then flag what needs an answer today.';
  const routine = { ...morning, id: 'routine-inbox', builtin: undefined, name: routineName(prompt), prompt } as AgentRoutine;
  for (const compact of [false, true]) {
    view = mount(RoutineCard, { target: document.body, props: { view: stub, routine, compact } });
    flushSync();
    expect(document.querySelector(`[title="${prompt}"]`)).not.toBeNull();
    void unmount(view); view = null; document.body.innerHTML = '';
  }
});

test('a paused or archived mochi\'s routine reads as stopped, not as its next run', () => {
  const live = { ...morning, nextAt: Date.UTC(2030, 0, 2, 9) } as AgentRoutine;
  for (const status of ['paused', 'archived'] as const) {
    for (const compact of [false, true]) {
      const paused = { ...stub, snapshot: { profiles: [{ id: 'agent-1', status }], status: [] } } as unknown as AgentsView;
      view = mount(RoutineCard, { target: document.body, props: { view: paused, routine: live, compact } });
      flushSync();
      const state = document.querySelector<HTMLElement>(compact ? '.desk-routine-when' : '.routine-state')!;
      expect(state.dataset.state).toBe('paused');
      expect(state.textContent).toBe(strings.agents.state[status]);
      void unmount(view); view = null; document.body.innerHTML = '';
    }
  }
});
