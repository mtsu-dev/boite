<script lang="ts">
  import { HelpCircle, Maximize2, Minus, Plus } from '@lucide/svelte';
  import { markFeature } from '@boite/contracts';
  import type { Camera } from '../../lib/design/camera.svelte';
  import { percent } from '../../lib/format';
  import { strings } from '../../lib/strings';

  markFeature('boite-feature:design');

  let {
    cam,
    onfit,
    onreset
  }: {
    cam: Camera;
    onfit: () => void;
    onreset: () => void;
  } = $props();

  let helpOpen = $state(false);

  function stepZoom(factor: number): void {
    cam.zoomAt(cam.w / 2, cam.h / 2, factor, true);
  }
</script>

<div class="zoom-bar" data-testid="design-zoom">
  <button type="button" class="zbtn" title={strings.design.zoomOut} aria-label={strings.design.zoomOut} onclick={() => stepZoom(1 / 1.25)}>
    <Minus size={13} strokeWidth={1.8} />
  </button>
  <button type="button" class="zpct" title={strings.design.zoomReset} onclick={onreset}>
    {percent(cam.view.k * 100)}
  </button>
  <button type="button" class="zbtn" title={strings.design.zoomIn} aria-label={strings.design.zoomIn} onclick={() => stepZoom(1.25)}>
    <Plus size={13} strokeWidth={1.8} />
  </button>
  <span class="sep"></span>
  <button type="button" class="zbtn" title={strings.design.zoomFit} aria-label={strings.design.zoomFit} onclick={onfit}>
    <Maximize2 size={13} strokeWidth={1.8} />
  </button>
  <button
    type="button"
    class="zbtn"
    class:active={helpOpen}
    title={strings.design.shortcuts}
    aria-label={strings.design.shortcuts}
    aria-expanded={helpOpen}
    onclick={() => (helpOpen = !helpOpen)}
  >
    <HelpCircle size={13} strokeWidth={1.8} />
  </button>

  {#if helpOpen}
    <div class="shortcuts" role="dialog" aria-label={strings.design.shortcuts}>
      <div class="sh-title">{strings.design.shortcuts}</div>
      <div class="sh-row">{strings.design.shortcutPan}</div>
      <div class="sh-row">{strings.design.shortcutZoom}</div>
      <div class="sh-row">{strings.design.shortcutFit}</div>
      <div class="sh-row">{strings.design.shortcutTools}</div>
      <div class="sh-row">{strings.design.shortcutPaste}</div>
    </div>
  {/if}
</div>

<style>
  .zoom-bar {
    position: absolute;
    left: 12px;
    bottom: 12px;
    z-index: 6;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 3px;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    box-shadow: 0 4px 16px color-mix(in srgb, var(--color-background) 45%, transparent);
  }

  .zbtn,
  .zpct {
    height: 26px;
    border: none;
    background: transparent;
    color: var(--color-foreground);
    border-radius: var(--radius-sm);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    font-size: 12px;
    transition: background var(--dur-1);
  }

  .zbtn {
    width: 26px;
    padding: 0;
    flex-shrink: 0;
  }

  .zpct {
    min-width: 44px;
    padding: 0 6px;
    font-variant-numeric: tabular-nums;
    font-weight: 500;
  }

  .zbtn:hover:not(:disabled),
  .zpct:hover:not(:disabled),
  .zbtn.active {
    background: var(--color-hover);
  }

  .sep {
    width: 1px;
    height: 14px;
    background: var(--color-border);
    margin: 0 2px;
  }

  .shortcuts {
    position: absolute;
    left: 0;
    bottom: calc(100% + 8px);
    width: 264px;
    padding: 10px 12px;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    box-shadow: 0 8px 24px color-mix(in srgb, var(--color-background) 55%, transparent);
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .sh-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--color-foreground);
    margin-bottom: 2px;
  }

  .sh-row {
    font-size: 11px;
    color: var(--color-muted-foreground);
    line-height: 1.4;
  }
</style>
