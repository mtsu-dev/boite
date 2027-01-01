import { featureRuns, type PanelAppSummary } from '@boite/contracts';
import { untrack } from 'svelte';
import type { Client } from './client';
import { rightPanel } from './right-panel.svelte';
import type { Store } from './store.svelte';
import { ownsPanelKey } from './thread-rows';

export function panelAppsEnabled(store: Store): boolean {
  return store.settings?.panelApps === true && featureRuns('panel-apps', store.core?.version);
}

/** Removing a pinned app or switching off the experiment also closes background tabs on this machine. */
function closeApps(store: Store, removed?: { projectId?: string; id: string }): void {
  for (const [key, state] of Object.entries(rightPanel.threads)) {
    if (!ownsPanelKey(store.machineId, key)) continue;
    for (const tab of state.surfaces) {
      if (tab.kind !== 'app' || (removed && (tab.projectId !== removed.projectId || tab.appId !== removed.id))) continue;
      rightPanel.for(key).close(tab.id);
    }
  }
}

/** Open requests reach the viewing thread even when the panel is not mounted. */
export function watchPanelApps(store: Store, client: Client): () => void {
  const off = client.on('panelApps.changed', (event) => {
    if (client !== store.client) return;
    if (event.change === 'remove') closeApps(store, event);
    if (event.change === 'open' && panelAppsEnabled(store)) {
      rightPanel.for(store.threadKey(event.threadId)).openApp(event.id, event.projectId);
    }
  });
  const stop = $effect.root(() => {
    const disabled = $derived(!!store.core && !!store.settings && !panelAppsEnabled(store));
    $effect(() => {
      if (disabled) untrack(() => closeApps(store));
    });
  });
  return () => { off(); stop(); };
}

/** Only summaries go into the launcher. Never fetch the HTML of a background tab. */
export function panelAppList(current: () => Store) {
  let items = $state.raw<PanelAppSummary[]>([]);
  const threadId = $derived(current().openThread?.id);
  /** Nothing for a mochi: its conversation is in no project, and its apps name none. */
  const projectId = $derived(current().openThread?.projectId ?? undefined);
  const enabled = $derived(panelAppsEnabled(current()) && !current().openThread?.archived && !current().openProject?.archived);
  $effect(() => {
    const store = current();
    const client = store.client;
    const thread = threadId;
    const project = projectId;
    void store.returns;
    items = [];
    if (!enabled || !thread || !client || store.connection !== 'ready') return;
    const panel = rightPanel.for(store.threadKey(thread));
    let revision = 0;
    const refresh = async () => {
      const read = ++revision;
      try {
        const list = await client.call('panelApps.list', { threadId: thread });
        if (read !== revision || client !== store.client) return;
        items = list.filter(app => app.projectId === project && (app.pinned || app.threadId === thread));
        // Reconcile restored tabs and pins revoked from another conversation.
        for (const tab of panel.surfaces) {
          if (tab.kind !== 'app') continue;
          const app = items.find(one => one.id === tab.appId && one.projectId === tab.projectId);
          if (!app) panel.close(tab.id);
          else panel.update(tab.id, { title: app.name });
        }
      } catch (error) {
        if (read === revision && client === store.client) store.reportError(error);
      }
    };
    const off = client.on('panelApps.changed', event => {
      if (event.projectId === project && event.change !== 'data') void refresh();
    });
    void refresh();
    return () => { ++revision; off(); };
  });

  function open(id: string): void {
    const store = current();
    const client = store.client;
    if (!enabled || !client || !threadId || !items.some(app => app.id === id)) return;
    // The core announces the open to all clients, including this one.
    void client.call('panelApps.open', { threadId, id }).catch(error => {
      if (client === store.client) store.reportError(error);
    });
  }

  return { get items() { return items; }, get enabled() { return enabled; }, open };
}
