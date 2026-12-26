<script lang="ts">
  import { onDestroy, type Snippet } from 'svelte';
  import type { Closing } from '../lib/closing.svelte';
  import { focusedElement, restoreFocus } from '../lib/focus';

  let { overlay, onclose, sheet = false, portal = false, children }: {
    overlay: Closing;
    onclose: () => void;
    sheet?: boolean;
    /** Escape a nested stacking context, e.g. the message box beneath notifications. */
    portal?: boolean;
    children: Snippet;
  } = $props();
  let frame = $state<HTMLDivElement>();
  let previous: HTMLElement | null = null;
  let wasOpen = false;

  function lift(node: HTMLElement) {
    if (!portal) return;
    document.body.append(node);
    return { destroy: () => node.remove() };
  }

  $effect(() => {
    if (overlay.open) {
      if (!wasOpen) previous = focusedElement();
      wasOpen = true;
    } else giveBack();
  });

  function giveBack() {
    if (!wasOpen) return;
    wasOpen = false;
    const active = focusedElement();
    if (!active || frame?.contains(active)) restoreFocus(previous);
    previous = null;
  }

  onDestroy(giveBack);
  // A double click's second click on the scrim is the end of the click that opened it, not a way out: only a click
  // of its own (detail 1; a tap or a key reads 0 or 1) closes.
</script>

<div class="scrim" class:sheet class:closing={overlay.closing} role="presentation" bind:this={frame}
  use:lift use:overlay.attach onanimationend={overlay.end}
  onclick={(event) => { if (event.target === event.currentTarget && event.detail < 2) onclose(); }}>
  {@render children()}
</div>

<style>
  .scrim {
    position: fixed; inset: 0; z-index: 60;
    display: flex; align-items: center; justify-content: center;
    padding: var(--modal-inset, 0);
    background: var(--color-scrim);
    animation: fade var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }
  .scrim.sheet { align-items: flex-start; padding-top: var(--modal-top, min(8vh, 72px)); }
  .scrim.closing { animation-name: fade-out; pointer-events: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .scrim.sheet { align-items: flex-end; padding-top: 0; }
  }
</style>
