import { beforeEach, expect, test, vi } from 'vitest';
import { incidentWindow, INCIDENT_LIST_MAX, type Incident } from '@boite/contracts';

const on = new Set<string>();
vi.mock('./experiments', async (original) => ({ ...(await original<typeof import('./experiments')>()), isExperimentEnabled: (id: string) => on.has(id) }));

const { PANEL_STORAGE_KEY, RightPanelStore } = await import('./right-panel.svelte');
const { upsertIncident, participation } = await import('./incidents');
const { FakeClient } = await import('./fake-client');

function incident(id: number, updatedAt: number, title = `Incident ${id}`): Incident {
  return {
    id, projectId: 'p-a' as Incident['projectId'], threadId: null, title, body: '', status: 'open', priority: 'P2', tags: [], machine: 'test-machine',
    reporter: { kind: 'owner', label: 'Owner' }, assignee: null, resolution: null, reports: 1, createdAt: 1, updatedAt, resolvedAt: null, history: []
  };
}

beforeEach(() => {
  on.clear();
  window.localStorage.clear();
});

test('the panel keeps creations and resolutions by this thread, even after reopening', () => {
  const agent = { kind: 'agent' as const, label: 'Build', threadId: 't-1' };
  const other = { ...agent, threadId: 't-2' };
  const row = { ...incident(1, 1), threadId: 't-1', assignee: agent };
  expect(participation(row, 't-1')).toBeNull();
  expect(participation({ ...row, reporter: other }, 't-1')).toBeNull();
  expect(participation({ ...row, reporter: agent }, 't-1')).toBe('created');
  expect(participation({ ...row, history: [{ actor: agent, at: 2, action: 'reported-again' }, { actor: agent, at: 3, action: 'note' }] }, 't-1')).toBeNull();
  const fixed = { ...row, resolution: { by: agent, text: 'Changed the path', at: 3 } };
  expect(participation(fixed, 't-1')).toBe('resolved');
  expect(participation({ ...fixed, reporter: agent }, 't-1')).toBe('both');
  expect(participation({ ...row, history: [{ actor: agent, at: 3, action: 'resolved' }, { actor: other, at: 4, action: 'reopened' }] }, 't-1')).toBe('resolved');
  expect(participation({ ...row, resolverThreadIds: ['t-1'] }, 't-1')).toBe('resolved');
});

test('the next page is stable across changes to priority and resolution time', () => {
  const rows = Array.from({ length: INCIDENT_LIST_MAX + 2 }, (_, index) => incident(index + 1, index));
  const first = incidentWindow(rows, 0);
  expect(first.nextBeforeId).toBe(3);
  expect(first.rows.length).toBe(INCIDENT_LIST_MAX);
  rows[0]!.priority = 'P0';
  rows[4]!.status = 'resolved';
  const rest = incidentWindow(rows.reverse(), first.nextBeforeId);
  expect(rest.rows.map(row => row.id)).toEqual([2, 1]);
  expect(rest.nextBeforeId).toBeUndefined();
});

test('the sidebar only opens when enabled', () => {
  const bound = new RightPanelStore().for('t-1');
  expect(bound.openIncidents()).toBeNull();
  on.add('incidents');
  expect(bound.openIncidents()?.kind).toBe('incidents');
});

test('a stored incidents tab comes back, and is dropped once the experiment is off', () => {
  on.add('incidents');
  new RightPanelStore().for('t-1').openIncidents();
  expect(new RightPanelStore().for('t-1').active?.kind).toBe('incidents');
  on.clear();
  const blob = window.localStorage.getItem(PANEL_STORAGE_KEY);
  window.localStorage.setItem(PANEL_STORAGE_KEY, blob!);
  expect(new RightPanelStore().for('t-1').state.surfaces.some((surface) => surface.kind === 'incidents')).toBe(false);
});

test('an incidents.changed replaces its incident, joins a new one, and never undoes a newer copy', () => {
  const list = [incident(1, 10), incident(2, 10)];
  expect(upsertIncident(list, incident(1, 20, 'Renamed')).map((one) => one.title)).toEqual(['Renamed', 'Incident 2']);
  expect(upsertIncident(list, incident(3, 5)).map((one) => one.id)).toEqual([1, 2, 3]);
  expect(upsertIncident([incident(1, 30, 'Newest')], incident(1, 20, 'Late event'))[0]!.title).toBe('Newest');
});

test('the incidents demo turns the setting on and gives the trace thread a register in every state', async () => {
  const client = new FakeClient({ delayMs: 0, incidentsDemo: true });
  await client.connect();
  const answer = await client.call('incidents.list', { threadId: 't-trace' as Incident['threadId'] & string });
  expect(answer.incidents.map((one) => one.status).sort()).toEqual(['in_progress', 'open', 'open', 'resolved']);
  expect(answer.incidents.every((one) => one.projectId === 'p-boite')).toBe(true);
  expect(answer.incidents.flatMap(row => participation(row, 't-trace') ? [row.id] : [])).toEqual([1, 4]);
  const panel = await client.call('incidents.list', { threadId: 't-trace', participated: true, beforeId: 0 });
  expect(panel.incidents.map(row => row.id)).toEqual([1, 4]);
  await expect(client.call('incidents.list', { threadId: 't-trace', projectId: 'other', participated: true })).rejects.toThrow(/cannot access/);
  const plain = new FakeClient({ delayMs: 0 });
  await plain.connect();
  await expect(plain.call('incidents.list', { threadId: 't-trace' as Incident['threadId'] & string })).rejects.toThrow(/incidents are off/);
  client.close();
  plain.close();
});
