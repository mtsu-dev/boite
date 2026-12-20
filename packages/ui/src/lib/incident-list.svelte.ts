import type { Store } from './store.svelte';
import { participation, upsertIncident, type Incident } from './incidents';

/** One subscription per machine, even on the page spanning all its projects. */
export class IncidentList {
  items = $state.raw<Incident[]>([]);
  phase = $state<'loading' | 'ready' | 'failed'>('loading');
  reload = $state(0);

  constructor(store: Store, projectId: string | null, agentThread?: string) {
    // Activity changes the project objects frequently. Only a change of membership needs new reads.
    const membership = $derived(projectId === null
      ? JSON.stringify(store.projects.map(project => project.id).sort())
      : JSON.stringify([projectId]));

    $effect(() => {
      void this.reload;
      const client = store.client;
      const projects: string[] = JSON.parse(membership);
      this.items = [];
      this.phase = 'loading';
      if (!client) return;
      let disposed = false;
      const reachable = new Set(projects);
      const accepts = (row: Incident) => !agentThread || participation(row, agentThread) !== null;
      const off = client.on('incidents.changed', ({ incident }) => {
        if (reachable.has(incident.projectId) && accepts(incident)) this.put(incident);
      });

      const read = async (id: string) => {
        const scope = agentThread ? { projectId: id, threadId: agentThread, participated: true } : { projectId: id };
        const items: Incident[] = [];
        let beforeId = 0;
        for (;;) {
          const result = await client.call('incidents.list', { ...scope, beforeId });
          if (disposed) return;
          for (const row of result.incidents) if (row.projectId === id && accepts(row)) items.push(row);
          if (!result.nextBeforeId || result.nextBeforeId === beforeId) break;
          beforeId = result.nextBeforeId;
        }
        // Merge changes received during this project's paginated read, including action replies.
        if (!items.length) return;
        const changes = this.items.filter(row => row.projectId === id);
        this.items = [...this.items.filter(row => row.projectId !== id), ...changes.reduce(upsertIncident, items)];
      };

      // Bound the concurrent reads per connection. A failed project must not hide its neighbours.
      let failed = false;
      const pending = projects.values();
      const worker = async () => {
        while (!disposed) {
          const next = pending.next();
          if (next.done) return;
          try {
            await read(next.value);
          } catch (error) {
            if (disposed) return;
            if (!failed) store.reportError(error);
            failed = true;
          }
        }
      };
      void Promise.all(Array.from({ length: Math.min(4, projects.length) }, worker)).then(() => {
        if (!disposed) this.phase = failed ? 'failed' : 'ready';
      });
      return () => { disposed = true; off(); };
    });
  }

  put(incident: Incident): void {
    this.items = upsertIncident(this.items, incident);
  }
}
