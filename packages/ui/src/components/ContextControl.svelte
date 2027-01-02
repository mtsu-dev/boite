<script lang="ts">
  import { onDestroy } from 'svelte';
  import { Clock } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { effectiveCompaction, threadActive } from '@boite/contracts';
  import { strings } from '../lib/strings';
  import { contextPercent, contextLevel } from '../lib/tokens';
  import { Closing } from '../lib/closing.svelte';
  import { contextPopup } from '../lib/idle-parts';
  import { cacheSpan, promptCacheState, PROMPT_CACHE_TICK_MS } from '../lib/prompt-cache';
  /**
   * The context's one form, desktop and phone: a small ring filled by what is
   * used and, from 70% used, the words "28% context left".
   * A hover or a click opens the details even when only the ring is shown.
   * Tab only passes by: Enter or Space opens them, one Escape shuts them.
   */
  let { store }: { store: Store } = $props();
  let root = $state<HTMLDivElement>();
  const popup = new Closing();
  let readingExpanded = $state(false);
  $effect(() => { if (!popup.open) readingExpanded = false; });
  let leave: ReturnType<typeof setTimeout> | undefined;
  const thread = $derived(store.openThread);
  const context = $derived(thread?.context ?? null);
  const autoCompact = $derived(store.settings && thread ? effectiveCompaction(store.settings, thread).autoCompact : null);
  const percent = $derived(context ? contextPercent(context, autoCompact) : null);
  /** The thread whose last request is shown; it stays the one opened even if the user navigates. */
  let shapeOf = $state<string | null>(null);
  /** Loaded on first use: the view stays out of the startup chunk. */
  let ShapeDialog = $state.raw<typeof import('./AgentShapeDialog.svelte').default | null>(null);
  function showShape() {
    if (!thread) return;
    const id = thread.id;
    popup.hide();
    // Offline, or after an update removed the old chunk, the dialog cannot load: say so.
    void import('./AgentShapeDialog.svelte').then(module => { ShapeDialog = module.default; shapeOf = id; })
      .catch((error: unknown) => store.reportError(error, 'minor'));
  }
  // A running turn may refresh the cache. Hide the old timer until it finishes.
  let now = $state(Date.now());
  const activeTurn = $derived(thread ? threadActive(thread.status) : false);
  const cache = $derived(!activeTurn ? thread?.promptCache ?? null : null);
  const cacheNow = $derived(cache && thread ? promptCacheState(cache, thread, now) : null);
  $effect(() => {
    if (!cache) return;
    now = Date.now();
    let tick: ReturnType<typeof setInterval> | null = null;
    const start = () => { if (tick === null && !document.hidden) tick = setInterval(() => { now = Date.now(); }, PROMPT_CACHE_TICK_MS); };
    const stop = () => { if (tick !== null) { clearInterval(tick); tick = null; } };
    const onVisibility = () => { if (document.hidden) stop(); else { now = Date.now(); start(); } };
    document.addEventListener('visibilitychange', onVisibility);
    start();
    return () => { stop(); document.removeEventListener('visibilitychange', onVisibility); };
  });
  const remaining = (seconds: number) => { const span = cacheSpan(seconds); return span.unit === 'hours' ? strings.thread.hours(span.n) : strings.thread.minutes(span.n); };
  const cacheLabel = $derived(!cacheNow ? null : cacheNow.kind === 'cold' ? strings.thread.cacheChipCold
    : cacheNow.kind === 'maybe' ? strings.thread.cacheChipMaybe(remaining(cacheNow.secondsLeft))
    : strings.thread.cacheChipWarm(remaining(cacheNow.secondsLeft)));
  // The details are their own chunk (`ContextPopup`): a hover or a focus fetches them if the idle prefetch did not.
  function show() { clearTimeout(leave); void contextPopup.load().catch((error: unknown) => store.reportError(error, 'minor')); popup.show(); }
  const left = $derived(percent === null ? null : 100 - Math.round(percent));
  /** The meter's name with its number, said on hover and to screen readers: a bare percent names nothing. */
  /** Compacted, not measured since: the ring shows no fill rather than the old, too high count. */
  const pending = $derived(context?.pending === true);
  /** Nothing filled, measured or not: the outline alone says the meter is there. */
  const empty = $derived(pending || !percent);
  const named = $derived(pending ? strings.thread.contextPending : left === null ? strings.thread.contextDetails : strings.thread.contextLeftNamed(String(left)));
  /** A mouse that rests here opens the details. A tap brings its own pointer first: opened by that, the sheet's backdrop took the click and shut it. */
  function hover(event: PointerEvent) { if (event.pointerType === 'mouse') show(); }
  function hideLater() { clearTimeout(leave); leave = setTimeout(() => { if (!root?.contains(document.activeElement)) popup.hide(); }, 180); }
  onDestroy(() => clearTimeout(leave));
  /**
   * Captured on the window, ahead of App's own listener there and of the
   * composer's: the Escape that shuts this popup is spent on it and never
   * also stops the running turn.
   */
  function closeOnEscape(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !popup.open) return;
    event.preventDefault();
    event.stopPropagation();
    if (readingExpanded) readingExpanded = false;
    else popup.hide();
  }
