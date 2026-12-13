<script lang="ts">
  import { innerWidth } from 'svelte/reactivity/window';
  import { PANEL_MIN, clampPanel, panelSibling, rightPanel } from '../lib/right-panel.svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import ResizeHandle from './ResizeHandle.svelte';

  /**
   * The right panel's left edge: a drag or the arrow keys set its width, from
   * the width it shows; a double click (or Home) gives the default width, and
   * the next one the width that replaced. `dragging` is bound so the panel can
   * mark itself while it moves.
   */
  let { store, dragging = $bindable(false) }: { store: Store; dragging?: boolean } = $props();

  let from = 0;
  /** The stored width and hold before a drag: a press that does not move, or Escape, leaves them as they were. */
  let before = { width: rightPanel.width, hold: rightPanel.hold };
  let viewport = $derived(innerWidth.current ?? window.innerWidth);

  const sibling = (viewport = window.innerWidth) => panelSibling(store, viewport);
  /** What the panel shows now: a drag starts there, not from a stored width the room does not allow. */
  const shown = () => rightPanel.docked(window.innerWidth, sibling());

  function clamp(width: number): number {
    return clampPanel(width, window.innerWidth, sibling());
  }

  function step(delta: number): void {
    // The handle is on the panel's left: moving it right narrows the panel.
    rightPanel.setWidth(clamp(shown() - delta));
    rightPanel.saveWidth();
  }

  function move(delta: number): void {
    if (delta !== 0) { rightPanel.setWidth(clamp(from - delta)); return; }
    rightPanel.width = before.width;
    rightPanel.hold = before.hold;
  }
</script>

<div class="edge">
  <ResizeHandle
    orientation="vertical"
    edge="left"
    label={strings.rightPanel.resize}
    testid="panel-resize"
    value={rightPanel.docked(viewport, sibling(viewport))}
    min={PANEL_MIN}
    max={clampPanel(Number.MAX_SAFE_INTEGER, viewport, sibling(viewport))}
    bind:dragging
    onstart={() => { from = shown(); before = { width: rightPanel.width, hold: rightPanel.hold }; }}
    onmove={move}
    onend={() => rightPanel.saveWidth()}
    onstep={step}
    onreset={() => rightPanel.toggleDefault()}
  />
</div>

<style>
  /* The panel's 1 px frame edge moves the handle's origin in. The hit area
     reaches a few px past each card's edge, so a drag begun on the panel's
     border resizes it instead of selecting the chat's text. */
  .edge { display: contents; --resize-inset: 1px; --resize-hit: 16px; }
</style>
