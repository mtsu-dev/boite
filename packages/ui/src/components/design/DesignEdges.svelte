<script lang="ts">
  import { markFeature, type DesignEdge, type DesignFrame } from '@boite/contracts';
  import { edgeCurve } from '../../lib/design/view';

  markFeature('boite-feature:design');

  let {
    frames,
    edges,
    k = 1
  }: {
    frames: readonly DesignFrame[];
    edges: readonly DesignEdge[];
    k?: number;
  } = $props();

  let pillScale = $derived(Math.min(3.5, Math.max(0.75, 1 / Math.max(0.15, k))));
  let frameById = $derived(new Map(frames.map((f) => [f.id, f])));
  let curves = $derived(
    edges
      .map((edge) => {
        const a = frameById.get(edge.from);
        const b = frameById.get(edge.to);
        if (!a || !b) return null;
        return { edge, ...edgeCurve(edge, a, b) };
      })
      .filter((item): item is { edge: DesignEdge; d: string; mid: [number, number] } => item !== null)
  );
</script>

<svg class="edges" aria-hidden="true">
  <defs>
    <marker id="boite-design-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 1 2 L 8 5 L 1 8 z" fill="var(--color-accent)" />
    </marker>
  </defs>
  {#each curves as item (item.edge.id)}
    <path class="edge-line" d={item.d} marker-end="url(#boite-design-arrow)" />
    {#if item.edge.label}
      <g transform="translate({item.mid[0]}, {item.mid[1]}) scale({pillScale})">
        <rect x="-42" y="-11" width="84" height="22" rx="11" class="edge-pill" />
        <text text-anchor="middle" dominant-baseline="central" class="edge-label">{item.edge.label}</text>
      </g>
    {/if}
  {/each}
</svg>

<style>
  .edges {
    position: absolute;
    inset: 0;
    width: 1px;
    height: 1px;
    overflow: visible;
    pointer-events: none;
    z-index: 3;
  }

  .edge-line {
    fill: none;
    stroke: var(--color-accent);
    stroke-width: 2;
    stroke-opacity: 0.72;
    vector-effect: non-scaling-stroke;
  }

  .edge-pill {
    fill: var(--color-surface);
    stroke: var(--color-border);
    stroke-width: 1;
  }

  .edge-label {
    font-size: 11px;
    font-weight: 500;
    fill: var(--color-foreground);
  }
</style>
