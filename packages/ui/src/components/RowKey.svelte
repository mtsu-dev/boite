<script lang="ts">
  import type { ThreadId } from '@boite/contracts';

  /** Keep exactly the footprint of the icon the digit replaces, including its row-specific margins. */
  let { digit, threadId, tile = false }: { digit: number; threadId: ThreadId; tile?: boolean } = $props();
</script>

<span class="row-key" class:provider={!tile} class:tile aria-hidden="true">
  <kbd data-testid="row-key" data-thread-id={threadId}>{digit}</kbd>
</span>

<style>
  .row-key {
    display: grid;
    place-content: center;
    flex: none;
    width: 14px;
    height: 14px;
  }
  .tile { width: 16px; height: 16px; }
  kbd {
    grid-area: 1 / 1;
    place-self: center;
    width: 18px;
    height: 18px;
    border-radius: var(--radius-sm);
    background: var(--color-accent);
    color: var(--color-accent-ink);
    font: 600 var(--text-xs) / 18px var(--font-mono);
    text-align: center;
  }
</style>
