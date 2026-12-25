import { expect, test } from 'vitest';
import type { Project, ThreadSummary } from '@boite/contracts';
import type { Store } from './store.svelte';
import { canMoveToMachine } from './thread-machine-move.svelte';

// A Drafts conversation offered Move to another machine, whose picker then said only that it had no project to move.
test('a Drafts conversation is not offered a move to another machine; a project one is', () => {
  const projects = [{ id: 'p-drafts', kind: 'drafts' }, { id: 'p-app' }] as Project[];
  const store = { principal: 'owner', core: { features: { threadMachineMove: true } }, group: {}, projects } as unknown as Store;
  const thread = (projectId: string) => ({ id: 't', projectId, parentThreadId: null, agentSessionId: null, archived: false, incognito: false }) as unknown as ThreadSummary;
  expect(canMoveToMachine(store, thread('p-app'))).toBe(true);
  expect(canMoveToMachine(store, thread('p-drafts'))).toBe(false);
  // The notice of a move that failed asks this too: a mochi goes from its own page.
  expect(canMoveToMachine(store, { ...thread('p-app'), agentSessionId: 'mochi' })).toBe(false);
});
