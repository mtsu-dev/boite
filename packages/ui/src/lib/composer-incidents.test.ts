import { expect, test, vi } from 'vitest';
import type { Incident } from '@boite/contracts';
import type { Store } from './store.svelte';
import { ComposerIncidents, incidentRows } from './composer-incidents.svelte';
import { insertMention, mentionQueryAt } from './incidents';

const agent = { kind: 'agent' as const, label: 'Test agent', threadId: 't-1' };

function incident(id: number, patch: Partial<Incident> = {}): Incident {
  return {
    id, projectId: 'p-a' as Incident['projectId'], threadId: 't-1' as Incident['threadId'], title: `Incident ${id}`, body: '', status: 'open', priority: 'P2', tags: [],
    machine: 'test-machine', reporter: agent, assignee: null, resolution: null, reports: 1, createdAt: id, updatedAt: id, resolvedAt: null, history: [], ...patch
  };
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

test('the ! menu reads the thread once per opening, active incidents only, and narrows on digits without a call', async () => {
  const call = vi.fn(async () => ({ incidents: [incident(3), incident(12, { priority: 'P0' }), incident(14)], counts: { open: 3, in_progress: 0, resolved: 0 } }));
  const client = { call } as unknown as Store['client'];
  const menu = new ComposerIncidents();
  menu.follow(true, 't-1', client);
  menu.follow(true, 't-1', client);
  await flush();
  expect(call).toHaveBeenCalledTimes(1);
  expect(call).toHaveBeenCalledWith('incidents.list', { threadId: 't-1', status: ['open', 'in_progress'] });
  expect(menu.read).toBe(true);
  expect(menu.rows('', 'p-a').map((row) => row.label)).toEqual(['!12', '!14', '!3']);
  expect(menu.rows('1', 'p-a').map((row) => row.id)).toEqual(['12', '14']);
  // Another project's list never shows.
  expect(menu.rows('', 'p-other')).toEqual([]);
  // Shut, then opened again: read afresh.
  menu.follow(false, 't-1', client);
  expect(menu.list).toEqual([]);
  menu.follow(true, 't-1', client);
  await flush();
  expect(call).toHaveBeenCalledTimes(2);
});

test('an answer for a thread the menu left is dropped', async () => {
  let answer: (value: unknown) => void = () => {};
  const call = vi.fn(() => new Promise((resolve) => (answer = resolve)));
  const client = { call } as unknown as Store['client'];
  const menu = new ComposerIncidents();
  menu.follow(true, 't-1', client);
  menu.follow(false, null, client);
  answer({ incidents: [incident(1)], counts: { open: 1, in_progress: 0, resolved: 0 } });
  await flush();
  expect(menu.list).toEqual([]);
});

test('a row writes its number in place of the ! word', () => {
  expect(incidentRows([incident(7, { priority: 'P1', title: 'Door stuck' })])).toEqual([{ id: '7', kind: 'command', label: '!7', hint: 'P1', description: 'Door stuck' }]);
  const text = 'see !1 please';
  const query = mentionQueryAt(text, 6)!;
  expect(query).toEqual({ start: 4, query: '1' });
  expect(insertMention(text, query.start, 6, 12)).toEqual({ text: 'see !12 please', caret: 8 });
});
