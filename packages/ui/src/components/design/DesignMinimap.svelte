<script lang="ts">
  import { markFeature, type DesignAnnotation, type DesignFrame } from '@boite/contracts';
  import type { Camera } from '../../lib/design/camera.svelte';
  import { framesBounds } from '../../lib/design/view';
  import { strings } from '../../lib/strings';

  markFeature('boite-feature:design');

  const MAP_W = 148;
  const MAP_H = 92;
  const PAD = 10;

  let {
    frames,
    annotations,
    selectedFrameId,
    cam,
    onfit
  }: {
    frames: readonly DesignFrame[];
    annotations: readonly DesignAnnotation[];
    selectedFrameId: string | null;
    cam: Camera;
    onfit: () => void;
  } = $props();

  let svgEl = $state<SVGSVGElement | undefined>(undefined);
  let dragging = false;

  let geom = $derived.by(() => {
    const content = framesBounds(frames) ?? { x: 0, y: 0, width: 1280, height: 800 };
    const vb = cam.w > 0 && cam.h > 0 ? cam.box : content;
    const minX = Math.min(content.x, vb.x) - 120;
    const minY = Math.min(content.y, vb.y) - 120;
    const maxX = Math.max(content.x + content.width, vb.x + vb.width) + 120;
    const maxY = Math.max(content.y + content.height, vb.y + vb.height) + 120;
    const spanX = Math.max(1, maxX - minX);
    const spanY = Math.max(1, maxY - minY);
    const scale = Math.min((MAP_W - PAD * 2) / spanX, (MAP_H - PAD * 2) / spanY);
    const ox = (MAP_W - spanX * scale) / 2 - minX * scale;
    const oy = (MAP_H - spanY * scale) / 2 - minY * scale;
    return { scale, ox, oy, vb };
  });

  let frameMap = $derived(new Map(frames.map((f) => [f.id, f])));

  function moveToClient(clientX: number, clientY: number): void {
    if (!svgEl) return;
    const rect = svgEl.getBoundingClientRect();
    const sx = clientX - rect.left;
    const sy = clientY - rect.top;
    const wx = (sx - geom.ox) / geom.scale;
    const wy = (sy - geom.oy) / geom.scale;
    const k = cam.view.k;
    cam.panTo({ k, x: cam.w / 2 - wx * k, y: cam.h / 2 - wy * k });
  }

  function onPointerDown(event: PointerEvent): void {
    if (event.button !== 0) return;
    event.stopPropagation();
    dragging = true;
    cam.hold(true);
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    moveToClient(event.clientX, event.clientY);
  }

  function onPointerMove(event: PointerEvent): void {
    if (!dragging) return;
    moveToClient(event.clientX, event.clientY);
  }

  function onPointerUp(event: PointerEvent): void {
    if (!dragging) return;
    dragging = false;
    cam.hold(false);
    try {
      (event.currentTarget as Element).releasePointerCapture(event.pointerId);
    } catch {
      // Ignore if capture was lost.
    }
  }
</script>

<div class="minimap" title={strings.design.minimap} data-testid="design-minimap">
  <svg
    bind:this={svgEl}
    width={MAP_W}
    height={MAP_H}
    viewBox="0 0 {MAP_W} {MAP_H}"
    role="img"
    aria-label={strings.design.minimap}
    onpointerdown={onPointerDown}
    onpointermove={onPointerMove}
    onpointerup={onPointerUp}
    onpointercancel={onPointerUp}
    onlostpointercapture={onPointerUp}
    ondblclick={(event) => {
      event.stopPropagation();
      onfit();
    }}
  >
    {#each frames as f (f.id)}
      <rect
        class="mm-frame"
        class:selected={f.id === selectedFrameId}
        x={f.x * geom.scale + geom.ox}
        y={f.y * geom.scale + geom.oy}
        width={Math.max(4, f.width * geom.scale)}
        height={Math.max(3, f.height * geom.scale)}
        rx="2"
      />
    {/each}
    {#each annotations.filter((a) => !a.resolved) as pin (pin.id)}
      {@const host = frameMap.get(pin.frameId)}
      {#if host}
        <circle
          class="mm-pin"
          cx={(host.x + pin.x) * geom.scale + geom.ox}
          cy={(host.y + pin.y) * geom.scale + geom.oy}
          r="2.4"
        />
      {/if}
    {/each}
    <rect
      class="mm-view"
      x={geom.vb.x * geom.scale + geom.ox}
      y={geom.vb.y * geom.scale + geom.oy}
      width={Math.max(8, geom.vb.width * geom.scale)}
      height={Math.max(6, geom.vb.height * geom.scale)}
      rx="2"
    />
  </svg>
</div>

<style>
  .minimap {
    position: absolute;
    right: 12px;
    bottom: 12px;
    z-index: 6;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    padding: 4px;
    box-shadow: 0 4px 16px color-mix(in srgb, var(--color-background) 45%, transparent);
    user-select: none;
  }

  svg {
    display: block;
    cursor: grab;
  }

  svg:active {
    cursor: grabbing;
  }

  .mm-frame {
    fill: var(--color-surface-2);
    stroke: var(--color-edge);
    stroke-width: 1;
  }

  .mm-frame.selected {
    fill: var(--color-accent-soft);
    stroke: var(--color-accent);
  }

  .mm-pin {
    fill: var(--color-live);
  }

  .mm-view {
    fill: color-mix(in srgb, var(--color-accent) 12%, transparent);
    stroke: var(--color-accent);
    stroke-width: 1.25;
  }
</style>
