<script lang="ts" generics="M extends { store: Store }">
  import { CheckCheck } from '@lucide/svelte';
  import type { FeedRow } from '../lib/activity-feed';
  import { readableThreads } from '../lib/activity-feed';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';

  // Each section acts only on its own rows. ActivityNews supplies no threads.
  let { rows, news = true }: { rows: readonly Pick<FeedRow<M>, 'machine' | 'thread' | 'kind'>[]; news?: boolean } = $props();
  const readable = $derived(readableThreads(rows));
  let feed = $state.raw<typeof import('../lib/announcements.svelte').announcements | null>(null);
  $effect(() => {
    if (news) void import('../lib/announcements.svelte').then(module => { feed = module.announcements; }).catch(() => {});
  });
  const unreadNews = $derived(feed?.unread ?? 0);

  const finished = $derived(rows.filter(row => row.kind === 'done').length);
  const label = $derived(finished ? fill(strings.mobile.feed.fileDone, { count: String(finished) }) : strings.mobile.feed.markAllRead);

  function markAll() {
    if (news) void feed?.dismissAll();
    else for (const [machine, requests] of readable) void machine.store.markRead(requests);
  }
</script>

{#if news ? unreadNews > 0 : readable.size > 0}
  <button type="button" class="ghost small mark-all" data-testid="activity-mark-all-read"
    title={finished ? strings.mobile.feed.markAllReadHint : label} onclick={markAll}>
    <CheckCheck size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{label}</span>
  </button>
{/if}

<style>
  .mark-all { flex: none; gap: 6px; height: var(--control-sm); padding: 0 8px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .mark-all:hover:not(:disabled) { color: var(--color-foreground); }
</style>
