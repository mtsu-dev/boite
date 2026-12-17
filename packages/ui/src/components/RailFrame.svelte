<script lang="ts">
  import { dragWindow } from '../lib/window-drag';
  import { untrack, type Snippet } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import type { Store } from '../lib/store.svelte';
  import { clampSidebar, SIDEBAR_DEFAULT, SIDEBAR_MIN, sidebarMax, visibleSidebarWidth } from '../lib/prefs';
  import { strings } from '../lib/strings';
  import { pinnedQuotas } from '../lib/pinned-quotas.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import ResizeHandle from './ResizeHandle.svelte';
  import SidebarFoot from './SidebarFoot.svelte';

  /**
   * The column at the window's left edge, for the thread list and the narrow
   * window's Mochis list alike: one width the user drags, one fold from the
   * title bar, the head on top and the rows in one scroll. On a desktop it
   * reaches the window's top, its head level with the main column's bar; its
   * foot holds Activity, the machines, the limits and Settings (SidebarFoot.svelte).
   *
   * `drawer` is the thread list's phone form, a sheet over the chat; the Agents
   * list is a whole screen on a phone and stays in the flow.
   */
  let {
    store,
    kind,
    label,
    testid,
    drawer = false,
    absent = false,
    scroller = $bindable(),
    onscroll,
    head,
    children
  }: {
    store: Store;
    kind: 'sidebar' | 'agents-rail';
    label?: string;
    testid?: string;
    drawer?: boolean;
    /** No column on a desktop: nothing to list yet (lib/list-absent.ts). */
    absent?: boolean;
    scroller?: HTMLDivElement;
    onscroll?: () => void;
    head: Snippet;
    children: Snippet;
  } = $props();

  let rail = $state<HTMLElement | undefined>(undefined);
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  let dockVisible = $derived(phone.current ? kind === 'sidebar' && store.sidebarOpen : !store.sidebarCollapsed);
  const railPage = $derived(kind === 'agents-rail' ? 'agents' : 'chat');
  const agentsColumn = $derived(kind === 'agents-rail' && !drawer);
  const maxWidth = $derived(sidebarMax(railPage, drawer));
  const width = $derived(visibleSidebarWidth({ sidebarWidth: store.sidebarWidth, agentsSidebarWidth: store.agentsSidebarWidth, page: railPage }, drawer));
  let folded: boolean | undefined;
  /**
   * Whether this list was folded since it was drawn. Only then does its
   * arrival slide in from the window's edge: a list drawn by a page change
   * (Threads to Agents, back from Settings) or at boot replaces the one that
   * stood there, so it stands still and only its rows change.
   */
  let wasFolded = $state(untrack(() => store.sidebarCollapsed));
  let sliding: ReturnType<typeof setTimeout> | undefined;
  let marked: HTMLElement[] = [];

  function unmark(): void {
    clearTimeout(sliding);
    for (const element of marked) delete element.dataset.railSliding;
    marked = [];
  }

  /**
   * Marks the body row while the list folds or unfolds, so the chat card's own
   * left gap eases in step (app.css), and the main column's bar beside it,
   * whose left end follows; the boot and a page change move both at once. An attribute, since Svelte rewrites the row's class list. Before
   * the DOM update, so the mark and the fold reach the same style pass.
   */
  $effect.pre(() => {
    const now = store.sidebarCollapsed;
    const was = folded;
    folded = now;
    if (now) wasFolded = true;
    const row = untrack(() => rail)?.parentElement;
    if (was === undefined || was === now || !row) return;
    unmark();
    row.dataset.railSliding = '';
    const bar = row.parentElement?.querySelector<HTMLElement>(':scope > .titlebar');
    if (bar) bar.dataset.railSliding = now ? 'out' : 'in';
    marked = bar ? [row, bar] : [row];
    sliding = setTimeout(unmark, 600);
  });

  // Gone before the slide ends (Settings opened at once): the row's next gap
  // change, a page change, must not ease.
  $effect(() => unmark);

  let resizeFrom = 0;
  let resizeAgentsBefore: number | null = null;
  /** Rows scrolled under the head: the fade deepens, and the agents column shows its separator. */
  let scrolled = $state(false);

  /** Rows below the foot: the list melts into its edge over a deep fade, and the limits line under it takes a
   *  hairline, the head's mirror, so it stands on its own ground. At the list's end both go: the last row reads
   *  whole, right over the line, with no fade and no room left for one. */
  let endSentinel = $state<HTMLSpanElement | undefined>(undefined);
  let more = $state(false);
  $effect(() => {
    const box = scroller;
    const sentinel = endSentinel;
    if (!box || !sentinel) return;
    if (typeof IntersectionObserver !== 'undefined') {
      const observer = new IntersectionObserver(
        (entries) => {
          const entry = entries.at(-1);
          if (!entry) return;
          const rootBottom = entry.rootBounds?.bottom ?? 0;
          const rootHeight = entry.rootBounds?.height ?? 0;
          more = rootHeight > 0 && !entry.isIntersecting && entry.boundingClientRect.top > rootBottom - 1;
        },
        { root: box, rootMargin: '0px 0px 1px 0px', threshold: 0 }
      );
      observer.observe(sentinel);
      return () => observer.disconnect();
    }
    let frame = 0;
    const measure = () => { frame = 0; more = box.scrollTop + box.clientHeight < box.scrollHeight - 1; };
    const later = () => { if (!frame) frame = requestAnimationFrame(measure); };
    const resized = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(later);
    const changed = new MutationObserver(later);
    resized?.observe(box);
    changed.observe(box, { childList: true, subtree: true });
    box.addEventListener('scroll', later, { passive: true });
    measure();
    return () => { cancelAnimationFrame(frame); resized?.disconnect(); changed.disconnect(); box.removeEventListener('scroll', later); };
  });

  /**
   * The column reaches the window's top, beside the title bar: the band above its head and the head's empty parts
   * drag the window as the bar's do. The rows and the resize handle keep their own presses.
   */
  function dragTop(event: MouseEvent) {
    if (event.target instanceof Element && event.target.closest('.scroll, .sidebar-foot, [role=separator], [role=radio], [role=radiogroup]')) return;
    dragWindow(event);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside
  bind:this={rail}
  class="rail {kind}"
  class:drawer
  class:open={drawer && store.sidebarOpen}
  class:collapsed={store.sidebarCollapsed}
  class:absent
  class:more
  aria-hidden={absent ? 'true' : undefined}
  class:was-folded={wasFolded}
  style:--sidebar-width={`${width}px`}
  aria-label={label}
  data-testid={testid}
  data-region={kind === 'sidebar' ? 'sidebar' : undefined}
  data-quota-dock-target=""
  onmousedown={dragTop}
>
  <div class="views" class:scrolled>{@render head()}</div>
  <div class="scroll" class:scrolled data-project-list={kind === 'sidebar' ? '' : undefined} bind:this={scroller}
    onscroll={() => { scrolled = (scroller?.scrollTop ?? 0) > 0; onscroll?.(); }}>
    {@render children()}
    <span class="scroll-end" aria-hidden="true" bind:this={endSentinel}></span>
  </div>
  {#if (store.page === 'chat' || store.page === 'agents') && dockVisible && pinnedQuotas.current.pinned && pinnedQuotas.wantsDock(store)}
    <Deferred part={parts.PinnedQuota} quiet>{#snippet children(PinnedQuota)}<PinnedQuota {store} dock />{/snippet}</Deferred>
  {/if}
  <!-- Below 720 pixels the drawer's foot keeps only the update button, and its card opens as a sheet. -->
  {#if drawer && phone.current}
    <div class="foot"><Deferred part={parts.UpdatesNotice} quiet>{#snippet children(UpdatesNotice)}<UpdatesNotice />{/snippet}</Deferred></div>
  {:else if !phone.current && !absent && !store.sidebarCollapsed}
    <SidebarFoot {store} />
  {/if}
  <div class="resize">
    <ResizeHandle
      orientation="vertical"
      edge="right"
      label={strings.sidebar.resize}
      testid={kind === 'sidebar' ? 'sidebar-resize' : 'agents-resize'}
      value={width}
      min={SIDEBAR_MIN}
      max={maxWidth}
      onstart={() => { resizeFrom = width; resizeAgentsBefore = store.agentsSidebarWidth; }}
      onmove={(delta) => {
        const next = clampSidebar(resizeFrom + delta, maxWidth);
        if (agentsColumn) store.agentsSidebarWidth = next === resizeFrom && resizeAgentsBefore === null ? null : next;
        else store.sidebarWidth = next;
      }}
      onend={() => {
        if (agentsColumn) {
          if (store.agentsSidebarWidth !== resizeAgentsBefore) store.setAgentsSidebarWidth(store.agentsSidebarWidth);
        } else {
          store.setSidebarWidth(store.sidebarWidth);
        }
      }}
      onstep={(delta) => {
        const next = clampSidebar(width + delta, maxWidth);
        if (agentsColumn) {
          if (next !== width) store.setAgentsSidebarWidth(next);
        } else {
          store.setSidebarWidth(next);
        }
      }}
      onreset={() => {
        if (agentsColumn) store.setAgentsSidebarWidth(store.sidebarWidth >= maxWidth ? null : clampSidebar(SIDEBAR_DEFAULT, maxWidth));
        else store.setSidebarWidth(SIDEBAR_DEFAULT);
      }}
    />
  </div>
</aside>

<style>
  /* Typed, so the foot's fade eases away when the list reaches its end instead of jumping. */
  @property --foot { syntax: '<length>'; inherits: false; initial-value: 0px; }
  /* The container name `sidebar` is also read by Sidebar.svelte's narrow-column layout. */
  .rail {
    container: sidebar / inline-size;
    position: relative;
    width: var(--sidebar-width);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .views { margin: 0 8px; border-bottom: 1px solid transparent; transition: border-color var(--motion-duration) var(--motion-curve); }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    /* No rule above or below the rows: they fade out under the head and the
       foot. The fade is exactly the padding, so at rest it covers nothing; a
       mask, not a scroll-driven animation, because tests and closing elements
       wait on every running animation and that one would never end. */
    /* On top, the shared edge (app.css `--scroll-edge`). At the foot a deeper one, a row's height (`--foot`), only
       while rows lie below: a row leaving the list dissolves over its whole height, down to nothing at the edge,
       so no hard line ever slices it and no row is held back to leave a hole. */
    --fade: var(--scroll-edge);
    --foot: 0px;
    /* Shorter on top: the head's tools sit right above, and a deeper fade
       there opened a wider gap under them than between them and the switch. */
    --fade-top: 3px;
    /* Symmetric 8 px sides in the mobile drawer; on desktop the frame gap provides the right inset. */
    padding: var(--fade-top) 8px 6px;
    /* A row the keyboard reaches scrolls clear of both fades, never read through one. */
    scroll-padding-block: calc(var(--fade-top) + 4px) calc(var(--row) + 4px);
    display: flex;
    flex-direction: column;
    --mask-top: var(--fade-top);
    /* Eased, not linear: full ink at the fade's top, most of it gone by its middle, nothing at the edge. */
    mask-image: linear-gradient(to bottom, transparent, black var(--mask-top), black calc(100% - var(--foot)), rgb(0 0 0 / 0.72) calc(100% - var(--foot) * 0.7), rgb(0 0 0 / 0.34) calc(100% - var(--foot) * 0.4), rgb(0 0 0 / 0.08) calc(100% - var(--foot) * 0.14), transparent);
    transition: --foot var(--motion-duration) var(--motion-curve);
  }
  .rail.more .scroll { --foot: var(--row); }
  /* Scrolled: the head reads as an opaque edge the rows pass under, so no sliced card title shows through the
     3 px fade; the top fade as deep as the foot's. */
  .scroll.scrolled { --mask-top: var(--fade); }
  /* No scroll snapping: the list stays where the user leaves it. Proximity snapping pulled a list stopped short of a
     card onto it, back over what the user had just scrolled to (Sidebar.svelte's open Mochis category, one tall block). */
  .scroll > :global(*) { flex-shrink: 0; }
  .scroll-end { display: block; height: 1px; margin-top: -1px; pointer-events: none; }

  /* The drawer's foot: the update button bottom left, at the composer's height. Empty with nothing to update. */
  .foot { display: flex; align-items: flex-end; gap: 4px; margin: 0 10px; padding: 8px 0 10px; }
  .foot:not(:has(:global(button))) { display: none; }

  /* The edge that drags the width, centred in the frame gap (ResizeHandle). */
  .resize { display: contents; }
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    /* Folding slides it out past the window's left edge and the chat card
       widens with it: a margin as wide as the list and its gap gives that room
       back, so the chat never jumps. App.svelte eases the card's own left gap
       in step. */
    /* Up to the window's top (App.svelte pulls it over the bar's band), its
       head in that band, level with the main column's title. */
    .rail { padding-top: 6px; }
    /* The body's frame gap already separates the rail from the card beside it:
       keep the same `--frame-gap` on the window's left edge and zero on the right. */
    .views { margin: 0 0 0 var(--frame-gap); }
    .scroll { padding: var(--fade-top) 0 6px var(--frame-gap); }
    .scroll::-webkit-scrollbar { width: 6px; }
    .scroll::-webkit-scrollbar-thumb { border-width: 1px; }
    .agents-rail .views.scrolled { border-bottom-color: var(--color-border); }
    .rail {
      --slide-room: calc(var(--sidebar-width) + var(--frame-gap));
      /* One motion with the panel that comes in on the other side: the same duration and curve for the slide and the fade. */
      transition: margin-left var(--motion-duration) var(--motion-curve), opacity var(--motion-duration) var(--motion-curve), display var(--motion-duration) allow-discrete;
    }
    /* No room taken, no head, no foot: the main card keeps the one frame gap of the row; a body that folds the column
       itself (App.svelte's `sidebar-folded`) gives that gap as its padding, so then the column leaves the flow. */
    .rail.absent { width: 0; padding: 0; overflow: hidden; visibility: hidden; transition: none; }
    :global(.sidebar-folded) > .rail.absent { display: none; }
    .rail.collapsed {
      display: none;
      pointer-events: none;
      opacity: 0;
      margin-left: calc(-1 * var(--slide-room));
      transition: margin-left var(--motion-duration) var(--motion-curve), opacity var(--motion-duration) var(--motion-curve), display var(--motion-duration) allow-discrete;
    }
    /* Unfolding only (`wasFolded`): a list drawn open stands where it is. */
    @starting-style { .rail.was-folded:not(.collapsed) { opacity: 0; margin-left: calc(-1 * var(--slide-room)); } }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .rail.drawer {
      background: var(--color-surface);
      border-right: 1px solid var(--color-border);
      position: fixed;
      inset: var(--titlebar) auto 0 0;
      z-index: 30;
      width: min(340px, 90vw);
      visibility: hidden;
      pointer-events: none;
      opacity: 0;
      /* A drawer from the left edge, where its button is. */
      transform: translateX(calc(-100% - 12px));
      transition: opacity var(--dur-3) var(--ease-out-quint), transform var(--motion-duration) var(--motion-curve), visibility var(--motion-duration);
      box-shadow: var(--shadow-overlay);
    }
    .rail.drawer.open {
      visibility: visible;
      pointer-events: auto;
      opacity: 1;
      transform: none;
    }
    /* On a phone the list is the whole screen: no width to drag, and the tab bar
       below already leads to Settings. */
    .rail:not(.drawer) { width: auto; flex: 1; }
    .rail:not(.drawer) .views { margin: 0 12px; }
    .resize { display: none; }
  }
</style>
