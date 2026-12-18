import { beforeEach, expect, test, vi } from 'vitest';
import type { Incident } from '@boite/contracts';

const on = new Set<string>();
vi.mock('./experiments', async (original) => ({ ...(await original<typeof import('./experiments')>()), isExperimentEnabled: (id: string) => on.has(id) }));

const { PANEL_STORAGE_KEY, RightPanelStore } = await import('./right-panel.svelte');
const { upsertIncident } = await import('./incidents');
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

test('a !123 link opens the incidents tab on that fiche, and nothing while the experiment is off', () => {
  const bound = new RightPanelStore().for('t-1');
  expect(bound.openIncident(12)).toBeNull();
  expect(bound.active).toBeNull();
  on.add('incidents');
  expect(bound.openIncident(12)?.incidentId).toBe(12);
  expect(bound.active?.kind).toBe('incidents');
  // One tab: a second link moves it, the list drops the fiche.
  bound.openIncident(3);
  expect(bound.state.surfaces.filter((surface) => surface.kind === 'incidents')).toHaveLength(1);
  expect(bound.active?.incidentId).toBe(3);
  expect(bound.openIncidents()?.incidentId).toBeUndefined();
  expect(bound.openIncident(0)).toBeNull();
});

test('a stored incidents tab comes back on its fiche, and is dropped once the experiment is off', () => {
  on.add('incidents');
  new RightPanelStore().for('t-1').openIncident(7);
  expect(new RightPanelStore().for('t-1').active?.incidentId).toBe(7);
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
  const plain = new FakeClient({ delayMs: 0 });
  await plain.connect();
  await expect(plain.call('incidents.list', { threadId: 't-trace' as Incident['threadId'] & string })).rejects.toThrow(/incidents are off/);
  client.close();
  plain.close();
});
