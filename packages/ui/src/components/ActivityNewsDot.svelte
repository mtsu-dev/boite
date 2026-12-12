<script lang="ts">
  import { announcements } from '../lib/announcements.svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';

  /**
   * The dot on an Activity entry (the sidebar foot's, the phone's tab) while
   * one of the Boite team's messages is unread (ActivityNews.svelte). It is a
   * dot, never a number: news is not something that waits on the user, so it
   * stays out of the Needs you count, and shows only while that count is
   * empty. `id` names the words its entry's button is described by, so a
   * screen reader hears it too. It follows the feed of `store`'s core, so the
   * dot is right before Activity is ever opened.
   */
  let { store, id, hidden = false, place }: { store: Store; id: string; hidden?: boolean; place: 'foot' | 'tab' } = $props();
  $effect(() => { announcements.follow(store.client, store.connection === 'ready', store.returns); });
  const unread = $derived(announcements.unread);
  const label = $derived(unread === 1 ? strings.announcements.unreadOne : fill(strings.announcements.unreadMany, { count: String(unread) }));
</script>

{#if unread > 0 && !hidden}
  <span class="news-dot {place}" aria-hidden="true" data-testid="activity-news-dot"></span><span {id} hidden>{label}</span>
{/if}

<style>
  /* The accent, as an unread news card's; cut out of the bar by the ground's ring. */
  .news-dot { position: absolute; border-radius: var(--radius-full); background: var(--color-accent); pointer-events: none; }
  .foot { top: 5px; right: 5px; width: 6px; height: 6px; box-shadow: 0 0 0 2px var(--foot-ring, var(--color-frame)); }
  .tab { top: 1px; left: calc(50% + 8px); width: 8px; height: 8px; box-shadow: 0 0 0 2px var(--color-background); }
</style>
