<script lang="ts">
  /**
   * Pictures and videos over the whole window, one at a time, with the others
   * of the thread a swipe or an arrow away (`lib/media-gallery.ts`). A picture
   * zooms under the pointer or fingers, with the controls or `+ - 0`, and pans once
   * zoomed; a video takes a player's usual keys (`videoKey`). Dragged down on
   * a phone, the viewer fades and closes. Share hands
   * the file to the system sheet where the browser can (Save Image on an
   * iPhone), and downloads it elsewhere. A click on the backdrop, Escape, the
   * close button or a phone's Back closes it, and the keyboard goes back to
   * what held it. The node moves under `<body>` so no scrolling list clips it.
   */
  import { onMount } from 'svelte';
  import { ChevronLeft, ChevronRight, Maximize2, Minus, Plus, X, Info } from '@lucide/svelte';
  import Notice from './Notice.svelte';
  import ViewerActions from './ViewerActions.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { focusedElement, isTab, restoreFocus, wrapTab } from '../lib/focus';
  import { chatCovers } from '../lib/keep-screen-on.svelte';
  import { longPress } from '../lib/long-press';
  import { mobileOverlay } from '../lib/mobile-history';
  import { glides } from '../lib/motion';
  import type { MediaItem } from '../lib/media-gallery';
  import { percent } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import {
    FITTED, MAX_SCALE, SLOP, bounded, dragAxis, dragFade, isDoubleTap, released, toggledZoom, wheelScale, zoomAround,
    type Point, type Tap, type View
  } from '../lib/viewer-gestures';

  let { items, index: start = 0, onclose }: { items: MediaItem[]; index?: number; onclose: () => void } = $props();
  // svelte-ignore state_referenced_locally
  let index = $state(Math.min(Math.max(start, 0), Math.max(items.length - 1, 0)));
  const item = $derived(items[index]!);
  const isImage = $derived(item.kind === 'image');
  let close = $state<HTMLButtonElement | undefined>(undefined);
  let actions: ReturnType<typeof ViewerActions>;
  let dialog: HTMLDivElement;
  let stage: HTMLDivElement;
  let view = $state<View>(FITTED);
  /** The finger's pull while it swipes sideways or drags down; zero at rest. */
  let pull = $state({ x: 0, y: 0 });
  /** Springing back or zooming from a button: the transform animates instead of following a finger. */
  let settling = $state(false);
  let natural = $state({ width: 0, height: 0 });
  let viewport = $state({ width: 0, height: 0 });
  let notice = $state('');
  let loadedOriginal = $state.raw<{ item: MediaItem; src: string } | null>(null);
  const source = $derived(item.load ? loadedOriginal?.item === item ? loadedOriginal.src : '' : item.src);
  const ready = $derived(source ? { ...item, src: source } : null);
  $effect(() => {
    const current = item;
    if (!current.load) return;
    let active = true;
    void current.load().then(src => {
      if (active) loadedOriginal = { item: current, src };
    }, () => {
      if (active) notice = strings.artifacts.mediaFailed;
    });
    return () => { active = false; loadedOriginal = null; };
  });

  // A bitmap is never enlarged past its pixels; a drawing (a diagram's Enlarge) fills the screen, sharp at any size.
  const fit = $derived(natural.width && viewport.width > 32 && viewport.height > 32
    ? Math.min(item.mimeType === 'image/svg+xml' ? Infinity : 1, (viewport.width - 32) / natural.width, (viewport.height - 32) / natural.height) : 1);
  const fitted = $derived({ width: natural.width * fit, height: natural.height * fit });
  const transform = $derived(`translate(${view.x + pull.x}px, ${view.y + pull.y}px) scale(${view.scale})`);
  const fade = $derived(dragFade(pull.y, viewport));

  function loaded(event: Event): void {
    const image = event.currentTarget as HTMLImageElement;
    natural = { width: image.naturalWidth, height: image.naturalHeight };
  }

  function portal(node: HTMLElement) {
    // Its code can arrive after Settings covered the conversation the picture is in.
    if (!node.closest('.settings-layer') && document.querySelector('.settings-layer.over')) onclose();
    document.body.append(node);
    document.body.classList.add('viewing-media');
    return { destroy() {
      node.remove();
      if (!document.body.querySelector(':scope > .viewer')) document.body.classList.remove('viewing-media');
    } };
  }

  const overlay = new Closing();
  overlay.show();
  $effect(() => { if (!overlay.shown) onclose(); });

  function dismiss(): void {
    if (!glides() || !dialog.getAnimations) onclose();
    else overlay.hide();
  }

  function show(next: number): void {
    if (next < 0 || next >= items.length || next === index) return;
    index = next;
    settling = false;
    lastTap = null;
    lastWheel = -Infinity;
    natural = { width: 0, height: 0 };
    view = FITTED;
    pull = { x: 0, y: 0 };
    notice = '';
    if (!isImage && focusedElement() === close) dialog.focus({ preventScroll: true });
  }

  function zoomTo(scale: number, focus: Point = { x: 0, y: 0 }): void {
    settling = true;
    view = bounded(scale <= 1 ? FITTED : zoomAround(view, Math.min(MAX_SCALE, scale), focus), fitted, viewport);
  }

  /** A point of the page, from the stage's centre. */
  function fromCentre(x: number, y: number): Point {
    const box = stage.getBoundingClientRect();
    return { x: x - box.left - box.width / 2, y: y - box.top - box.height / 2 };
  }

  // Gestures. Pointer events cover fingers, pens and the mouse alike; the
  // stage has `touch-action: none` so the browser neither scrolls nor zooms
  // the page under them.
  const pointers = new Map<number, Point>();
  let gesture: {
    kind: 'pan' | 'pinch' | 'drag';
    from: Point; view: View; at: number; touch: boolean;
    axis: 'x' | 'y' | null; distance: number; moved: boolean;
  } | null = null;
  let lastTap: Tap | null = null;
  /** A drag ends with a click on what is under it: that click must not close the viewer. */
  let swallowClick = false;

  function midpoint(): Point {
    const [a, b] = [...pointers.values()];
    return { x: (a!.x + b!.x) / 2, y: (a!.y + b!.y) / 2 };
  }

  function spread(): number {
    const [a, b] = [...pointers.values()];
    return Math.hypot(a!.x - b!.x, a!.y - b!.y);
  }

  function begin(): void {
    const touch = gesture?.touch ?? true;
    settling = false;
    if (pointers.size >= 2 && isImage) {
      gesture = { kind: 'pinch', from: midpoint(), view: { ...view }, at: performance.now(), touch, axis: null, distance: spread(), moved: true };
      pull = { x: 0, y: 0 };
      return;
    }
    const [point] = [...pointers.values()];
    gesture = { kind: view.scale > 1 ? 'pan' : 'drag', from: point!, view: { ...view }, at: performance.now(), touch, axis: null, distance: 0, moved: false };
  }

  function pointerdown(event: PointerEvent): void {
    if (contextMenu.current) { swallowClick = true; return; }
    if (event.button !== 0 || (event.target as Element).closest('video, .nav')) return;
    // Start dragging from the frame on screen, even during a wheel transition.
    if (settling && isImage && fitted.width && !pointers.size) {
      const box = stage.querySelector('img')?.getBoundingClientRect();
      if (box?.width) view = bounded({ ...fromCentre(box.left + box.width / 2, box.top + box.height / 2), scale: box.width / fitted.width }, fitted, viewport);
    }
    swallowClick = false;
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    begin();
    if (gesture) gesture.touch = event.pointerType !== 'mouse';
    if (pointers.size === 1) {
      window.addEventListener('pointermove', pointermove);
      window.addEventListener('pointerup', pointerup);
      window.addEventListener('pointercancel', pointerup);
    }
  }

  function pointermove(event: PointerEvent): void {
    if (!pointers.has(event.pointerId) || !gesture) return;
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (gesture.kind === 'pinch' && pointers.size >= 2) {
      const scale = Math.min(MAX_SCALE * 1.15, Math.max(0.6, gesture.view.scale * spread() / Math.max(gesture.distance, 1)));
      const mid = midpoint();
      const focus = fromCentre(gesture.from.x, gesture.from.y);
      const zoomed = zoomAround(gesture.view, scale, focus);
      view = { scale, x: zoomed.x + mid.x - gesture.from.x, y: zoomed.y + mid.y - gesture.from.y };
      return;
    }
    const [point] = [...pointers.values()];
    const dx = point!.x - gesture.from.x;
    const dy = point!.y - gesture.from.y;
    if (!gesture.moved && Math.hypot(dx, dy) >= SLOP) gesture.moved = true;
    if (gesture.kind === 'pan') {
      view = bounded({ scale: gesture.view.scale, x: gesture.view.x + dx, y: gesture.view.y + dy }, fitted, viewport);
      return;
    }
    // Fitted: a finger swipes to the next picture or drags the viewer closed; the mouse has arrows for that.
    if (!gesture.touch) return;
    gesture.axis ??= dragAxis(dx, dy);
    if (gesture.axis === 'x') pull = { x: items.length > 1 ? dx : dx / 4, y: 0 };
    else if (gesture.axis === 'y') pull = { x: 0, y: Math.max(0, dy) };
  }

  function pointerup(event: PointerEvent): void {
    if (!pointers.has(event.pointerId)) return;
    const point = pointers.get(event.pointerId)!;
    pointers.delete(event.pointerId);
    const ended = gesture;
    if (pointers.size > 0) {
      // One finger of a pinch lifted: the other pans on from where it is.
      if (ended?.kind === 'pinch') view = bounded(view, fitted, viewport);
      begin();
      if (gesture && ended) gesture.moved = true;
      return;
    }
    window.removeEventListener('pointermove', pointermove);
    window.removeEventListener('pointerup', pointerup);
    window.removeEventListener('pointercancel', pointerup);
    gesture = null;
    if (!ended) return;
    settling = true;
    if (ended.kind === 'pinch') {
      view = view.scale < 1.05 ? FITTED : bounded(view, fitted, viewport);
      swallowClick = true;
      return;
    }
    if (ended.moved) {
      swallowClick = true;
      lastTap = null;
      if (ended.kind === 'drag' && ended.axis !== null && event.type === 'pointerup') {
        const outcome = released(ended.axis, point.x - ended.from.x, point.y - ended.from.y, performance.now() - ended.at, viewport);
        if (outcome === 'close') { dismiss(); return; }
        if (outcome === 'next') show(index + 1);
        if (outcome === 'previous') show(index - 1);
      }
      pull = { x: 0, y: 0 };
      return;
    }
    if (contextMenu.current || event.type === 'pointercancel') { lastTap = null; return; }
    // A tap. Two in a row on the picture zoom in there, or back out.
    const tap = { x: point.x, y: point.y, at: performance.now() };
    const onPicture = (event.target as Element).closest?.('img') !== null;
    if (isImage && onPicture && isDoubleTap(lastTap, tap)) {
      lastTap = null;
      view = bounded(toggledZoom(view, fromCentre(tap.x, tap.y)), fitted, viewport);
      swallowClick = true;
      return;
    }
    lastTap = tap;
  }

  function backdrop(): void {
    if (swallowClick) { swallowClick = false; return; }
    dismiss();
  }

  let lastWheel = -Infinity;
  let horizontal = false;
  function wheel(event: WheelEvent): void {
    if (!isImage) return;
    event.preventDefault();
    if (pointers.size || contextMenu.current) return;
    const focus = fromCentre(event.clientX, event.clientY);
    // Keep the dominant axis for the gesture. A trackpad drifts by fractions
    // of a pixel and can send a vertical-only event mid-pan.
    if (event.timeStamp - lastWheel > 180) horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
    lastWheel = event.timeStamp;
    // A trackpad pinch already supplies intermediate frames.
    if (event.ctrlKey) {
      settling = false;
      view = bounded(zoomAround(view, wheelScale(view.scale, event), focus), fitted, viewport);
    } else if (horizontal || event.shiftKey) {
      settling = false;
      const dx = event.shiftKey ? event.deltaX || event.deltaY : event.deltaX;
      view = bounded({ ...view, x: view.x - dx, y: view.y - (event.shiftKey ? 0 : event.deltaY) }, fitted, viewport);
    } else {
      zoomTo(wheelScale(view.scale, event), focus);
    }
  }

  function menu(event: MouseEvent): void {
    if (!(event.target as Element).closest('img, video')) return;
    if (pointers.size > 1 || gesture?.moved) { event.preventDefault(); return; }
    lastTap = null;
    actions.openMenu(event);
  }

  onMount(() => {
    const previous = focusedElement();
    // Space plays a video: on Close it would press it.
    (isImage ? close : dialog)?.focus({ preventScroll: true });
    const leave = mobileOverlay(dismiss);
    const measure = () => {
      viewport = { width: stage.clientWidth, height: stage.clientHeight };
      view = bounded(view, fitted, viewport);
    };
    measure();
    const observer = new ResizeObserver(measure); observer.observe(stage);
    stage.addEventListener('wheel', wheel, { passive: false });
    // Over the whole window it hides the conversation, so the screen it kept lit may sleep (`lib/keep-screen-on.svelte.ts`).
    // Counted last: nothing above can throw past it and leave the count with no cleanup to take it back.
    chatCovers.open++;
    return () => {
      observer.disconnect();
      stage.removeEventListener('wheel', wheel);
      window.removeEventListener('pointermove', pointermove);
      window.removeEventListener('pointerup', pointerup);
      window.removeEventListener('pointercancel', pointerup);
      leave();
      chatCovers.open--;
      restoreFocus(previous);
    };
  });

  /** Space or K plays, J and L skip 10 s, M mutes, F fills the screen. The arrows seek unless they walk a gallery. */
  function videoKey(event: KeyboardEvent): boolean {
    const video = stage.querySelector('video');
    if (!video || event.ctrlKey || event.metaKey || event.altKey) return false;
    const target = event.target as Element | null;
    const key = event.key.toLowerCase();
    if (key === ' ' && target?.closest?.('button')) return false;
    const arrows = items.length === 1 || target === video;
    const skip = key === 'j' ? -10 : key === 'l' ? 10 : !arrows ? 0 : key === 'arrowleft' ? -5 : key === 'arrowright' ? 5 : 0;
    if (skip) video.currentTime = Math.max(0, Math.min(video.duration || 0, video.currentTime + skip));
    else if (![' ', 'k', 'm', 'f'].includes(key)) return false;
    else if (event.repeat) return true;
    else if (key === 'm') video.muted = !video.muted;
    else if (key === 'f') void (document.fullscreenElement ? document.exitFullscreen() : video.requestFullscreen?.())?.catch(() => {});
    else if (video.paused) void video.play()?.catch(() => {});
    else video.pause();
    return true;
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented) return;
    if (contextMenu.current) {
      if (isTab(event)) { event.preventDefault(); contextMenu.close(); }
      return;
    }
    if (isTab(event)) { wrapTab(event, dialog); return; }
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
      event.preventDefault(); event.stopPropagation();
      actions.openMenu();
      return;
    }
    actions.shortcut(event);
    if (isImage && !event.ctrlKey && !event.metaKey && !event.altKey && ['+', '=', '-', '0'].includes(event.key)) {
      event.preventDefault(); event.stopPropagation();
      zoomTo(event.key === '0' ? 1 : view.scale + (event.key === '-' ? -0.5 : 0.5));
      return;
    }
    if (videoKey(event)) { event.preventDefault(); event.stopPropagation(); return; }
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      event.preventDefault(); event.stopPropagation();
      show(index + (event.key === 'ArrowLeft' ? -1 : 1));
      return;
    }
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  }
</script>

