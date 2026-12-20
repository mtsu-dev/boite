import { experimentRefusal, featureRuns, type PanelAppsRpcMethods, type PanelAppSummary } from '@boite/contracts';
import type { Core } from './core.ts';
import { refused } from './errors.ts';

const methods = [
  'panelApps.list', 'panelApps.read', 'panelApps.create', 'panelApps.open', 'panelApps.update',
  'panelApps.restore', 'panelApps.save', 'panelApps.pin', 'panelApps.request', 'panelApps.allow',
  'panelApps.revoke', 'panelApps.remove',
] as const satisfies readonly (keyof PanelAppsRpcMethods)[];

export function registerPanelApps(core: Core): () => void {
  if ((typeof __BOITE_HAS_PANEL_APPS__ === 'undefined' || __BOITE_HAS_PANEL_APPS__) && featureRuns('panel-apps', core.version)) {
    return (require('./panel-app-store.ts') as typeof import('./panel-app-store.ts')).register(core);
  }
  for (const method of methods) core.router.register(method, () => {
    throw refused(experimentRefusal('panel-apps', core.version) ?? 'Panel apps are unavailable', { feature: 'panel-apps' });
  });
  return () => {};
}

/** Prompt construction reads only the index, never source snapshots, state or code. */
export function maintainedApps(core: Core, threadId: string): PanelAppSummary[] {
  if (!core.settings.get().panelApps) return [];
  const rows = core.journal.getSetting('panel-apps') as PanelAppSummary[] | null;
  if (!rows) return [];
  const thread = core.journal.getThread(threadId);
  return rows.filter(app => app.threadId === threadId && app.projectId === thread?.projectId);
}
