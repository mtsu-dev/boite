import type { PanelAppSummary } from '@boite/contracts';
import type { Journal } from '../journal.ts';

/** A final conversation erase also removes its private apps, even on a Release core. */
export function erasePanelApp(journal: Journal, app: PanelAppSummary): void {
  for (let v = 1; v <= app.version; v++) journal.deleteSetting(`panel-code:${app.id}:${v}`);
  journal.deleteSetting(`panel-state:${app.id}`);
  journal.deleteSetting(`panel-sources:${app.id}`);
}

export function eraseThreadApps(journal: Journal, threads: string[]): void {
  const rows = journal.getSetting('panel-apps') as PanelAppSummary[] | undefined;
  if (!rows?.length) return;
  const removed = new Set(threads);
  const keep = rows.filter(app => !removed.has(app.threadId));
  if (keep.length === rows.length) return;
  for (const app of rows) if (removed.has(app.threadId)) erasePanelApp(journal, app);
  journal.setSetting('panel-apps', keep);
}
