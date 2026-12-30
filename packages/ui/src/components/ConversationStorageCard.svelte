<script lang="ts">
  import { CONVERSATION_STORAGE, type ConversationStorage } from '@boite/contracts';
  import CardScope from './CardScope.svelte';
  import SyncMark from './SyncMark.svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  /**
   * How long one machine keeps conversations, in one choice with what it does
   * said under it. A core older than the choice has no card: it keeps its days
   * until it is updated.
   */
  let { store }: { store: Store } = $props();
  const uid = $props.id();
  const words = $derived(strings.settings.storage);
  const kept = $derived(store.settings?.conversationStorage);

  function pick(next: ConversationStorage): void {
    if (next !== kept) void store.saveSettings({ conversationStorage: next });
  }
</script>

{#if store.owner && kept !== undefined}
  <section class="card" id="settings-conversation-storage" data-testid="conversation-storage">
    <h2 class="ui-label-box"><span class="ui-label">{words.heading}</span><CardScope {store} /></h2>
    <div class="switch-row">
      <span class="text"><span class="ui-label-box"><span id="{uid}-name">{words.keep}</span><SyncMark {store} key="conversationStorage" /></span></span>
      <div class="segmented" role="group" aria-labelledby="{uid}-name" aria-describedby="{uid}-effect" data-testid="setting-conversation-storage">
        {#each CONVERSATION_STORAGE as choice (choice)}
          <button type="button" class:on={kept === choice} aria-pressed={kept === choice} disabled={store.connection !== 'ready'} data-testid="conversation-storage-{choice}"
            onclick={() => pick(choice)}><span class="ui-label">{words.choices[choice]}</span></button>
        {/each}
      </div>
    </div>
    <p class="hint effect" id="{uid}-effect" data-testid="conversation-storage-effect">{words.effects[kept]}</p>
  </section>
{/if}

<style>
  .switch-row { flex-wrap: wrap; }
  .switch-row .text { flex: 1 1 14em; }
  .segmented { max-width: 100%; min-width: 0; }
  .segmented button { flex: 1 1 auto; min-width: 0; white-space: nowrap; }
  .effect { margin: 0 0 var(--space-3); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .segmented { display: flex; flex: 1 1 100%; }
  }
</style>
