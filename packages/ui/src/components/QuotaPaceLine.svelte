<script lang="ts">
  import { paceLineSaid, type QuotaPace } from '../lib/quota-pace';

  /** Where an even use would have the end of the bar it is in. The bar says it to a screen reader, whose parts are not read. */
  let { pace }: { pace: QuotaPace } = $props();
</script>

<span class="pace" style:left="clamp(1px, {pace.line}%, 100% - 1px)" title={paceLineSaid(pace)} data-testid="quota-pace-line"></span>

<style>
  /* Wider than it looks, for the pointer. The bar stops short of it on both sides, or it would be lost in the colour: what
     is under the line is over the bar, so the two are a layer of their own. */
  .pace { isolation: isolate; position: absolute; top: -2px; bottom: -2px; width: 10px; margin-left: -5px; transition: none; }
  .pace::before { content: ''; position: absolute; inset: 0 4px; background: var(--color-foreground); }
  .pace::after { content: ''; position: absolute; inset: 2px 3px; z-index: -1; background: var(--color-surface-3); }
</style>
