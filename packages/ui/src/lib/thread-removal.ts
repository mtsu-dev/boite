import { tick } from 'svelte';
import { DEFAULT_THREAD_DELETION_RETENTION_DAYS, DEFAULT_THREAD_DONE_RETENTION_DAYS, transcriptPolicy, type Settings, type ThreadSummary } from '@boite/contracts';
import { archiveThread } from './archive';
import { confirm } from './confirm.svelte';
import { focusComposer } from './focus';
import { fill, strings } from './strings';
import type { Store } from './store.svelte';
import { undo } from './undo.svelte';
import { machineName, workspace } from './workspace.svelte';

/** A paired device has no list of deleted conversations: it names the machine whose Settings hold it. */
function restoreWhere(store: Store): string | null {
  if (store.owner) return null;
  const machine = workspace.machines.find((m) => m.store === store);
  return machine ? machineName(machine) : store.core?.hostname ?? strings.machines.local;
}

export function canDeleteThread(thread: ThreadSummary): boolean {
  return !thread.parentThreadId && !thread.agentSessionId;
}

export function doneDestination(settings: Settings | null): string {
  const s = strings.sidebar.goesTo;
  if (!settings) return strings.sidebar.doneThreads;
  const days = settings.threadDoneRetentionDays ?? DEFAULT_THREAD_DONE_RETENTION_DAYS;
  return days === 0 ? s.doneForever : days === 1 ? s.doneDay : fill(s.doneDays, { count: String(days) });
}

export function deletionRetention(settings: Settings) {
  const s = strings.sidebar;
  const { deletedCompactDays: compact, deletedEraseDays: erase } = transcriptPolicy(
    settings.transcriptStorage, settings.threadDeletionRetentionDays ?? DEFAULT_THREAD_DELETION_RETENTION_DAYS
  );
  const purge = erase === null ? s.deleteThreadForever : erase === 0 ? s.purgeNow
    : erase === 1 ? s.deleteThreadDay : fill(s.deleteThreadDays, { count: String(erase) });
  // Compaction ends restoration even when the archive stays readable for audits.
  const compactFirst = compact !== null && (erase === null || compact < erase);
  const limit = compactFirst
    ? compact === 0 ? s.undoUntilCleanup : compact === 1 ? s.restoreDay : fill(s.restoreDays, { count: String(compact) })
    : null;
  const restore = compactFirst ? compact : erase;
  return { line: limit ? `${limit} · ${purge}` : purge, nextCleanup: restore === 0, restore, erase };
}

function deletionExplanation({ restore, erase }: ReturnType<typeof deletionRetention>, machine: string | null): string {
  const s = strings.sidebar;
  const path = machine === null ? s.deleteThreadRestore : fill(s.deleteThreadRestoreDevice, { machine });
  if (restore === null) return fill(s.restoreAnytime, { path });
  if (erase === 0) return s.eraseAtCleanup;
  const recovery = restore === 0 ? s.undoBeforeCleanup : restore === 1 ? fill(s.restoreWithinDay, { path })
    : fill(s.restoreWithinDays, { count: String(restore), path });
  if (restore === erase) return recovery;
  const history = erase === null ? s.auditCopy : erase === 1 ? s.eraseHistoryDay : fill(s.eraseHistoryDays, { count: String(erase) });
  return `${recovery} ${history}`;
}

/** Explain the owning machine's retention before moving a conversation to Trash. */
export async function deleteThread(store: Store, thread: ThreadSummary): Promise<boolean> {
  if (!canDeleteThread(thread)) return false;
  let nextCleanup = false;
  if (!thread.incognito) {
    const generation = store.clientGeneration;
    let settings = store.settings;
    if (!settings && store.client) {
      try { settings = await store.client.call('settings.get', {}); }
      catch (error) {
        if (store.clientGeneration === generation) store.error = error instanceof Error ? error.message : String(error);
        return false;
      }
    }
    if (store.clientGeneration !== generation) return false;
    // Offline before the settings arrived: the retention is unknown, so say why nothing was deleted.
    if (!settings) { store.error = strings.connection.unavailable; return false; }
    const s = strings.sidebar, where = restoreWhere(store);
    const retention = deletionRetention(settings);
    nextCleanup = retention.nextCleanup;
    const choice = await confirm.choose({
      title: fill(s.deleteThreadTitle, { title: thread.title }),
      body: deletionExplanation(retention, where),
      confirmLabel: strings.common.delete, cancelLabel: strings.common.cancel, focusCancel: true,
      ...(thread.archived ? {} : { altLabel: s.archive }),
    });
    if (store.clientGeneration !== generation) return false;
    if (choice === 'alt') { await archiveThread(store, thread.id); return false; }
    if (choice !== 'confirm') return false;
    // A settings change from another device must not shorten the promised recovery window unnoticed.
    if (store.settings && deletionRetention(store.settings).line !== retention.line) return deleteThread(store, thread);
  }
  if (!(await store.removeThread(thread.id))) return false;
  // An incognito conversation is erased by the core: there is nothing to bring back.
  if (thread.incognito) { await tick(); focusComposer(); return true; }
  const where = restoreWhere(store);
  const toast = nextCleanup ? fill(strings.sidebar.cleanupToast, { title: thread.title })
    : where === null ? fill(strings.sidebar.deletedToast, { title: thread.title }) : fill(strings.sidebar.deletedToastDevice, { title: thread.title, machine: where });
  undo.offer(toast, async () => {
    if (!(await store.restoreDeletedThread(thread.id))) throw new Error(store.error ?? strings.connection.unavailable);
    await workspace.select(store, thread.id);
  }, { session: store.core ? { store, startedAt: store.core.startedAt } : undefined });
  await tick();
  focusComposer();
  return true;
}