<!-- Only Settings opening over the chat presses the page's body, which the viewer covers: `App.svelte`. -->
<svelte:window onkeydowncapture={onkeydown} onpointerdown={event => { if (event.target === document.body) dismiss(); }} />

<div class="viewer" class:closing={overlay.closing} bind:this={dialog} use:portal use:overlay.attach onanimationend={overlay.end}
  role="dialog" tabindex="-1" aria-modal="true" aria-label={item.name || strings.media.viewer} data-testid="image-viewer">
  <div class="shade" style:opacity={1 - fade}></div>
  <div class="toolbar" style:opacity={1 - fade}>
    <div class="caption surface">
      <span class="name ui-label" title={item.name}>{item.name}</span>
      {#if natural.width}<span class="size">{natural.width} × {natural.height}</span>{/if}
      {#if items.length > 1}<span class="position" data-testid="image-viewer-position">{fill(strings.media.position, { index: String(index + 1), total: String(items.length) })}</span>{/if}
    </div>
    <div class="tools surface">
      <ViewerActions bind:this={actions} {ready} bind:notice />
      <button type="button" class="ghost icon" bind:this={close} aria-label={strings.common.close} title={strings.common.close} onclick={dismiss} data-testid="image-viewer-close"><X size={18} /></button>
    </div>
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="stage" class:video={!isImage} bind:this={stage} onpointerdown={pointerdown} oncontextmenu={menu}
    use:longPress={target => target.matches('img')} data-testid="image-viewer-stage" data-wheel-zoom={isImage ? '' : undefined}>
    <button type="button" class="backdrop" tabindex="-1" aria-label={strings.artifacts.closeImage} onclick={backdrop}></button>
    {#key index}
      {#if isImage && source}
        <img src={source} alt={item.name} draggable="false" onload={loaded} onerror={() => notice = strings.artifacts.mediaFailed} class:settling class:sized={fitted.width > 0} class:zoomed={view.scale > 1}
          style:width={fitted.width ? `${fitted.width}px` : undefined} style:height={fitted.height ? `${fitted.height}px` : undefined}
          style:transform ontransitionend={() => settling = false} />
      {:else if !isImage && source}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video src={source} aria-label={item.name} controls tabindex="0" playsinline preload="metadata" class:settling style:transform ontransitionend={() => settling = false}></video>
      {/if}
    {/key}
    {#if items.length > 1}
      <button type="button" class="nav previous" onclick={() => show(index - 1)} disabled={index === 0} aria-label={strings.media.previous} title={strings.media.previous} data-testid="image-viewer-previous"><ChevronLeft size={22} /></button>
      <button type="button" class="nav next" onclick={() => show(index + 1)} disabled={index === items.length - 1} aria-label={strings.media.next} title={strings.media.next} data-testid="image-viewer-next"><ChevronRight size={22} /></button>
    {/if}
  </div>
  {#if isImage}
    <div class="zoom surface" style:opacity={1 - fade}>
      <button type="button" class="ghost icon" onclick={() => zoomTo(view.scale - 0.5)} disabled={view.scale <= 1} aria-label={strings.artifacts.zoomOut} title={strings.artifacts.zoomOut}><Minus size={17} /></button>
      <button type="button" class="ghost fit" onclick={() => zoomTo(1)} aria-label={strings.artifacts.fitImage} title={strings.artifacts.fitImage}><Maximize2 size={16} /><span class="ui-label">{percent(view.scale * 100)}</span></button>
      <button type="button" class="ghost icon" onclick={() => zoomTo(view.scale + 0.5)} disabled={view.scale >= MAX_SCALE} aria-label={strings.artifacts.zoomIn} title={strings.artifacts.zoomIn}><Plus size={17} /></button>
    </div>
  {/if}
  {#if notice}<div class="notice"><Notice icon={Info} floating testid="image-viewer-notice" detail={notice} /></div>{/if}
</div>

<style>
  /* One blur over the whole workspace: blurred piece by piece, every pill, card
     and rule kept a sharp outline around soft text. The viewer and the shared
     context menu live outside the workspace. */
  :global(body.viewing-media #app > :is(.app, .notify-corner, [data-region=tour])) { filter: blur(8px); }
  :global(body.viewing-media #app > .app) { opacity: 0.8; }
  .viewer {
    --edge: 16px;
    --tool: var(--control);
    position: fixed;
    inset: 0;
    z-index: 55;
    display: flex;
    flex-direction: column;
    padding: max(var(--edge), env(safe-area-inset-top)) 0 max(var(--edge), env(safe-area-inset-bottom));
    outline: none;
    animation: appear var(--dur-2) ease-out var(--motion-lead);
  }
  .viewer.closing { animation: disappear var(--dur-2) ease-in var(--motion-lead) forwards; }
  .shade { position: absolute; inset: 0; background: var(--sheet-scrim); }
  .toolbar {
    position: relative;
    z-index: 1;
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 0 max(var(--edge), env(safe-area-inset-right)) 0 max(var(--edge), env(safe-area-inset-left));
    pointer-events: none;
  }
  .surface, .nav {
    border: 1px solid var(--color-border);
    border-radius: var(--radius-full);
    background: var(--overlay-surface);
    box-shadow: var(--shadow-e2);
  }
  .surface { display: flex; align-items: center; gap: 2px; padding: 4px; pointer-events: auto; }
  .surface :global(button) { min-width: var(--tool); min-height: var(--tool); border-radius: var(--radius-full); }
  .caption { min-width: 0; gap: 10px; padding-inline: 16px; font-size: var(--text-sm); font-variant-numeric: tabular-nums; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
  .size, .position { flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .position { padding-left: 10px; border-left: 1px solid var(--color-border); }
  .zoom { position: relative; align-self: center; }
  .fit { font-variant-numeric: tabular-nums; width: 82px; font-size: var(--text-sm); }
  .stage { position: relative; flex: 1; min-height: 0; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; overflow: hidden; touch-action: none; overscroll-behavior: contain; }
  .backdrop { position: fixed; inset: 0; width: 100%; height: 100%; padding: 0; border: 0; border-radius: 0; background: none; cursor: zoom-out; }
  .backdrop:hover:not(:disabled) { background: none; }
  img, video { position: relative; grid-area: 1 / 1; max-width: calc(100% - 32px); max-height: calc(100% - 32px); object-fit: contain; border-radius: var(--radius-md); box-shadow: var(--shadow-e3); transform-origin: center; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; }
  /* Once its size is known the picture is sized to fit, and a zoom may take it past the stage. */
  img.sized { max-width: none; max-height: none; animation: reveal var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  img.zoomed { cursor: grab; }
  img.zoomed:active { cursor: grabbing; }
  .settling { transition: transform var(--dur-2) var(--ease-out-quint); }
  .nav { position: absolute; top: 50%; translate: 0 -50%; display: grid; place-items: center; width: var(--control-touch); height: var(--control-touch); padding: 0; }
  .nav:disabled { opacity: 0; pointer-events: none; }
  .previous { left: var(--edge); }
  .next { right: var(--edge); }
  .notice { position: absolute; left: 50%; bottom: calc(max(var(--edge), env(safe-area-inset-bottom)) + var(--tool) + 24px); translate: -50% 0; max-width: calc(100% - 32px); }
  @keyframes appear { from { opacity: 0; } }
  @keyframes disappear { to { opacity: 0; } }
  @keyframes reveal { from { scale: 0.97; opacity: 0; } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .viewer { --edge: 10px; --tool: var(--control-touch); }
    .caption { gap: 2px; padding-inline: 14px; flex-direction: column; justify-content: center; align-items: start; border-radius: var(--radius-xl); }
    .name { max-width: 100%; }
    .position { padding-left: 0; border-left: none; }
    .size { display: none; }
  }
  @media (max-height: 500px) and (pointer: coarse) { .zoom { display: none; } }
  /* A phone swipes between pictures. A press on a video goes to its controls, so it keeps the arrows. */
  @media (hover: none) and (max-width: 720px), (hover: none) and (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .stage:not(.video) .nav { display: none; } }
</style>
