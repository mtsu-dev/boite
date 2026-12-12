<script lang="ts">
  import { ChevronLeft, ChevronRight, MoreHorizontal, Plus } from '@lucide/svelte';
  import type { DesignAnnotation, DesignFrame } from '@boite/contracts';
  import { strings } from '../../lib/strings';
  import Menu from '../Menu.svelte';

  let {
    frames,
    activeIndex = $bindable(0),
    srcdocs,
    annotations,
    pinMode = false,
    pickMode = false,
    owner = false,
    onpinclick,
    onaddframe,
    onopensource,
    onduplicate,
    ondelete,
    onregisteriframe
  }: {
    frames: readonly DesignFrame[];
    activeIndex?: number;
    srcdocs: Record<string, string>;
    annotations: readonly DesignAnnotation[];
    pinMode?: boolean;
    pickMode?: boolean;
    owner?: boolean;
    onpinclick: (frameId: string, x: number, y: number) => void;
    onaddframe?: (preset: 'desktop' | 'tablet' | 'mobile') => void;
    onopensource?: (frame: DesignFrame) => void;
    onduplicate?: (frame: DesignFrame) => void;
    ondelete?: (frameId: string) => void;
    onregisteriframe?: (frameId: string, el: HTMLIFrameElement | null) => void;
  } = $props();

  let stageEl = $state<HTMLDivElement | undefined>(undefined);
  let iframeEl = $state<HTMLIFrameElement | undefined>(undefined);
  let stageW = $state(340);

  let current = $derived(frames[Math.min(activeIndex, Math.max(0, frames.length - 1))] ?? null);
  let framePins = $derived(current ? annotations.filter((a) => a.frameId === current.id && !a.resolved) : []);
  let scale = $derived(current ? Math.min(1, Math.max(0, (stageW - 26) / Math.max(1, current.width))) : 1);

  let frameActionItems = $derived([
    { id: 'source', label: strings.design.frameOpenSource },
    { id: 'duplicate', label: strings.design.frameDuplicate },
    { id: 'delete', label: strings.design.frameDelete, danger: true }
  ]);

  $effect(() => {
    const fid = current?.id;
    const el = iframeEl ?? null;
    if (!fid || !onregisteriframe) return;
    onregisteriframe(fid, el);
    return () => onregisteriframe(fid, null);
  });

  $effect(() => {
    const node = stageEl;
    if (!node || typeof ResizeObserver === 'undefined') return;
    stageW = node.clientWidth || 340;
    let pending = 0;
    const ro = new ResizeObserver(() => {
      cancelAnimationFrame(pending);
      pending = requestAnimationFrame(() => { stageW = node.clientWidth || 340; });
    });
    ro.observe(node);
    return () => { ro.disconnect(); cancelAnimationFrame(pending); };
  });

  let swipe: { x: number; y: number } | null = null;

  function endSwipe(e: TouchEvent) {
    const touch = e.changedTouches[0];
    const start = swipe;
    swipe = null;
    if (!start || !touch) return;
    const dx = touch.clientX - start.x;
    if (Math.abs(dx) > Math.max(50, Math.abs(touch.clientY - start.y) * 1.5)) step(dx < 0 ? 1 : -1);
  }

  function step(delta: -1 | 1): void {
    if (frames.length === 0) return;
    activeIndex = (activeIndex + delta + frames.length) % frames.length;
  }

  function onTapStage(e: MouseEvent): void {
    if (!pinMode || !current) return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const x = Math.round((e.clientX - rect.left) / scale);
    const y = Math.round((e.clientY - rect.top) / scale);
    onpinclick(current.id, Math.max(0, Math.min(current.width, x)), Math.max(0, Math.min(current.height, y)));
  }

  function onFrameAction(id: string): void {
    if (!current) return;
    if (id === 'source') onopensource?.(current);
    else if (id === 'duplicate') onduplicate?.(current);
    else if (id === 'delete') ondelete?.(current.id);
  }
</script>

