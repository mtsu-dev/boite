<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import { scrollerOf } from '../lib/fold-reveal';
  import WindowList from './WindowList.svelte';
  import { errorText } from '../lib/errors';
  import { DEFAULT_THREAD_DELETION_RETENTION_DAYS, transcriptPolicy, type DeletedThreadSummary, type ThreadId, type ThreadSummary } from '@boite/contracts';
  import { exactTime, projectName } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  let { store }: { store: Store } = $props();
  let threads = $state<DeletedThreadSummary[] | null>(null);
  let loading = $state(false);
  let restoring = $state<ThreadId | null>(null);
  let asked = false;
  let listOwner: Store | undefined;
  let listIdentity: string | undefined;
  let generation = 0;
  /** After how many days a core that does not say `erasedAt` has one leave this list, and whether it is gone for good then. */
  let older = $derived.by(() => {
    const { deletedCompactDays: packed, deletedEraseDays: erased } = transcriptPolicy(store.settings?.transcriptStorage, store.settings?.threadDeletionRetentionDays ?? DEFAULT_THREAD_DELETION_RETENTION_DAYS);
    const days = [packed, erased].filter(value => value !== null);
    return days.length === 0 ? null : { days: Math.min(...days), forGood: packed === null };
  });

  function leaves({ erasedAt, deletedAt }: DeletedThreadSummary): string | null {
    const words = strings.settings.deleted;
    if (erasedAt !== undefined) return erasedAt === null ? null : fill(words.purgesAt, { date: exactTime(erasedAt) });
    return older === null || !deletedAt ? null : fill(older.forGood ? words.purgesAt : words.compactsAt, { date: exactTime(deletedAt + older.days * 86_400_000) });
  }

  $effect(() => {
    const identity = store.core ? JSON.stringify([store.core.coreId, store.principal]) : undefined;
    if (listOwner !== store || (identity !== undefined && listIdentity !== identity)) {
      asked = false;
      threads = null;
    }
    if (listOwner !== store || identity !== undefined) listIdentity = identity;
    listOwner = store;
    void store.clientGeneration;
    // When each one is erased goes by it.
    void store.settings?.conversationStorage;
    ++generation;
    loading = false;
    restoring = null;
    if (store.owner && store.connection === 'ready' && asked) void load();
  });
  $effect(() => store.client?.on('thread.deletionsUpdated', () => { if (asked) void load(); }));

  async function load(): Promise<void> {
    const client = store.client;
    if (!client || !store.owner) return;
    asked = true;
    const current = ++generation;
    loading = true;
    try {
      const rows = await client.call('threads.deleted', {});
      if (current === generation && client === store.client) threads = rows;
    } catch (error) {
      if (current === generation) store.error = errorText(error);
    } finally { if (current === generation) loading = false; }
  }

  async function restore(threadId: ThreadId): Promise<void> {
    const owner = store;
    const clientGeneration = owner.clientGeneration;
    const current = () => store === owner && store.clientGeneration === clientGeneration;
    restoring = threadId;
    try {
      if (await owner.restoreDeletedThread(threadId) && current()) {
        threads = threads?.filter(thread => thread.id !== threadId) ?? null;
        await load();
      }
    } finally { if (current()) restoring = null; }
  }

  /** The list, and the page that scrolls it: a long one draws the rows in view. */
  let list = $state<HTMLElement>();
  const scrollRoot = $derived(list && (scrollerOf(list) ?? document.documentElement));

  function projectOf(thread: ThreadSummary): string {
    const project = store.projects.find(p => p.id === thread.projectId);
    return project ? projectName(project) : '';
  }
</script>

{#snippet row(thread: DeletedThreadSummary)}
  {@const until = leaves(thread)}
  <li role="listitem" data-thread-id={thread.id} aria-busy={restoring === thread.id}>
    <div class="conversation">
      <span class="title" title={thread.title}>{thread.title}</span>
      {#if until !== null}<span class="subtle expiry">{until}</span>{/if}
    </div>
    <span class="subtle meta">{projectOf(thread)}</span>
    <button type="button" class="small" data-testid="deleted-restore" disabled={restoring !== null || store.connection !== 'ready'} onclick={() => void restore(thread.id)}>
      <span class="ui-label">{restoring === thread.id ? strings.app.loading : strings.sidebar.undo}</span>
    </button>
  </li>
{/snippet}

{#if store.owner}
  <SettingsSection id="settings-thread-retention" testid="deleted-threads" title={strings.settings.deleted.heading}>
    {#if threads === null}
      <button type="button" data-testid="deleted-show" disabled={loading || store.connection !== 'ready'} onclick={() => void load()}>
        <span class="ui-label">{strings.settings.deleted.show}</span>
      </button>
    {:else if threads.length === 0}
      <p class="muted" data-testid="deleted-empty">{strings.settings.deleted.empty}</p>
    {:else}
      <ul role="list" data-testid="deleted-list" bind:this={list}>
        <WindowList items={threads} keyOf={(thread) => thread.id} {scrollRoot} whole estimate={52} {row} />
      </ul>
    {/if}
  </SettingsSection>
{/if}

<style>
  ul { list-style: none; margin: 0; padding: 0; }
  ul :global([data-window-key]:not(:first-child)) { padding-top: 2px; }
  :global(#settings-thread-retention) > :is(button, p, ul) { margin-block: var(--space-3); }
  li { display: flex; align-items: center; gap: 10px; min-height: var(--row); padding: 4px 4px 4px 10px; border: 1px solid var(--color-border); border-radius: var(--radius-md); }
  .conversation { flex: 1; min-width: 0; }
  .title { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .expiry { display: block; font-size: var(--text-sm); }
  .meta { flex: none; font-size: var(--text-sm); }
  button { flex: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    li { flex-wrap: wrap; }
    .conversation { flex-basis: 100%; }
    .meta { flex: 1; }
  }
</style>