</script>

<svelte:window onpointerdown={event => { if (event.target instanceof Node && !root?.contains(event.target)) popup.hide(); }} onkeydowncapture={closeOnEscape} />
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="context" bind:this={root} data-testid="context-meter" data-percent={percent ?? ''} data-level={contextLevel(percent)} data-pending={pending || undefined} data-empty={empty || undefined} onpointerenter={hover} onpointerleave={(event) => { if (event.pointerType === 'mouse') hideLater(); }} onfocusout={hideLater}>
  <button type="button" class="trigger ghost" data-testid="context-trigger" title={[named, cacheLabel].filter(Boolean).join(', ')} aria-label={[named, cacheLabel].filter(Boolean).join(', ')} aria-expanded={popup.open} aria-haspopup="dialog" onclick={show}>
    <!-- A still ring filled by the share used, grey like the words, never the accent of a spinner. -->
    <svg class="ring" width="14" height="14" viewBox="0 0 14 14" aria-hidden="true"><circle class="track" cx="7" cy="7" r="5.25" /><circle class="used" cx="7" cy="7" r="5.25" pathLength="100" stroke-dasharray="{percent ?? 0} 100" /></svg>
    {#if left !== null && left <= 30}
    <span class="percent ui-label" aria-hidden="true">{strings.thread.contextLeft(String(left))}</span>
    {#if cacheNow}
      <span class="cache-chip num" data-testid="prompt-cache" data-state={cacheNow.kind} class:low={cacheNow.kind !== 'cold' && cacheNow.secondsLeft <= 300} aria-hidden="true">
        <Clock size={13} strokeWidth={1.75} /><span class="ui-label">{cacheNow.kind === 'cold' ? strings.thread.cacheColdChip : remaining(cacheNow.secondsLeft)}</span>
      </span>
    {/if}
    {/if}
  </button>
  {#if popup.shown && contextPopup.current}
    <contextPopup.current {store} {popup} target={() => root ?? null} {percent} {autoCompact} {cache} {cacheNow} {remaining} bind:readingExpanded onshape={showShape} />
  {/if}
</div>
{#if shapeOf && ShapeDialog}<ShapeDialog {store} threadId={shapeOf} onclose={() => { shapeOf = null; }} />{/if}

<style>
  /* Figures in the sans, on even columns: mono is for code only. */
  .num { font-variant-numeric: tabular-nums; }
  .context { position: relative; flex: none; color: var(--color-muted-foreground); }
  .trigger { display: flex; align-items: center; gap: 5px; height: var(--control-sm); padding: 0 8px; border-radius: var(--radius-md); color: inherit; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .trigger { min-width: var(--touch-target); min-height: var(--touch-target); justify-content: center; padding: 0 6px; } }
  /* The ring and the words in neutral ink, grey however full until the window
     is nearly spent (90%), then the caution ink: never the accent, never a warning early. */
  .ring { flex: none; transform: rotate(-90deg); }
  .ring circle { fill: none; stroke: currentColor; stroke-width: 2; }
  .ring .track { opacity: .28; }
  /* Empty, before a first measurement or a compacted size: a solid outline in the words' ink, nothing filled.
     A faint or broken one read as no meter at all. */
  [data-empty] .ring .track { opacity: .7; }
  /* A zero-length dash with round caps still paints a dot. */
  [data-empty] .ring .used { display: none; }
  .ring .used { stroke-linecap: round; }
  .percent { font-size: var(--text-xs); font-variant-numeric: tabular-nums; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  [data-level='full'] .trigger { color: var(--color-caution); }
  .cache-chip { display: flex; flex: none; align-items: center; gap: 3px; margin-left: 4px; font-size: var(--text-xs); }
  /* Beside an open panel, French words left the agent's own name one letter, and a 320 px phone cannot hold them
     beside the percentage: a cold cache keeps its clock, named by the tooltip. */
  @container composer (max-width: 330px) or ((min-width: 480px) and (max-width: 680px)) { :global(html:lang(fr)) .cache-chip[data-state='cold'] .ui-label { display: none; } }
  .cache-chip[data-state='warm'] :global(svg) { color: var(--color-success); }
  .cache-chip[data-state='maybe'] :global(svg), .cache-chip.low :global(svg) { color: var(--color-caution); }
</style>
