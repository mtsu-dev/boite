<script lang="ts">
  import { Pencil, X } from '@lucide/svelte';
  import { strings } from '../lib/strings';

  /**
   * One quiet line above the box while Send replaces a sent message, with the
   * way out on its right. A queued prompt taken back into the box says so
   * instead, its way out putting it back in the queue. A question the box
   * answers says so in its own card.
   */
  let { editing, queued = false, oncancel }: { editing: boolean; queued?: boolean; oncancel: () => void } = $props();
</script>

{#if editing || queued}
  {@const label = queued && !editing ? strings.composer.editingQueuedCancel : strings.composer.editingCancel}
  <div class="intent" data-testid="composer-editing">
    <Pencil size={13} />
    {#if queued && !editing}<span class="ui-label">{strings.composer.editingQueuedPrompt}</span>
    {:else}<span class="ui-label wide">{strings.composer.editing}</span><span class="ui-label narrow">{strings.composer.editingShort}</span>{/if}
    <button type="button" class="ghost small icon" data-testid="composer-editing-cancel" title={label} aria-label={label} onclick={oncancel}><X size={13} /></button>
  </div>
{/if}

<style>
  .intent {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 0 14px;
    color: var(--color-accent-text);
    font-size: var(--text-xs);
  }
  .intent span { flex: 1; min-width: 0; }
  .narrow { display: none; }
  /* A phone keeps the short line, and the close is a whole finger wide. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .wide { display: none; }
    .narrow { display: inline; }
    .intent { padding-right: 0; }
    .intent button { width: var(--touch-target); height: var(--touch-target); margin: calc((var(--touch-target) - var(--control-sm)) / -2) 0; }
  }
</style>
