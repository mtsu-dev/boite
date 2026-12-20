import { projectName } from './format';
import { IncidentList } from './incident-list.svelte';
import type { Incident } from './incidents';
import type { Store } from './store.svelte';
import { workspace, type Machine } from './workspace.svelte';

interface Feed {
  machine: Machine;
  list: IncidentList;
}

export interface IncidentSource extends Feed {
  id: string;
  projectId: string;
  name: string;
}

export type IncidentRow = Incident & { source: IncidentSource };

/** Project numbers are local. Keep the owner with each row through filtering, sorting and actions. */
export class IncidentBoard {
  feeds = $state.raw<Feed[]>([]);
  sources = $derived(this.feeds.flatMap(feed => this.projects(feed)));
  rows = $derived.by(() => {
    const sources = new Map(this.sources.map(source => [source.id, source]));
    const rows: IncidentRow[] = [];
    for (const { machine, list } of this.feeds) {
      for (const item of list.items) {
        const source = sources.get(sourceId(machine, item.projectId));
        if (source) rows.push({ ...item, source });
      }
    }
    return rows;
  });
  loading = $derived(this.feeds.some(feed => feed.list.phase === 'loading'));
  failed = $derived(this.feeds.filter(feed => feed.list.phase === 'failed'));

  constructor(store: Store, private projectId: string | null) {
    $effect(() => {
      const machines = workspace.machinesOr(store).filter(({ store: owner }) =>
        projectId === null ? owner.connection === 'ready' && owner.settings?.incidents === true : owner === store
      );
      this.feeds = machines.map(machine => ({ machine, list: new IncidentList(machine.store, projectId) }));
    });
  }

  private projects(feed: Feed): IncidentSource[] {
    const { machine } = feed;
    return machine.store.projects
      .filter(project => this.projectId === null || project.id === this.projectId)
      .map(project => ({
        ...feed,
        id: sourceId(machine, project.id),
        projectId: project.id,
        name: this.feeds.length > 1 ? `${projectName(project)} (${machine.label})` : projectName(project)
      }));
  }
}

function sourceId(machine: Machine, projectId: string): string {
  return JSON.stringify([machine.id, projectId]);
}
