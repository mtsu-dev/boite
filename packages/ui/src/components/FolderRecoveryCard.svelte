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
</script>

{#snippet choices()}
  <button type="button" class="small" data-testid="folder-recovery-check" disabled={off} onclick={() => void recovery.check(store, thread.id)}><span class="ui-label">{t.check}</span></button>
  <button type="button" class="small" class:primary={noWorktree !== undefined} data-testid="folder-recovery-choose" disabled={off} onclick={(event) => recovery.choose(store, thread, event.currentTarget)}><span class="ui-label">{t.choose}</span></button>
  <button type="button" class="small" class:primary={noWorktree === undefined} data-testid="folder-recovery-worktree" disabled={off || noWorktree !== undefined} title={noWorktree} onclick={() => void recovery.run(store, thread.id, 'worktree')}><span class="ui-label">{t.worktree}</span></button>
{/snippet}

<Notice icon={cleaned ? FolderMinus : FolderX} tone={cleaned ? 'info' : 'danger'} testid="folder-recovery"
  title={cleaned ? strings.sidebar.worktreeGone.title : t.title} {detail} {info} docked replaces actions={sub ? undefined : choices} />
