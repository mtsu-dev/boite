<script lang="ts">
  import { Copy, FileCode, Smartphone, Trash2 } from '@lucide/svelte';
  import type { DesignAnnotation, DesignFrame, DesignStrokePoint } from '@boite/contracts';
  import { strings } from '../../lib/strings';

  export type DesignTool = 'select' | 'hand' | 'pick' | 'pin' | 'draw' | 'edit';

  let {
    frame,
    srcdoc,
    selected,
    owner,
    tool,
    shielded,
    bezel = false,
    annotations,
    allAnnotations,
    activeStroke = null,
    onselect,
    ondragstart,
    onresizestart,
    onpinclick,
    onstrokestart,
    onstrokemove,
    onstrokeend,
    onopensource,
    onduplicate,
    ondelete,
    ontogglebezel,
    onregisteriframe
  }: {
    frame: DesignFrame;
    srcdoc: string;
    selected: boolean;
    owner: boolean;
    tool: DesignTool;
    shielded: boolean;
    bezel?: boolean;
    annotations: readonly DesignAnnotation[];
    allAnnotations: readonly DesignAnnotation[];
    activeStroke?: DesignStrokePoint[] | null;
    onselect: () => void;
    ondragstart: (e: PointerEvent) => void;
    onresizestart: (e: PointerEvent) => void;
    onpinclick: (x: number, y: number) => void;
    onstrokestart: (x: number, y: number) => void;
    onstrokemove: (x: number, y: number) => void;
    onstrokeend: () => void;
    onopensource: () => void;
    onduplicate: () => void;
    ondelete: () => void;
    ontogglebezel: () => void;
    onregisteriframe: (el: HTMLIFrameElement | null) => void;
  } = $props();

  let iframeEl = $state<HTMLIFrameElement | undefined>(undefined);
  let drawing = false;

  $effect(() => {
    onregisteriframe(iframeEl ?? null);
    return () => onregisteriframe(null);
  });

  function localPoint(e: PointerEvent): { x: number; y: number } {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const scaleX = rect.width > 0 ? frame.width / rect.width : 1;
    const scaleY = rect.height > 0 ? frame.height / rect.height : 1;
    return {
      x: Math.max(0, Math.min(frame.width, Math.round((e.clientX - rect.left) * scaleX))),
      y: Math.max(0, Math.min(frame.height, Math.round((e.clientY - rect.top) * scaleY))),
    };
  }

  function onShieldDown(e: PointerEvent): void {
    if (tool === 'hand' || e.button !== 0) return;
    e.stopPropagation();
    onselect();
    const pt = localPoint(e);
    if (tool === 'pin') {
      onpinclick(pt.x, pt.y);
      return;
    }
    if (tool === 'draw') {
      drawing = true;
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      onstrokestart(pt.x, pt.y);
    }
  }

  function onShieldMove(e: PointerEvent): void {
    if (!drawing) return;
    const pt = localPoint(e);
    onstrokemove(pt.x, pt.y);
  }

  function onShieldUp(e: PointerEvent): void {
    if (!drawing) return;
    drawing = false;
    try {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    } catch {
      // Ignore lost pointer capture.
    }
    onstrokeend();
  }

  function strokePath(points: readonly DesignStrokePoint[]): string {
    if (points.length === 0) return '';
    return points.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x},${p.y}`).join(' ');
  }

  function pinNumber(id: string): number {
    return allAnnotations.findIndex((a) => a.id === id) + 1;
  }
</script>

<div
  class="artboard"
  class:selected
  class:bezel-mobile={bezel && frame.device === 'mobile'}
  class:bezel-desktop={bezel && frame.device !== 'mobile'}
  style="transform: translate3d({frame.x}px, {frame.y}px, 0); width: {frame.width}px;"
  data-frame-id={frame.id}
  data-testid="design-artboard"
>
  <header
    class="ab-head"
    role="presentation"
    onpointerdown={(e) => {
      onselect();
      if (owner && tool !== 'hand') ondragstart(e);
    }}
  >
    <span class="ab-title">{frame.title}</span>
    <span class="ab-dim">{frame.width}×{frame.height}</span>
    <div class="ab-actions" role="presentation" onpointerdown={(e) => e.stopPropagation()}>
      <button type="button" class="ab-btn" title={strings.design.frameBezel} aria-label={strings.design.frameBezel} onclick={ontogglebezel}>
        <Smartphone size={12} strokeWidth={1.8} />
      </button>
      {#if owner}
        <button type="button" class="ab-btn" title={strings.design.frameOpenSource} aria-label={strings.design.frameOpenSource} onclick={onopensource}>
          <FileCode size={12} strokeWidth={1.8} />
        </button>
        <button type="button" class="ab-btn" title={strings.design.frameDuplicate} aria-label={strings.design.frameDuplicate} onclick={onduplicate}>
          <Copy size={12} strokeWidth={1.8} />
        </button>
        <button type="button" class="ab-btn danger" title={strings.design.frameDelete} aria-label={strings.design.frameDelete} onclick={ondelete}>
          <Trash2 size={12} strokeWidth={1.8} />
        </button>
      {/if}
    </div>
  </header>

  <div class="ab-stage" style="width: {frame.width}px; height: {frame.height}px;">
    <iframe
      bind:this={iframeEl}
      title={frame.title}
      sandbox="allow-scripts"
      srcdoc={srcdoc}
      class="ab-iframe"
      width={frame.width}
      height={frame.height}
    ></iframe>

    {#if shielded}
      <div
        class="shield"
        class:cursor-pin={tool === 'pin'}
        class:cursor-draw={tool === 'draw'}
        class:cursor-hand={tool === 'hand'}
        role="presentation"
        onpointerdown={onShieldDown}
        onpointermove={onShieldMove}
        onpointerup={onShieldUp}
        onpointercancel={onShieldUp}
        onlostpointercapture={onShieldUp}
      ></div>
    {/if}

    <svg class="strokes" viewBox="0 0 {frame.width} {frame.height}" aria-hidden="true">
      {#each annotations as ann (ann.id)}
        {#if ann.stroke && ann.stroke.length > 1 && !ann.resolved}
          <path class="stroke-line" d={strokePath(ann.stroke)} />
        {/if}
      {/each}
      {#if activeStroke && activeStroke.length > 1}
        <path class="stroke-line active" d={strokePath(activeStroke)} />
      {/if}
    </svg>

    {#each annotations as ann (ann.id)}
      {#if !ann.resolved}
        <button
          type="button"
          class="pin-dot"
          style="left: {ann.x}px; top: {ann.y}px;"
          title={ann.text}
          data-testid="design-pin"
          onclick={(e) => {
            e.stopPropagation();
            onselect();
          }}
        >
          {pinNumber(ann.id)}
        </button>
      {/if}
    {/each}

    {#if owner && selected}
      <div
        class="resize-handle"
        role="presentation"
        onpointerdown={(e) => {
          e.stopPropagation();
          onresizestart(e);
        }}
      ></div>
    {/if}
  </div>
</div>

<style>
  .artboard {
    position: absolute;
    left: 0;
    top: 0;
    z-index: 2;
    display: flex;
    flex-direction: column;
    user-select: none;
  }

  .ab-head {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    padding: 0 4px 4px;
    cursor: grab;
    color: var(--color-muted-foreground);
    font-size: 12px;
  }

  .ab-head:active {
    cursor: grabbing;
  }

  .artboard.selected .ab-title {
    color: var(--color-accent);
  }

  .ab-title {
    font-weight: 600;
    color: var(--color-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ab-dim {
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    color: var(--color-subtle);
  }

  .ab-actions {
    margin-left: auto;
    display: flex;
    gap: 2px;
    opacity: 0;
    transition: opacity var(--dur-1);
  }

  .artboard:hover .ab-actions,
  .artboard.selected .ab-actions {
    opacity: 1;
  }

  .ab-btn {
    width: 22px;
    height: 22px;
    border: none;
    background: var(--color-surface);
    color: var(--color-muted-foreground);
    border-radius: var(--radius-sm);
    display: grid;
    place-items: center;
    cursor: pointer;
  }

  .ab-btn:hover {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  .ab-btn.danger:hover {
    color: var(--color-danger);
  }

  .ab-stage {
    position: relative;
    background: var(--color-background);
    border-radius: var(--radius-md);
    border: 1px solid var(--color-border);
    box-shadow: 0 12px 32px color-mix(in srgb, var(--color-background) 42%, transparent);
    overflow: hidden;
  }

  .artboard.selected .ab-stage {
    border-color: var(--color-accent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--color-accent) 28%, transparent), 0 12px 32px color-mix(in srgb, var(--color-background) 42%, transparent);
  }

  .artboard.bezel-mobile .ab-stage {
    border-width: 10px;
    border-color: var(--color-surface-3);
    border-radius: 32px;
  }

  .artboard.bezel-desktop .ab-stage {
    border-top-width: 22px;
    border-color: var(--color-surface-3);
  }

  .ab-iframe {
    display: block;
    width: 100%;
    height: 100%;
    border: none;
    background: var(--color-background);
  }

  .shield {
    position: absolute;
    inset: 0;
    z-index: 3;
    background: transparent;
  }

  .shield.cursor-pin,
  .shield.cursor-draw {
    cursor: crosshair;
  }

  .shield.cursor-hand {
    cursor: grab;
  }

  .strokes {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
    z-index: 4;
  }

  .stroke-line {
    fill: none;
    stroke: var(--color-live);
    stroke-width: 3;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .stroke-line.active {
    stroke: var(--color-accent);
  }

  .pin-dot {
    position: absolute;
    z-index: 5;
    transform: translate(-50%, -50%);
    width: 24px;
    height: 24px;
    border-radius: 999px;
    border: 2px solid var(--color-surface);
    background: var(--color-accent);
    color: var(--color-accent-ink);
    font-size: 11px;
    font-weight: 700;
    display: grid;
    place-items: center;
    cursor: pointer;
    box-shadow: 0 3px 10px color-mix(in srgb, var(--color-background) 50%, transparent);
  }

  .resize-handle {
    position: absolute;
    right: 0;
    bottom: 0;
    width: 16px;
    height: 16px;
    z-index: 6;
    cursor: nwse-resize;
    background: linear-gradient(135deg, transparent 50%, var(--color-accent) 50%);
    border-bottom-right-radius: var(--radius-sm);
  }
</style>
