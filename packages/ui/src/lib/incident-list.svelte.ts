import type { Store } from './store.svelte';
import { participation, upsertIncident, type Incident } from './incidents';

/** One subscription per machine, even on the page spanning all its projects. */
export class IncidentList {
  items = $state.raw<Incident[]>([]);
  phase = $state<'loading' | 'ready' | 'failed'>('loading');
  retry?: () => void;

  get enabled(): boolean {
    return this.projectId !== null || (this.store.connection === 'ready' && this.store.settings?.incidents === true);
  }

  get projects() {
    return this.store.projects.filter(project => this.projectId === null
      ? !project.archived && project.kind !== 'drafts'
      : project.id === this.projectId);
  }

  constructor(private store: Store, private projectId: string | null, agentThread?: string) {
    // Replacing unrelated settings or refreshing activity must not restart the subscription.
    const enabled = $derived(this.enabled);
    const membership = $derived(projectId === null
      ? JSON.stringify(this.projects.map(project => project.id).sort())
      : JSON.stringify([projectId]));

    $effect(() => {
      const client = enabled ? store.client : null;
      this.items = [];
      this.phase = 'loading';
      if (!client) return;
      const projects: string[] = JSON.parse(membership);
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
      const load = async (ids: string[]) => {
        this.retry = undefined;
        this.phase = 'loading';
        const failed: string[] = [];
        const pending = ids.values();
        const worker = async () => {
          while (!disposed) {
            const next = pending.next();
            if (next.done) return;
            try {
              await read(next.value);
            } catch (error) {
              if (disposed) return;
              if (!failed.length) store.reportError(error);
              failed.push(next.value);
            }
          }
        };
        await Promise.all(Array.from({ length: Math.min(4, ids.length) }, worker));
        if (disposed) return;
        if (failed.length) this.retry = () => { void load(failed); };
        this.phase = failed.length ? 'failed' : 'ready';
      };
      void load(projects);
      return () => { disposed = true; this.retry = undefined; off(); };
    });
  }

  put(incident: Incident): void {
    this.items = upsertIncident(this.items, incident);
  }
}
