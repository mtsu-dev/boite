<script lang="ts">
  import { FolderMinus, FolderX } from '@lucide/svelte';
  import type { Thread } from '@boite/contracts';
  import { FolderRecovery, removalInfo, type FolderTrouble } from '../lib/folder-recovery.svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import Notice from './Notice.svelte';

  /*
   * In the composer's place of a live thread whose folder is gone, whatever
   * took it: one line, the missing path behind the "i", and the three ways
   * out (look again, another folder, a fresh worktree). Sending waits until
   * one of them puts the thread in a folder again. A sub-thread works where
   * its parent does, so its card only says so.
   * Under the line, in sight on every screen: the place the thread last
   * worked in, what each way out gives (a folder that exists as it is, or a
   * new copy of the branch from git), and that files only that folder held
   * do not come back by themselves.
   */
  let { store, thread, trouble }: { store: Store; thread: Thread; trouble: FolderTrouble } = $props();
  const recovery = new FolderRecovery();
  const t = $derived(strings.folderRecovery);

  /** Boite's own cleanup reads as such; anything else is a folder that went. */
  let cleaned = $derived(trouble.removal !== null && !thread.folderGone);
  let info = $derived(trouble.projectMissing && !thread.folderGone && !trouble.removal
    ? fill(strings.sidebar.projectMissingBody, { path: trouble.path })
    : `${fill(t.info, { path: trouble.path })} ${trouble.removal ? removalInfo(trouble.removal) : ''}`.trim());
  let sub = $derived(!!thread.parentThreadId);
  let detail = $derived(recovery.stillMissing(thread.id) ? t.stillMissing : sub ? t.subThread : t.body);
  let off = $derived(recovery.busy !== null || store.connection !== 'ready');
  /** Why no fresh worktree can be made; the leading choice is then another folder. */
  let noWorktree = $derived(trouble.projectMissing ? t.projectGone : trouble.worktree ? undefined : t.noWorktree);
  /** A fresh worktree checks the thread's branch out again; with none, the project's default as the remote has it. */
  let copyMeans = $derived(noWorktree ?? (thread.branch ? fill(t.worktreeMeans, { branch: thread.branch }) : t.worktreeMeansDefault));
</script>

{#snippet where()}
  <span class="where" data-testid="folder-recovery-path"><span class="place">{t.lastPlace}</span> <code title={trouble.path}>{trouble.path}</code></span>
  {#if !sub}
    <ul class="means" data-testid="folder-recovery-means">
      <li data-testid="folder-recovery-means-choose"><strong>{fill(t.meansOf, { name: t.choose })}</strong> {t.chooseMeans}</li>
      <li data-testid="folder-recovery-means-worktree"><strong>{fill(t.meansOf, { name: t.worktree })}</strong> {copyMeans}</li>
      <li data-testid="folder-recovery-not-back">{t.notBack}</li>
    </ul>
  {/if}
{/snippet}

{#snippet choices()}
  <button type="button" class="small" data-testid="folder-recovery-check" disabled={off} onclick={() => void recovery.check(store, thread.id)}><span class="ui-label">{t.check}</span></button>
  <button type="button" class="small" class:primary={noWorktree !== undefined} data-testid="folder-recovery-choose" disabled={off} title={t.chooseMeans} onclick={(event) => recovery.choose(store, thread, event.currentTarget)}><span class="ui-label">{t.choose}</span></button>
  <button type="button" class="small" class:primary={noWorktree === undefined} data-testid="folder-recovery-worktree" disabled={off || noWorktree !== undefined} title={copyMeans} onclick={() => void recovery.run(store, thread.id, 'worktree')}><span class="ui-label">{t.worktree}</span></button>
{/snippet}

<Notice icon={cleaned ? FolderMinus : FolderX} tone={cleaned ? 'info' : 'danger'} testid="folder-recovery"
  title={cleaned ? strings.sidebar.worktreeGone.title : t.title} {detail} {info} docked replaces actions={sub ? undefined : choices}>{@render where()}</Notice>

<style>
  .where { display: flex; align-items: baseline; gap: 4px; min-width: 0; margin-top: 2px; }
  .place { flex: none; white-space: nowrap; }
  .where code { overflow: hidden; min-width: 0; color: var(--color-foreground); font-size: var(--text-xs); text-overflow: ellipsis; white-space: nowrap; }
  .means { display: grid; gap: 2px; margin: 4px 0 0; padding: 0; list-style: none; font-size: var(--text-xs); }
  .means strong { color: var(--color-muted-foreground); font-weight: 600; }
</style>
