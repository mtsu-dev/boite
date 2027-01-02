<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import { onMount, tick, untrack } from 'svelte';
  import { ArrowLeft, ChevronLeft, ChevronRight, Maximize2, Minimize2, X, GripHorizontal, PanelRightClose, PanelsTopLeft } from '@lucide/svelte';
  import { floatingPanel, RESIZE_DIRECTIONS } from '../lib/floating-panel';
  import { focusedElement, focusWithin } from '../lib/focus';
  import { browserBridge } from '../lib/browser-bridge';
  import { panelStrip } from '../lib/panel-strip.svelte';
  import { longPress } from '../lib/long-press';
  import { dragTab, openTabMenu, tabMentions, walkTabs } from '../lib/tab-menu';
  import { controlMenu, CONTROLS_SECTION } from '../lib/controls';
  import type { ControlId } from '../lib/work-prefs.svelte';
  import { separator, type MenuItem } from '../lib/menu';
  import { closeTabs } from '../lib/panel-close';
  import { innerWidth } from 'svelte/reactivity/window';
  import { phoneMedia } from '../lib/viewport';
  import { coverChat } from '../lib/panel-maximize';
  import { composerLift } from '../lib/panel-lift.svelte';
  import { panelOverChat, panelSibling, rightPanel, trackDockedWidth } from '../lib/right-panel.svelte';
  import type { BoundPanel, Surface, SurfaceKind } from '../lib/right-panel.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { designEntry } from '../lib/design-entry';
  import { panelAppEntry } from '../lib/panel-app-entry';
  import { panelAppList } from '../lib/panel-apps.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import { offeredCards, available as availableTo, label, tooltip } from '../lib/surface-labels';
  import { CUSTOMIZE, notePanelUse, panelChoices, panelPlace, usedPanels } from '../lib/panel-choices';
  import { panelSwitch } from '../lib/panel-switch.svelte';
  import { surfaceGlyph } from '../lib/surface-glyphs';
  import { openCoordination } from '../lib/coordination-request.svelte';
  import { arriveSurface } from '../lib/surface-swap';
  import { providePanelTools } from '../lib/panel-tools.svelte';
  import BrowserSurface from './BrowserSurface.svelte';
  import AgentBrowserSurface from './AgentBrowserSurface.svelte';
  import DelegationSurface from './DelegationSurface.svelte';
  import AgentMessagesSurface from './AgentMessagesSurface.svelte';
  import ChangesSurface from './ChangesSurface.svelte';
  import Deferred from './Deferred.svelte';
  import DeviceSurface from './DeviceSurface.svelte';
  import ScreenSurface from './ScreenSurface.svelte';
  import WindowSurface from './WindowSurface.svelte';
  import FileSurface from './FileSurface.svelte';
  import FilesSurface from './FilesSurface.svelte';
  import PanelDoor from './PanelDoor.svelte';
  import PanelSwitcher from './PanelSwitcher.svelte';
  import PanelResizeHandle from './PanelResizeHandle.svelte';
  import SurfaceIcon from './SurfaceIcon.svelte';
  import SurfaceLauncher from './SurfaceLauncher.svelte';
  import TasksSurface from './TasksSurface.svelte';
  import IncidentsSurface from './IncidentsSurface.svelte';
  import TraceSurface from './TraceSurface.svelte';
  import AgentDesk from './agents/AgentDesk.svelte';
  import LazyCouncilSalon from './LazyCouncilSalon.svelte';
  import PluginTabSurface from './PluginTabSurface.svelte';
  import { pluginUi } from '../lib/plugin-ui.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { DESK_MAX, deskAlone } from '../lib/mochi-panel.svelte';

  let {
    store,
    panel,
    still = false,
    closing = false,
    attach,
    onexit
  }: {
    store: Store;
    panel: BoundPanel;
    /** It comes with the conversation it belongs to: no entrance of its own. */
    still?: boolean;
    /** Set by `App.svelte` while the panel plays its exit, just before it unmounts. */
    closing?: boolean;
    attach: (node: HTMLElement) => { destroy: () => void };
    onexit: (event: AnimationEvent) => void;
  } = $props();

  const inShell = desktopShell();
  /** The showing surface's way back, which a phone's head arrow takes first (`lib/panel-tools.svelte.ts`). */
  const tools = providePanelTools();
  const phoneQuery = phoneMedia();
  const phone = $derived(phoneQuery.current || (innerWidth.current ?? window.innerWidth) <= 720);
  const viewport = $derived(innerWidth.current ?? window.innerWidth);
  /** The thread list and the contacts column beside the chat. */
  const sibling = $derived(panelSibling(store, viewport));
  const docked = $derived(rightPanel.docked(viewport, sibling));
  /** Too little room for the chat beside the list and a column: the panel lies over the chat instead. */
  const over = $derived(panelOverChat(viewport, sibling));
  $effect(() => { if (root && rightPanel.maximized && !rightPanel.floating && !over && !phone) return coverChat(root, untrack(() => entered)); });
  trackDockedWidth(() => ({ viewport, sibling }));
  $effect(() => {
    rightPanel.over = over && !rightPanel.floating;
    return () => { rightPanel.over = false; };
  });

  let tabs = $state<HTMLDivElement | undefined>(undefined);
  let root = $state<HTMLElement | undefined>(undefined);
  /** Over the chat, the panel stops above the composer (`lib/panel-lift.svelte.ts`). */
  const lift = composerLift(() => ({ frame: root?.parentElement, over: over && !phone && !rightPanel.floating && !rightPanel.maximized }));
  const { edges, readEdges, scrollBy, onwheel } = panelStrip(() => tabs, () => panel);
  let dragging = $state(false);
  let near = $state(false);
  /**
   * Off while the panel slides in: its tabs and surface arrive with it, and
   * their own entrances would add a second movement on top. A tab opened or
   * picked after that plays its own.
   */
  let entered = $state(false);

  function onanimationend(event: AnimationEvent): void {
    if (event.target === event.currentTarget && !closing) entered = true;
    onexit(event);
  }

  /** Detached to float mid-slide, the entrance is cancelled rather than ended. */
  function onanimationcancel(event: AnimationEvent): void {
    if (event.target === event.currentTarget && !closing) entered = true;
  }

  // A floating panel, reduced motion past its frame, or a test environment has
  // no entrance whose end could say so.
  onMount(() => {
    if (!root || typeof root.getAnimations !== 'function' || root.getAnimations().length === 0) entered = true;
    // Svelte's element types have no `onanimationcancel` attribute.
    const node = root;
    node?.addEventListener('animationcancel', onanimationcancel);
    return () => node?.removeEventListener('animationcancel', onanimationcancel);
  });

  /**
   * A surface a tab switch brings: there in the frame the old one leaves,
   * one fade from a high opacity and a few pixels from the side of its place
   * in the launcher (`lib/surface-swap.ts`). Only once the panel is in, so the
   * panel landing plays no second entrance. The strip above stays still.
   */
  let shownKind: string | null = null;
  function arriveAfter(node: HTMLElement): void {
    const kind = untrack(() => active?.kind) ?? null, before = shownKind;
    shownKind = kind;
    if (!untrack(() => entered)) return;
    // A browser's native view would not follow a transform: it only fades.
    const still = !kind || !before || kind === 'browser' || kind === 'agent-browser';
    arriveSurface(node, undefined, still ? 0 : panelPlace(kind) - panelPlace(before));
  }

  /** What a phone's head keeps beside the panel's door: the thread, or the bot whose desk this is. */
  let threadTitle = $derived(store.openThread?.title ?? null);
  let surfaces = $derived(panel.surfaces);
  let active = $derived(panel.active);
  let empty = $derived(surfaces.length === 0);
  /** The tabs an agent opened behind the one being written in (`lib/panel-offer.ts`). */
  let waiting = $derived(panel.asked);
  let shownId = $derived(panel.isOpen ? active?.id : undefined);
  $effect(() => { if (shownId) panel.look(shownId); });
  let deskOnly = $derived(!phone && !rightPanel.floating && deskAlone(surfaces));

  /** The user's own browser needs the shell's webview, or the iframe a test page paints. */
  function available(kind: SurfaceKind): boolean {
    if (kind === 'browser' && !inShell) return browserBridge.paints;
    return availableTo(kind, inShell, store.owner);
  }

  /** The X shuts the panel and hands the keys to the header's door that opens it again; clicked, it left them on the page. */
  function shut(): void {
    // A phone's one back arrow steps back inside the surface first (a file to its list), then leaves the panel.
    if (phone && tools.back) { tools.back.run(); return; }
    panel.hide();
    // The door turns back from the switcher into the "Panels" button once the panel is gone.
    if (!phone) void tick().then(() => document.querySelector<HTMLElement>('[data-testid="panel-toggle"]')?.focus({ preventScroll: true }));
  }

  function onTabPointerDown(event: MouseEvent, surface: Surface): void {
    if (event.button !== 1) return;
    // The middle button scrolls by default; the tab closes instead.
    event.preventDefault();
    void closeTabs(panel, 'close', surface.id);
  }

  function onTabKey(event: KeyboardEvent, surface: Surface): void {
    // The tab's own key only: Enter on its close button does what that control says.
    if (event.target !== event.currentTarget) return;
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      panel.activate(surface.id);
    }
  }

  function launch(kind: SurfaceKind): void {
    // A key reaches this with no card to disable, and a surface a paired device
    // may not read would open empty.
    if (!available(kind)) return;
    panel.open(kind);
  }

  /** The card or the file's row pressed goes with the surface it was in: the tab that shows now takes the keys, unless its surface did. */
  $effect.pre(() => {
    void panel.activeSurfaceId;
    if (!focusWithin(root)) return;
    void tick().then(() => { if (!focusedElement()) tabs?.querySelector<HTMLElement>('[aria-selected=true]')?.focus({ preventScroll: true }); });
  });

  /** A card's letter while the launcher shows and the panel has the pointer or the focus. */
  function onWindowKey(event: KeyboardEvent): void {
    // A narrow window keeps the panel under Settings.
    if (!empty || !near || store.page === 'settings') return;
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const target = event.target;
    if (
      target instanceof HTMLElement &&
      (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
    ) {
      return;
    }
    const key = event.key.toLowerCase();
    const card = offeredCards(panel.threadId ?? undefined).find((one) => one.key.toLowerCase() === key);
    if (!card) return;
    event.preventDefault();
    launch(card.kind);
  }

  const PLUGIN_TAB = 'plugin-tab:';
  const APP_TAB = 'app:';
  const apps = typeof __BOITE_HAS_PANEL_APPS__ === 'undefined' || __BOITE_HAS_PANEL_APPS__ ? panelAppList(() => store) : null;
  /** Plugin interfaces load from the window's own core, so their tabs are offered on its threads. */
  const pluginTabsHere = $derived(store === workspace.primary);

  /** The panels this thread used live outside the runes: a use noted makes the list again. */
  let noted = $state(0);
  /** The launcher's list, every panel at once: the ones this thread used on top, then every panel by group (`lib/panel-choices.ts`). */
  let choices = $derived.by(() => {
    void noted;
    const thread = store.openThread?.id ?? null;
    // The tabs plugin interfaces add, on the machine that loaded them.
    const plugins = pluginTabsHere ? pluginUi.tabs.map((tab) => ({ id: `${PLUGIN_TAB}${tab.key}`, label: tab.title, glyph: surfaceGlyph('plugin') })) : [];
    const appRows = apps?.items.map(app => ({
      id: APP_TAB + app.id, label: app.name, hint: app.mission, glyph: surfaceGlyph('app'),
      active: active?.appId === app.id
    }));
    return panelChoices(store, store.openThread, { phone, available, showing: active?.kind, used: usedPanels(store, thread, active?.kind), plugins, apps: appRows });
  });
  function note(kind: string): void {
    const thread = store.openThread?.id;
    if (!thread) return;
    notePanelUse(store, thread, kind);
    noted++;
  }
  /** A phone's tab has no glyph to close it by: its switcher's last row closes the showing panel. */
  const CLOSE_TAB = 'close-tab';
  const ASKED_TAB = 'asked-tab:';
  /**
   * The launcher's list: every panel. A desktop's strip keeps its own
   * buttons for the window (dock, maximize) and the close beside the "+";
   * a phone's door ends on closing the showing panel.
   */
  let headChoices = $derived<MenuItem[]>([
    // A phone has no strip of tabs: what the agent opened is listed first.
    ...(phone && waiting.length ? [...waiting.map((surface) => ({ id: ASKED_TAB + surface.id, label: label(surface), hint: strings.rightPanel.asked, glyph: surfaceGlyph(surface.kind) })), separator('sep-asked')] : []),
    ...choices,
    ...(phone && active ? [separator('sep-close'), { id: CLOSE_TAB, label: fill(strings.rightPanel.closeTab, { title: label(active) }), glyph: X }] : [])
  ]);

  /** Customize lands on the buttons' side panel row, lit, not on the card's top. */
  const customizePanels = () => store.showSettings('appearance', `${CONTROLS_SECTION}-panel`, { flash: true });

  // The switcher (the strip's "+", the phone's door) lists the panels and names the showing one: the panel tells it what to say while it is here.
  $effect(() => {
    panelSwitch.store = store;
    panelSwitch.name = active ? label(active) : strings.thread.panelMenu;
    panelSwitch.title = active ? tooltip(active) : '';
    panelSwitch.glyph = active ? surfaceGlyph(active.kind) : null;
    panelSwitch.items = () => headChoices;
    panelSwitch.pick = pickPanel;
    panelSwitch.door = PanelSwitcher;
    return () => { if (panelSwitch.store === store) panelSwitch.store = null; };
  });

  // The panel showing is the one this thread used last: the launcher lists it first.
  $effect(() => {
    const kind = active?.kind;
    if (kind && store.openThread) untrack(() => note(kind));
  });

  function pickPanel(id: string): void {
    const thread = store.openThread;
    if (id === 'terminal-toggle' || id === 'coordination') note(id);
    if (id === CLOSE_TAB) { if (active) void closeTabs(panel, 'close', active.id); }
    else if (id.startsWith(ASKED_TAB)) panel.activate(id.slice(ASKED_TAB.length));
    else if (id === CUSTOMIZE) customizePanels();
    else if (id.startsWith(APP_TAB)) apps?.open(id.slice(APP_TAB.length));
    else if (id.startsWith(PLUGIN_TAB)) { const tab = pluginUi.tab(id.slice(PLUGIN_TAB.length)); if (tab) panel.openPluginTab(tab.key, tab.title); }
    else if (id === 'terminal-toggle' || id === 'coordination') {
      // A phone's sheet covers the chat the drawers and the dialog belong to.
      if (phone) panel.hide();
      if (id === 'terminal-toggle') store.toggleTerminal();
      else if (thread) openCoordination(store, thread.id);
    } else {
      // A kind already open is gone back to, not opened twice.
      const open = surfaces.find((surface) => surface.kind === id);
      if (open) panel.activate(open.id);
      else launch(id as SurfaceKind);
    }
  }
</script>

<svelte:window onkeydown={onWindowKey} />

<button
  type="button"
  class="sheet-scrim"
  data-drop-through
  class:over
  class:floating={rightPanel.floating}
  class:closing
  style:--over-lift={lift.current ? `${lift.current}px` : undefined}
  aria-label={strings.common.close}
  data-preload-view="panel" onclick={() => panel.toggle()}
></button>

<aside
  class="panel framed"
  class:still
  class:over
  class:maximized={rightPanel.maximized}
  class:floating={rightPanel.floating}
  class:dragging
  class:closing
  class:entered
  style="--panel-width: {deskOnly ? Math.min(docked, DESK_MAX) : docked}px"
  style:--over-lift={lift.current ? `${lift.current}px` : undefined}
  data-testid="right-panel"
  data-region="panel"
  bind:this={root}
  use:attach
  use:floatingPanel={{ enabled: rightPanel.floating, maximized: rightPanel.maximized }}
  {onanimationend}
  onpointerenter={() => (near = true)}
  onpointerleave={() => (near = false)}
  onfocusin={() => (near = true)}
  onfocusout={(event) => {
    if (!root?.contains(event.relatedTarget as Node | null)) near = false;
  }}
>
  {#if !rightPanel.floating && !rightPanel.maximized && !over}<PanelResizeHandle {store} bind:dragging />{/if}

  <header class="strip" class:file={active?.kind === 'file'} data-panel-move data-testid="panel-titlebar">
    {#if rightPanel.floating}
      <button type="button" class="ghost small icon move-handle" data-panel-move data-testid="panel-move"
        title={strings.browser.move} aria-label={strings.browser.move} disabled={rightPanel.maximized}>
        <GripHorizontal size={16} />
      </button>
    {/if}
    {#if edges.overflowing}
      <button
        type="button"
        class="ghost small icon chev"
        title={strings.rightPanel.scrollLeft}
        aria-label={strings.rightPanel.scrollLeft}
        disabled={!edges.start}
        onclick={() => scrollBy(-1)}
      >
        <ChevronLeft size={14} strokeWidth={1.75} />
      </button>
    {/if}

    <div
      class="tabs"
      class:hidden-start={edges.overflowing && edges.start}
      class:hidden-end={edges.overflowing && edges.end}
      role="tablist"
      tabindex="-1"
      bind:this={tabs}
      {onwheel}
      onscroll={readEdges}
      onkeydown={(event) => walkTabs(event, tabs)}
      data-testid="panel-tabs"
    >
      {#each surfaces as surface (surface.id)}
        {@const showing = surface.id === panel.activeSurfaceId}
        {@const asked = waiting.includes(surface)}
        <div
          class="tab"
          class:active={showing}
          class:asked
          role="tab"
          tabindex="0"
          aria-selected={showing}
          data-surface-id={surface.id}
          data-kind={surface.kind} data-preload-view={surface.kind === 'council' ? 'council' : surface.kind === 'agents' ? 'panel-agents' : undefined}
          data-testid="panel-tab"
          title={asked ? `${tooltip(surface)}\n${strings.rightPanel.asked}` : tooltip(surface)}
          onclick={() => panel.activate(surface.id)}
          onkeydown={(event) => onTabKey(event, surface)}
          onmousedown={(event) => onTabPointerDown(event, surface)}
          data-mention-drag={tabMentions(store, surface) ? '' : undefined}
          onpointerdown={(event) => dragTab(event, store, surface)}
          oncontextmenu={(event) => openTabMenu(event, store, panel, surfaces, surface)}
          use:longPress
        >
          <!-- The showing panel reads its short name and carries the one tab close. Every other
               open panel is its glyph alone, named in its tooltip; a middle click or its menu closes it. -->
          <span class="glyph" aria-hidden="true"><SurfaceIcon kind={surface.kind} size={14} /></span>
          <span class="name ui-label" class:sr-only={!showing}>{label(surface)}</span>
          {#if asked}<span class="sr-only">{strings.rightPanel.asked}</span>{/if}
          {#if showing}
            <button
              type="button"
              class="tab-close"
              title={fill(strings.rightPanel.closeTab, { title: label(surface) })}
              aria-label={fill(strings.rightPanel.closeTab, { title: label(surface) })}
              data-testid="panel-tab-close"
              onclick={(event) => {
                event.stopPropagation();
                void closeTabs(panel, 'close', surface.id);
              }}
            ><X size={12} strokeWidth={2} /></button>
          {/if}
        </div>
      {/each}
    </div>

    {#if edges.overflowing}
      <button
        type="button"
        class="ghost small icon chev"
        title={strings.rightPanel.scrollRight}
        aria-label={strings.rightPanel.scrollRight}
        disabled={!edges.end}
        onclick={() => scrollBy(1)}
      >
        <ChevronRight size={14} strokeWidth={1.75} />
      </button>
    {/if}

    <!-- A desktop's "+" after the tabs opens the launcher (PanelSwitcher.svelte): every panel, searchable. -->
    {#if !phone}<PanelSwitcher add />{/if}

    <!-- The showing surface's head goes here (SurfaceHead.svelte): one head, named on its tab. A phone's strip holds the thread and the door. -->
    {#if phone}<span class="spacer"></span>{:else}<div class="surface-head" class:tight={tools.room > 0 && tools.room < 320} class:tighter={tools.room > 0 && tools.room < 245} class:tightest={tools.room > 0 && tools.room < 205} data-testid="panel-surface-head" bind:clientWidth={tools.room} bind:this={tools.slot}></div>{/if}

    {#if !phone}
      {#if rightPanel.floating}<button type="button" class="ghost small icon" data-testid="panel-dock" title={strings.browser.dock} aria-label={strings.browser.dock}
        onclick={() => { rightPanel.floating = false; rightPanel.maximized = false; }}><PanelsTopLeft size={14} strokeWidth={1.75} /></button>{/if}
      {@const sizeLabel = rightPanel.maximized ? strings.rightPanel.restore : strings.rightPanel.maximize}
      <button type="button" class="ghost small icon maximize" data-testid="panel-maximize" title={sizeLabel} aria-label={sizeLabel} aria-pressed={rightPanel.maximized}
        onclick={() => (rightPanel.maximized = !rightPanel.maximized)}>{#if rightPanel.maximized}<Minimize2 size={14} strokeWidth={1.75} />{:else}<Maximize2 size={14} strokeWidth={1.75} />{/if}</button>
    {/if}

    {#if phone}
      <!-- A phone's panel covers the thread: its title stays on top, and the door beside it names the panel and switches it. -->
      {#if threadTitle}<span class="thread-line" data-testid="panel-thread-title">{threadTitle}</span>{/if}
      <PanelDoor {store} testid="panel-toggle" inPanel />
    {/if}

    <!-- A desktop's last control hides the whole panel, drawn as a panel folding away so it never reads as the tab's cross. -->
    <button
      type="button"
      class="icon-button panel-close"
      title={phone ? (tools.back?.label ?? strings.rightPanel.backToChat) : strings.rightPanel.hide}
      aria-label={phone ? (tools.back?.label ?? strings.rightPanel.backToChat) : strings.rightPanel.hide}
      data-testid="panel-close"
      onclick={shut}
    >
      {#if phone}
        <ArrowLeft size={20} strokeWidth={1.75} />
      {:else}
        <PanelRightClose size={15} strokeWidth={1.75} />
      {/if}
    </button>
  </header>

  <div class="body" data-corner-anchor={closing || rightPanel.floating ? undefined : 'panel'}>
    <!-- Keyed on the tab: the old surface leaves at once and the new one is
         there in the same frame, settling in. -->
    {#key active?.id}
    <div class="surface" use:arriveAfter>
    {#if active?.kind === 'desk'}
      {#if store.openThread?.agentSessionId}
        {#key store.threadKey(store.openThread.id)}<AgentDesk {store} />{/key}
      {/if}
    {:else if active?.kind === 'design' && designEntry && experimentOn('design')}
      {@const surface = active}
      <Deferred part={designEntry.DesignSurface}>{#snippet children(DesignSurface)}<DesignSurface {store} {surface} {panel} />{/snippet}</Deferred>
    {:else if active?.kind === 'agents'}
      <DelegationSurface {store} surface={active} {panel} />
    {:else if active?.kind === 'messages'}
      <AgentMessagesSurface {store} surface={active} {panel} />
    {:else if active?.kind === 'trace'}
      <TraceSurface {store} />
    {:else if active?.kind === 'browser'}
      {#key active.id}<BrowserSurface surface={active} {panel} {store} />{/key}
    {:else if active?.kind === 'agent-browser'}
      {#if store.openThread}
        {#key store.threadKey(store.openThread.id)}<AgentBrowserSurface {store} threadId={store.openThread.id} />{/key}
      {/if}
    {:else if active?.kind === 'changes'}
      <ChangesSurface {store} surface={active} {panel} />
    {:else if active?.kind === 'files'}
      <FilesSurface {store} surface={active} {panel} />
    {:else if active?.kind === 'file'}
      <!-- One editor per document: the same path open in another thread is another file's tab. -->
      {#key `${panel.threadId}\n${active.id}`}
        <FileSurface {store} surface={active} {panel} />
      {/key}
    {:else if active?.kind === 'device' || active?.kind === 'screen' || active?.kind === 'window'}
      {@const Live = { device: DeviceSurface, screen: ScreenSurface, window: WindowSurface }[active.kind]}
      {#if store.openThread}
        {#key store.threadKey(store.openThread.id)}<Live {store} threadId={store.openThread.id} />{/key}
      {/if}
    {:else if active?.kind === 'tasks'}
      <TasksSurface {store} />
    {:else if active?.kind === 'incidents' && experimentOn('incidents')}
      {#if store.openThread}
        {#key store.threadKey(store.openThread.id)}<IncidentsSurface {store} />{/key}
      {/if}
    {:else if active?.kind === 'council' && active.councilId}
      <LazyCouncilSalon {store} councilId={active.councilId} threadId={panel.threadId ?? undefined} />
    {:else if active?.kind === 'plugin' && active.tab}
      {#key active.tab}<PluginTabSurface tab={active.tab} threadId={pluginTabsHere ? (store.openThread?.id ?? null) : null} />{/key}
    {:else if active?.kind === 'app' && active.appId && panelAppEntry && apps?.enabled && store.openThread && active.projectId === (store.openThread.projectId ?? undefined)}
      {@const id = active.appId}
      {@const threadId = store.openThread.id}
      {#key store}
        {#key threadId}
          <Deferred part={panelAppEntry}>{#snippet children(PanelAppSurface)}<PanelAppSurface {store} {id} {threadId} />{/snippet}</Deferred>
        {/key}
      {/key}
    {:else}
      <SurfaceLauncher
        {available}
        apps={apps?.items ?? []}
        onapp={apps?.open}
        onlaunch={launch}
        threadKey={panel.threadId ?? undefined}
        onmenu={(event, kind) => { if (kind !== 'screen') controlMenu(event, store, `panel.${kind}` as ControlId); }}
        oncustomize={customizePanels}
      />
    {/if}
    </div>
    {/key}
  </div>
  {#if rightPanel.floating && !rightPanel.maximized}
    {#each RESIZE_DIRECTIONS as direction}
      <button type="button" class="float-resize" data-panel-resize={direction} data-testid={`panel-resize-${direction}`}
        aria-label={strings.rightPanel.resize}></button>
    {/each}
  {/if}
</aside>

<style>
  .panel {
    container: right-panel / inline-size;
    position: relative;
    width: var(--panel-width);
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    /* A framed card whose resize handle hangs out into the gap beside it, so
       the card itself does not clip: its body rounds the bottom corners. */
    overflow: visible;
    /* It comes in from the window's right edge and the chat narrows with it,
       at its own width all along, so nothing inside rewraps on the way. */
    --slide-room: calc(var(--panel-width) + var(--frame-gap));
    animation: slide-left var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  .panel.still { animation: none; }

  .panel.closing {
    animation: slide-right-out var(--motion-duration) var(--motion-curve) var(--motion-lead);
    pointer-events: none;
  }

  /* Maximized, it reaches over the chat's column (`lib/panel-maximize.ts`): it fades in place. */
  .panel.maximized {
    width: calc(var(--panel-width) + var(--chat-room, 0px) + var(--frame-gap));
    margin-left: calc(-1 * (var(--chat-room, 0px) + var(--frame-gap)));
    z-index: 1;
    animation: fade var(--dur-3) var(--ease-out-quint) var(--motion-lead);
  }

  .panel.maximized.closing {
    animation: fade-out var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }

  .strip {
    display: flex;
    flex-wrap: wrap;
    align-content: center;
    align-items: center;
    gap: 2px;
    min-height: 44px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--color-border);
    flex: none;
    min-width: 0;
  }

  /* The strip's controls are as tall as its tabs: a target of 28 px at least. */
  .strip button.small.icon {
    height: var(--control);
    width: var(--control);
  }
  /* The close and the head's refresh are app.css's icon button, their box as large as their 32 px target. */
  .panel-close, .surface-head :global(button.icon-button) { flex: none; margin: calc((var(--icon-button-target) - var(--icon-button)) / 2); }
  /* The tabs scroll, so they clip: a keyboard ring drawn outside a tab or its close would be cut, it goes inside. */
  .tabs :global(:focus-visible) { outline-offset: -2px; }

  /* At narrow widths the tools get their own line. File tools include the
     path and zoom or save controls, so they keep that line at any width. */
  .surface-head { order: 1; flex: 0 0 100%; display: flex; align-items: center; gap: 8px; min-width: 0; overflow: hidden; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .surface-head:empty { display: none; }
  .surface-head + button { margin-left: auto; }
  .surface-head.tighter { gap: 4px; }
  @container right-panel (width < 480px) {
    .file .surface-head { gap: 2px; }
  }
  /* Only the tabs shrink when the chevrons appear, by exactly their width. */
  @container right-panel (width >= 540px) {
    .strip:not(.file) { flex-wrap: nowrap; }
    .strip:not(.file) .tabs { flex: 0 1 auto; }
    .strip:not(.file) .surface-head { order: 0; flex: 1 0 240px; padding-left: 8px; }
  }
  /* Its actions are the strip's targets: 32 px, each named by its tooltip. */
  .surface-head :global(button.small.icon) { width: var(--control-head); height: var(--control-head); }
  .strip > :not(.tabs, .spacer, .thread-line, .surface-head) {
    flex: none;
  }

  .tabs {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: 1;
    max-width: max-content;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
    scroll-behavior: smooth;
  }

  .tabs::-webkit-scrollbar {
    display: none;
  }

  .tabs.hidden-start { mask-image: linear-gradient(to right, transparent, black 24px); }
  .tabs.hidden-end { mask-image: linear-gradient(to left, transparent, black 24px); }
  .tabs.hidden-start.hidden-end { mask-image: linear-gradient(to right, transparent, black 24px, black calc(100% - 24px), transparent); }

  /* An open panel: a square as tall as the strip's targets, its glyph centred. */
  .tab {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: var(--control);
    height: var(--control);
    flex: none;
    padding: 0;
    border-radius: var(--radius-md);
    color: var(--color-muted-foreground);
    cursor: pointer;
    user-select: none;
    /* No transition: the strip stays still while the body changes under it, the picked tab lit in the same frame. */
  }

  .tab:hover {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  /* The showing panel widens to its short name and its close, cut before it
     could crowd the window's controls at the strip's end. It is raised like a
     segment that is on, with its edge: in the dark a fill alone read as the others' hover. */
  .tab.active {
    width: auto;
    min-width: 56px;
    max-width: min(168px, 100%);
    padding: 0 4px 0 8px;
    background: var(--segment-on);
    box-shadow: inset 0 0 0 1px var(--color-border);
    color: var(--color-foreground);
  }

  .glyph { display: inline-flex; flex: none; }
  .tab.asked::after { content: ''; position: absolute; top: 4px; right: 4px; width: 6px; height: 6px; border-radius: var(--radius-full); background: var(--color-accent); }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); font-weight: 500; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  /* The tab's close, inside the widened tab: always there, a pointer, a finger or the keyboard reach it. */
  .tab-close {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    min-width: 0;
    min-height: 0;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-muted-foreground);
  }
  .tab-close:hover:not(:disabled) { background: var(--color-hover); color: var(--color-foreground); }

  .chev {
    flex: none;
  }

  .spacer {
    flex: 1;
    min-width: 4px;
  }

  /* The bot's info alone: the strip leaves the flow without its tabs; add,
     expand and close show under the pointer, or always without one. */

  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .surface {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  /* A panel switch changes the body only: it fades in and slides a few pixels
     from its side while the strip stays still, so the eye keeps its place. The
     old body has left in the same frame (keyed), so no frame holds two. Filled
     backwards only: a transform left on after the end would hold the surface's
     fixed children. */
  .surface:global([data-arriving]) {
    animation: surface-fade var(--motion-duration) var(--motion-curve) var(--motion-lead) backwards;
  }
  @keyframes surface-fade { from { opacity: 0.4; transform: translateX(var(--arrive-x, 0px)); } }
  /* A cut under reduced motion, whatever the duration tokens say. */
  @media (prefers-reduced-motion: reduce) { .surface:global([data-arriving]) { animation: none; } }
  :global(html[data-motion='reduced']) .surface:global([data-arriving]) { animation: none; }

  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    .body {
      overflow: clip;
      border-radius: 0 0 calc(var(--radius-frame) - 1px) calc(var(--radius-frame) - 1px);
    }
  }

  .sheet-scrim {
    display: none;
  }

  /* Too little room (`panelOverChat`): the panel lies over the chat; `:where` lets the phone rules win. */
  .panel:where(.over),
  .panel.maximized:where(.over) {
    position: absolute;
    right: var(--frame-gap);
    top: 0;
    bottom: calc(var(--over-lift, 0px) + var(--frame-gap));
    z-index: 30;
    width: min(42vw, 448px);
    min-width: 320px;
    flex: none;
    box-shadow: var(--shadow-overlay);
    /* Over the chat it takes no room: it slides across from the right edge. */
    --slide-room: calc(100% + var(--frame-gap));
    animation: slide-over-left var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  /* The guide's card holds the right edge: the panel stands beside it, not under it. */
  :global(.body.touring) .panel:where(.over) { right: calc(var(--tour-width) + 3 * var(--frame-gap)); }

  /* Maximized over the chat, it covers the chat whole: at the over width it left a strip of scrim where the chat was. */
  .panel.maximized:where(.over) {
    left: var(--frame-gap);
    width: auto;
    margin-left: 0;
  }

  .panel.closing:where(.over),
  .panel.maximized.closing:where(.over) {
    animation: slide-over-right-out var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  .sheet-scrim:where(.over) {
    display: block;
    position: absolute;
    inset: 0 0 var(--over-lift, 0px);
    z-index: 29;
    height: auto;
    padding: 0;
    border: none;
    border-radius: 0;
    background: var(--color-scrim);
    animation: fade var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  .sheet-scrim.closing:where(.over) {
    animation: fade-out var(--motion-duration) var(--motion-curve) var(--motion-lead);
    pointer-events: none;
  }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    /* One back arrow, the thread's title, then the door that names the panel and switches it. */
    /* A finger's target, as the chat header's back beside it. */
    .panel-close { order: -1; margin: 0; width: var(--touch-target); height: var(--touch-target); }
    .tabs, .chev, .spacer { display: none; }
    .strip { gap: 6px; flex-wrap: nowrap; }
    .strip :global(.panel-door) { margin-left: auto; }
    /* Two lines at most, as every phone title. */
    .thread-line { flex: 1; min-width: 0; padding-top: 2px; margin-top: -2px; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; font-size: var(--text-base); font-weight: 600; line-height: 1.2; color: var(--color-foreground); }

    .panel,
    .panel.maximized {
      position: fixed;
      inset: 0;
      width: auto;
      margin-left: 0;
      min-width: 0;
      background: var(--color-surface);
      box-shadow: var(--shadow-screen);
      /* The sheet covers the whole screen, the status bar and the home indicator included. */
      box-sizing: border-box;
      padding: env(safe-area-inset-top, 0px) env(safe-area-inset-right, 0px) env(safe-area-inset-bottom, 0px) env(safe-area-inset-left, 0px);
      /* A screen of its own: it slides in over the conversation and back out, opaque all the way, as the conversation does over the list. */
      animation: screen-in var(--dur-3) var(--motion-curve) var(--motion-lead);
    }

    .panel.closing,
    .panel.maximized.closing {
      animation: screen-out var(--dur-3) var(--motion-curve) var(--motion-lead);
    }

    .sheet-scrim {
      display: none;
    }

  }

  .panel.floating {
    position: fixed;
    inset: auto;
    left: var(--float-x);
    top: var(--float-y);
    width: var(--float-width);
    height: var(--float-height);
    min-width: 0;
    margin-left: 0;
    z-index: 34;
    background: var(--color-surface);
    box-shadow: var(--shadow-overlay);
  }
  /* A floating panel appears where it was left and fades away from there. */
  .panel.floating:not(.closing) { animation: none; }
  .panel.floating.closing { animation: fade-out var(--dur-2) var(--ease-out-quint) var(--motion-lead); }
  /* Once in, maximizing, docking or a narrower window changes the entrance
     rule; without this the new one would play again on the open panel. */
  .panel.entered:not(.closing) { animation: none; }
  .sheet-scrim.floating { display: none; }
  .panel.floating:not(.maximized) .strip { cursor: grab; touch-action: none; user-select: none; }
  .panel.floating:not(.maximized) .strip:active { cursor: grabbing; }
  .move-handle { cursor: grab; touch-action: none; }
  .move-handle:active { cursor: grabbing; }
  .float-resize {
    /* Outside the native webview: its OS surface would swallow inside handles. */
    position: absolute; z-index: 1; padding: 0; min-width: 0; min-height: 0;
    border: none; border-radius: 0; background: transparent; touch-action: none;
  }
  .float-resize[data-panel-resize='n'], .float-resize[data-panel-resize='s'] {
    left: 6px; right: 6px; height: 6px; width: auto; cursor: ns-resize;
  }
  .float-resize[data-panel-resize='e'], .float-resize[data-panel-resize='w'] {
    top: 6px; bottom: 6px; width: 6px; height: auto; cursor: ew-resize;
  }
  .float-resize[data-panel-resize='n'] { top: -6px; }
  .float-resize[data-panel-resize='s'] { bottom: -6px; }
  .float-resize[data-panel-resize='e'] { right: -6px; }
  .float-resize[data-panel-resize='w'] { left: -6px; }
  .float-resize[data-panel-resize='nw'], .float-resize[data-panel-resize='ne'],
  .float-resize[data-panel-resize='sw'], .float-resize[data-panel-resize='se'] { width: 12px; height: 12px; }
  .float-resize[data-panel-resize='nw'] { left: -6px; top: -6px; cursor: nwse-resize; }
  .float-resize[data-panel-resize='ne'] { right: -6px; top: -6px; cursor: nesw-resize; }
  .float-resize[data-panel-resize='sw'] { left: -6px; bottom: -6px; cursor: nesw-resize; }
  .float-resize[data-panel-resize='se'] { right: -6px; bottom: -6px; cursor: nwse-resize; }
  .float-resize:focus-visible {
    outline: var(--focus-ring); outline-offset: 0;
  }
  .float-resize:active { transform: none; }
  .float-resize:hover:not(:disabled), .float-resize:active { background: transparent; box-shadow: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .move-handle, .float-resize { display: none; }
  }
</style>
