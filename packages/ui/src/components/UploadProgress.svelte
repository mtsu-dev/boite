<script lang="ts">
  import type { Store } from '../lib/store.svelte';
  import { transferBytes } from '../lib/format';
  import { fill, strings } from '../lib/strings';

  /** How much of a photo its machine has, over the photo: across a weak network it goes up for seconds, sent or not. */
  let { store, data, written = false }: { store: Store; data: string; written?: boolean } = $props();
  const going = $derived(store.goingUp(data));
  const label = $derived(going ? fill(strings.chat.openingProgress, { received: transferBytes(going.sent), total: transferBytes(going.total) }) : '');
</script>

{#if going}
  {#if written}<small aria-hidden="true">{label}</small>{/if}
  <progress data-testid="upload-progress" aria-label={strings.composer.outboxSending} aria-valuetext={label} value={going.sent} max={going.total}></progress>
{/if}

<style>
  progress { position: absolute; inset: auto 0 0; width: 100%; height: 3px; border: 0; appearance: none; background: var(--color-accent-soft); }
  progress::-webkit-progress-bar { background: var(--color-accent-soft); }
  progress::-webkit-progress-value { background: var(--color-accent); }
  progress::-moz-progress-bar { background: var(--color-accent); }
  small { position: absolute; inset: auto 0 3px; padding: 2px 6px; background: var(--color-background); color: var(--color-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; white-space: nowrap; overflow: hidden; text-align: center; }
</style>
