import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import type { Incident } from '@boite/contracts';
import type { Store } from './store.svelte';

const opened: Array<{ key: string; id: number }> = [];
vi.mock('./right-panel.svelte', () => ({
  rightPanel: { for: (key: string) => ({ openIncident: (id: number) => { opened.push({ key, id }); return null; } }) }
}));

const { forgetIncidents, incidentLinks, noteIncident, resolveMentions } = await import('./incident-mentions.svelte');
const { mentionIds } = await import('./incidents');

const agent = { kind: 'agent' as const, label: 'Test agent', threadId: 't-1' };

function incident(id: number, patch: Partial<Incident> = {}): Incident {
  return {
    id, projectId: 'p-a' as Incident['projectId'], threadId: 't-1' as Incident['threadId'], title: `Incident ${id}`, body: '', status: 'open', priority: 'P2', tags: [],
    machine: 'test-machine', reporter: agent, assignee: null, resolution: null, reports: 1, createdAt: id, updatedAt: id, resolvedAt: null, history: [], ...patch
  };
}

/** A Store whose project holds incidents 1 and 2: every `incidents.list` is recorded. */
function fakeStore(held = [incident(1), incident(2, { status: 'resolved' })]) {
  const calls: Array<{ method: string; params: { threadId: string; ids?: number[] } }> = [];
  let heard: ((event: { incident: Incident }) => void) | null = null;
  const client = {
    call: vi.fn(async (method: string, params: { threadId: string; ids?: number[] }) => {
      calls.push({ method, params });
      return { incidents: held.filter((one) => params.ids?.includes(one.id)), counts: { open: 1, in_progress: 0, resolved: 1 } };
    }),
    on: vi.fn((_event: string, handler: (event: { incident: Incident }) => void) => { heard = handler; return () => { heard = null; }; })
  };
  const store = { client, threadKey: (id: string) => `m-test:${id}` } as unknown as Store;
  return { store, calls, emit: (one: Incident) => heard?.({ incident: one }) };
}

beforeEach(() => { opened.length = 0; });
afterEach(() => { forgetIncidents(); document.body.innerHTML = ''; });

test('mentionIds reads each number once and never inside a word or a URL', () => {
  expect(mentionIds('see !12 and (!3), again !12; not a!4 nor !5x nor https://x.test/!6')).toEqual([12, 3]);
  expect(mentionIds('no mention here')).toEqual([]);
});

test('every message of a thread asks in one call, by thread, and the answer is kept', async () => {
  const { store, calls } = fakeStore();
  const [one, two] = await Promise.all([resolveMentions(store, 't-1', [1, 9]), resolveMentions(store, 't-1', [2])]);
  expect(one.map((it) => it.id)).toEqual([1]);
  expect(two.map((it) => it.id)).toEqual([2]);
  expect(calls).toEqual([{ method: 'incidents.list', params: { threadId: 't-1', ids: [1, 9, 2] } }]);
  // Known and unknown numbers alike are not asked again.
  await resolveMentions(store, 't-1', [1, 2, 9]);
  expect(calls).toHaveLength(1);
  // Another thread reads in its own project: its own call.
  await resolveMentions(store, 't-2', [1]);
  expect(calls.map((call) => call.params.threadId)).toEqual(['t-1', 't-2']);
});

test('an incident the Store announces is read again where it was unknown, and the switch off forgets all', async () => {
  const { store, calls, emit } = fakeStore();
  await resolveMentions(store, 't-1', [3]);
  emit(incident(3));
  await resolveMentions(store, 't-1', [3]);
  expect(calls).toHaveLength(2);
  noteIncident(store, incident(3));
  forgetIncidents();
  await resolveMentions(store, 't-1', [1]);
  expect(calls).toHaveLength(3);
});

async function settle(): Promise<void> {
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 20));
}

test('only known numbers in text become links; code, links and unknown numbers stay text', async () => {
  const { store, calls } = fakeStore();
  const host = document.createElement('div');
  host.innerHTML = '<div class="paragraph"><p>Fixed !1, see !2 and !7.</p><pre><code>run !1</code></pre><p><code>!2</code> <a href="https://x.test">!1</a></p></div><p class="pending">!1 still writing</p>';
  document.body.append(host);
  const action = incidentLinks(host, { store, threadId: 't-1', on: true });
  await settle();
  const links = [...host.querySelectorAll<HTMLElement>('.incident-link')];
  expect(links.map((link) => [link.textContent, link.dataset.status])).toEqual([['!1', 'open'], ['!2', 'resolved']]);
  expect(host.querySelector('pre')!.textContent).toBe('run !1');
  expect(host.querySelector('a')!.textContent).toBe('!1');
  expect(host.querySelector('.pending')!.textContent).toBe('!1 still writing');
  expect(host.querySelector('p')!.textContent).toBe('Fixed !1, see !2 and !7.');
  expect(calls).toHaveLength(1);

  links[0]!.click();
  expect(opened).toEqual([{ key: 'm-test:t-1', id: 1 }]);

  // The switch going off puts the text back and drops what was read.
  action.update({ store, threadId: 't-1', on: false });
  expect(host.querySelectorAll('.incident-link')).toHaveLength(0);
  expect(host.querySelector('p')!.textContent).toBe('Fixed !1, see !2 and !7.');
  action.destroy();
});

test('with the switch off nothing is asked and nothing links', async () => {
  const { store, calls } = fakeStore();
  const host = document.createElement('div');
  host.innerHTML = '<div class="paragraph"><p>Fixed !1.</p></div>';
  const action = incidentLinks(host, { store, threadId: 't-1', on: false });
  await settle();
  expect(calls).toHaveLength(0);
  expect(host.querySelectorAll('.incident-link')).toHaveLength(0);
  action.destroy();
});