<div class="carousel" data-testid="design-carousel">
  {#if frames.length > 0}
    <div class="pills" role="tablist">
      {#each frames as frame, i (frame.id)}
        <button
          type="button"
          role="tab"
          aria-selected={i === activeIndex}
          class="pill"
          class:active={i === activeIndex}
          onclick={() => (activeIndex = i)}
        >
          {frame.title}
        </button>
      {/each}
    </div>
  {/if}

  <div class="stage-wrap" role="presentation" bind:this={stageEl}
    ontouchstart={(e) => {
      const touch = e.touches[0];
      swipe = touch && e.touches.length === 1 && !pinMode && !pickMode ? { x: touch.clientX, y: touch.clientY } : null;
    }}
    ontouchend={endSwipe}
  >
    {#if current}
      <div class="frame-meta">
        <span>{current.title}</span>
        <span class="dim">{current.width}×{current.height}</span>
        {#if owner}
          <Menu
            items={frameActionItems}
            onpick={onFrameAction}
            label={strings.design.moreActions}
            variant="chip"
          >
            <MoreHorizontal size={13} strokeWidth={1.8} />
          </Menu>
        {/if}
      </div>
      <div
        class="scaled-box"
        style="width: {Math.round(current.width * scale)}px; height: {Math.round(current.height * scale)}px;"
      >
        <div
          class="scaled-inner"
          style="width: {current.width}px; height: {current.height}px; transform: scale({scale});"
        >
          <iframe
            bind:this={iframeEl}
            class:review={!pickMode}
            title={current.title}
            sandbox="allow-scripts"
            srcdoc={srcdocs[current.id] ?? ''}
            width={current.width}
            height={current.height}
          ></iframe>
          {#if pinMode}
            <button type="button" class="tap-layer" aria-label={strings.design.toolPin} onclick={onTapStage}></button>
          {/if}
        </div>
        {#each framePins as pin (pin.id)}
          <span class="pin-dot" style="left: {pin.x * scale}px; top: {pin.y * scale}px;">{annotations.findIndex(a => a.id === pin.id) + 1}</span>
        {/each}
      </div>
    {:else}
      <div class="empty-frames" data-testid="design-no-frames">
        <h4>{strings.design.noFramesTitle}</h4>
        <p>{strings.design.noFramesBody}</p>
        {#if owner && onaddframe}
          <button type="button" class="add-btn" onclick={() => onaddframe('mobile')}>
            <Plus size={14} strokeWidth={1.8} /> {strings.design.addFrame}
          </button>
        {/if}
      </div>
    {/if}
  </div>

  {#if frames.length > 1}
    <div class="nav-bar">
      <button type="button" class="nav-btn" aria-label={strings.design.prevFrame} onclick={() => step(-1)}>
        <ChevronLeft size={16} strokeWidth={1.8} />
      </button>
      <span class="counter">{activeIndex + 1} / {frames.length}</span>
      <button type="button" class="nav-btn" aria-label={strings.design.nextFrame} onclick={() => step(1)}>
        <ChevronRight size={16} strokeWidth={1.8} />
      </button>
    </div>
  {/if}
</div>

<style>
  .carousel {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    background: var(--color-background);
  }

  .pills {
    display: flex;
    gap: 6px;
    padding: 8px 10px;
    overflow-x: auto;
    border-bottom: 1px solid var(--color-border);
    flex: none;
  }

  .pill {
    flex: none;
    height: 28px;
    padding: 0 10px;
    border-radius: 999px;
    border: 1px solid var(--color-border);
    background: var(--color-surface);
    color: var(--color-muted-foreground);
    font-size: 12px;
    cursor: pointer;
  }

  .pill:hover:not(:disabled) {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  .pill.active {
    background: var(--color-accent);
    color: var(--color-accent-ink);
    border-color: transparent;
  }

  .pill.active:hover:not(:disabled) {
    background: var(--color-control-primary-hover);
    color: var(--color-accent-ink);
  }

  .stage-wrap {
    flex: 1;
    min-height: 0;
    overflow: auto;
    touch-action: pan-y pinch-zoom;
    padding: 12px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
  }

  .frame-meta {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 12px;
    font-weight: 600;
    color: var(--color-foreground);
  }

  .empty-frames {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: 8px;
    padding: 24px;
    color: var(--color-muted-foreground);
  }

  .empty-frames h4 {
    margin: 0;
    font-size: 14px;
    color: var(--color-foreground);
  }

  .empty-frames p {
    margin: 0;
    font-size: 12px;
    max-width: 280px;
  }

  .add-btn {
    margin-top: 6px;
    height: 30px;
    padding: 0 12px;
    border-radius: var(--radius-sm);
    border: none;
    background: var(--color-accent);
    color: var(--color-accent-ink);
    font-size: 12px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    cursor: pointer;
  }

  .add-btn:hover:not(:disabled) {
    background: var(--color-control-primary-hover);
  }

  .dim {
    font-size: 11px;
    font-weight: 400;
    color: var(--color-subtle);
  }

  .scaled-box {
    position: relative;
    border-radius: var(--radius-md);
    border: 1px solid var(--color-border);
    overflow: hidden;
    flex: none;
  }

  .scaled-inner {
    position: relative;
    transform-origin: top left;
  }

  iframe {
    display: block;
    border: none;
    background: var(--color-background);
  }

  iframe.review {
    pointer-events: none;
  }

  .tap-layer {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    padding: 0;
    border: none;
    border-radius: 0;
    background: transparent;
    cursor: crosshair;
  }

  .tap-layer:hover:not(:disabled) {
    background: transparent;
  }

  .pin-dot {
    position: absolute;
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
    pointer-events: none;
  }

  .nav-bar {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 8px;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface);
  }

  .nav-btn {
    width: 32px;
    height: 32px;
    padding: 0;
    flex-shrink: 0;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    display: grid;
    place-items: center;
    cursor: pointer;
  }

  .nav-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .counter {
    font-size: 12px;
    color: var(--color-muted-foreground);
    font-variant-numeric: tabular-nums;
  }
</style>
