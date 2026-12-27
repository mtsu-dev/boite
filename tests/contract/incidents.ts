import type { Scenario } from './scenarios.ts';

export const INCIDENT_SCENARIOS: Record<string, Scenario> = {
  'project incidents group repeated reports and retain the resolution in the project list': async env => {
    const { id: projectId } = await env.call('projects.add', { path: await env.newFolder(), name: 'incidents' });
    const before = await env.call('settings.get', {});
    try {
      await env.call('settings.set', { incidents: true });
      const first = await env.call('incidents.create', { projectId, title: 'Build timed out' });
      const incidentId = first.incident.id;
      const again = await env.call('incidents.create', { projectId, title: 'Build  timed OUT' });
      if (first.duplicate || !again.duplicate || again.incident.id !== incidentId || again.incident.reports !== 2) {
        throw new Error('an open incident should receive both reports');
      }
      const resolution = 'Fixed the build timeout.';
      await env.call('incidents.update', { projectId, incidentId, status: 'resolved', resolution });
      const { incidents, counts } = await env.call('incidents.list', { projectId, ids: [incidentId] });
      const [row] = incidents;
      if (counts.resolved !== 1 || incidents.length !== 1 || row?.id !== incidentId || row.status !== 'resolved'
        || row.resolution?.text !== resolution || row.resolution.by.kind !== 'owner') {
        throw new Error('the project list should identify the resolved incident, its author and explanation');
      }
    } finally {
      await env.call('settings.set', { incidents: before.incidents ?? false });
    }
  },
  'an incident waits for the pull request that fixes it, and an answer of incidents.fix says nothing else': async env => {
    const { id: projectId } = await env.call('projects.add', { path: await env.newFolder(), name: 'fixes' });
    const before = await env.call('settings.get', {});
    try {
      await env.call('settings.set', { incidents: true });
      const { incident } = await env.call('incidents.create', { projectId, title: 'Build timed out' });
      const url = 'https://github.com/o/r/pull/1';
      const fixing = await env.call('incidents.fix', { projectId, incidentId: incident.id, url });
      const [row] = (await env.call('incidents.list', { projectId, ids: [incident.id] })).incidents;
      if (fixing.closed || fixing.url !== url || row?.fix?.url !== url || row.status !== 'open') {
        throw new Error('an open incident should name the pull request it waits for');
      }
    } finally {
      await env.call('settings.set', { incidents: before.incidents ?? false });
    }
  },
};
