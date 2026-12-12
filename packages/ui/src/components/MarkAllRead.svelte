<script lang="ts" generics="M extends { store: Store }">
  import { CheckCheck } from '@lucide/svelte';
  import type { FeedRow } from '../lib/activity-feed';
  import { readableThreads } from '../lib/activity-feed';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';

  /**
   * Activity's "Mark all as read", on its first line: every failure, stop and
   * finish leaves the feed, each machine's on its own core, and so does the
   * Boite team's news (ActivityNews.svelte), whose module loads with the
   * page's news section; the questions and permissions stay, since only an
   * answer settles them. Nothing to clear among the threads or the news, no
   * button. `news` false (a phone's search, which lists threads only) leaves
   * the news it does not show.
   */
  let { rows, news = true }: { rows: readonly Pick<FeedRow<M>, 'machine' | 'thread' | 'kind'>[]; news?: boolean } = $props();
  const readable = $derived(readableThreads(rows));
  let feed = $state.raw<typeof import('../lib/announcements.svelte').announcements | null>(null);
  void import('../lib/announcements.svelte').then(module => { feed = module.announcements; }).catch(() => {});
  const unreadNews = $derived(news && feed ? feed.unread : 0);

  function markAll() {
    for (const [machine, requests] of readable) void machine.store.markRead(requests);
    if (unreadNews > 0) void feed?.dismissAll();
  }
</script>

{#if readable.size > 0 || unreadNews > 0}
  <button type="button" class="ghost small mark-all" data-testid="activity-mark-all-read"
    title={strings.mobile.feed.markAllReadHint} onclick={markAll}>
    <CheckCheck size={14} strokeWidth={1.75} aria-hidden="true" /><span class="ui-label">{strings.mobile.feed.markAllRead}</span>
  </button>
{/if}

<style>
  .mark-all { flex: none; gap: 6px; height: var(--control-sm); padding: 0 8px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .mark-all:hover:not(:disabled) { color: var(--color-foreground); }
</style>
