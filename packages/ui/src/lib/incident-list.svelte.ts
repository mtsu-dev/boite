import type { Store } from './store.svelte';
import { participation, upsertIncident, type Incident } from './incidents';

/** One subscription for the lifetime of a mounted page or thread panel. */
export class IncidentList {
  items = $state.raw<Incident[]>([]);
  phase = $state<'loading' | 'ready' | 'failed'>('loading');
  reload = $state(0);

  constructor(store: Store, projectId: string, agentThread?: string) {
    $effect(() => {
      void this.reload;
      const client = store.client;
      if (!client || !projectId) return;
      this.phase = 'loading';
      let disposed = false;
      const events = new Map<number, Incident>();
      const off = client.on('incidents.changed', ({ incident }) => {
        if (incident.projectId !== projectId || (agentThread && !participation(incident, agentThread))) return;
        if (this.phase === 'loading' && (events.get(incident.id)?.updatedAt ?? 0) <= incident.updatedAt) {
          events.set(incident.id, incident);
        }
        this.items = upsertIncident(this.items, incident);
      });
      const read = async () => {
        const scope = agentThread ? { projectId, threadId: agentThread, participated: true } : { projectId };
        const items: Incident[] = [];
        let beforeId = 0;
        for (;;) {
          const result = await client.call('incidents.list', { ...scope, beforeId });
          if (disposed) return;
          items.push(...result.incidents.filter(row => row.projectId === projectId && (!agentThread || participation(row, agentThread))));
          if (!result.nextBeforeId || result.nextBeforeId === beforeId) break;
          beforeId = result.nextBeforeId;
        }
        // Keep changes received while the initial snapshot was in flight.
        this.items = [...events.values()].reduce(upsertIncident, items);
        this.phase = 'ready';
      };
      void read().catch(error => {
        if (disposed) return;
        this.phase = 'failed';
        store.reportError(error);
      });
      return () => { disposed = true; off(); };
    });
  }
}
