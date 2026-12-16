<script lang="ts">
  import type ChatView from './ChatView.svelte';
  import Deferred from './Deferred.svelte';
  import ThreadLoading from './ThreadLoading.svelte';
  import ThreadTabStrip from './ThreadTabStrip.svelte';
  import { activityPage } from '../lib/activity-page';
  import type { LazyComponent } from '../lib/lazy-component.svelte';
  import type { Store } from '../lib/store.svelte';

  /**
   * What the chat's card holds: desktop Activity while the rail or the title
   * bar has it on (lib/inbox.svelte.ts), a shell window narrower than a phone
   * included, a phone's browser having its own (MobileNavigation.svelte);
   * otherwise the tabs of the conversations kept open, over the chat. The
   * tabs span the machines, so they stay out of the chat's machine key.
   */
  let { store, activity, covered, chatView }: { store: Store; activity: boolean; covered: boolean; chatView: LazyComponent<typeof ChatView> } = $props();
</script>

{#if activity}
  <Deferred part={activityPage}>{#snippet children(ActivityPage)}<ActivityPage {store} />{/snippet}</Deferred>
{:else}
  <ThreadTabStrip />
  {#key store}
    <Deferred part={chatView}>
      {#snippet pending()}
        {#if store.loadingThreadId !== null}
          <ThreadLoading progress={store.loadingBytes?.threadId === store.loadingThreadId ? store.loadingBytes : null} />
        {/if}
      {/snippet}
      {#snippet children(View)}<View {store} {covered} />{/snippet}
    </Deferred>
  {/key}
{/if}
