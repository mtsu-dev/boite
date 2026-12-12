<script lang="ts">
  import { ArrowLeft, ArrowRight, FolderPlus, Plus, Search } from '@lucide/svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { projectView, type ProjectEntry } from '../lib/project-view.svelte';
  import { machineFilter } from '../lib/machine-filter.svelte';
  import { work } from '../lib/work-prefs.svelte';
  import { shortProjectName } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import DisplayOptions from './DisplayOptions.svelte';
  import PluginSlotButtons from './PluginSlotButtons.svelte';
  import { go, trail } from '../lib/view-history.svelte';
  import FilterChips from './FilterChips.svelte';
  import { inbox } from '../lib/inbox.svelte';

  /**
   * The thread list's head, one row: Back and Forward over the views this
   * window showed (view-history.svelte.ts), then the display menu named
   * "Filter", search, a folder with a plus that adds a project and "+" for a new thread, its name and key in its tooltip.
   * The two views, Projects and Recent, Recent's project filter and the machine filter live in the display menu,
   * which dots its button while one of them hides threads; each one on is a
   * chip in words on the line under the head, removed with a press.
   */
  /** `quiet`: the first run, no AI and no project yet: the head stays empty, its height kept, so nothing points at an empty list. */
  let { entries, store, quiet = false }: { entries: ProjectEntry[]; store: Store; quiet?: boolean } = $props();
  const selected = $derived(projectView.selected(entries));
  const target = $derived(workspace.view === 'recent' && selected ? selected.project : store.openProject ?? store.projects.find(p => !p.archived));
  const targetOwner = $derived(workspace.view === 'recent' && selected ? selected.machine.store : store);
  const newLabel = $derived(target ? fill(strings.sidebar.newThreadIn, { project: shortProjectName(target) }) : strings.sidebar.newThread);
  /** The filters that hide threads, counted on the display button: the project Recent lists, the machine. */
  const filters = $derived(Number(workspace.view === 'recent' && selected !== undefined) + Number(machineFilter.shown(workspace.machinesOr(store)) !== null));
  const addProject = $derived(store.addsProjects && work.shows('sidebar.add-project') ? () => { store.projectPickerOpen = true; } : undefined);
  /** Always a new draft: one already written stays in the list, where it was. */
  async function create() {
    inbox.open = false;
    if (workspace.view === 'recent' && selected) await workspace.select(selected.machine.store, undefined, selected.project.id, { fresh: true });
    else store.startDraft(undefined, { fresh: true });
  }
</script>

{#if quiet}
<div class="list-head" data-testid="list-first-run" aria-hidden="true"></div>
{:else}
<div class="list-head">
  <div class="history" role="group" aria-label={strings.sidebar.history}>
    <button class="ghost icon" title={strings.sidebar.historyBack} aria-label={strings.sidebar.historyBack} data-testid="history-back" disabled={!trail.can(-1)} onclick={() => void go(-1)}><ArrowLeft size={16} /></button>
    <button class="ghost icon" title={strings.sidebar.historyForward} aria-label={strings.sidebar.historyForward} data-testid="history-forward" disabled={!trail.can(1)} onclick={() => void go(1)}><ArrowRight size={16} /></button>
  </div>
  <div class="actions">
    <!-- The buttons plugin interfaces put in the sidebar, on the machine that loaded them. -->
    {#if store === workspace.primary}<PluginSlotButtons slot="sidebar" threadId={store.openThread?.id ?? null} compact />{/if}
    <DisplayOptions {entries} {target} owner={targetOwner} {filters} word onaddproject={addProject} />
    {#if entries.length}
      <button class="ghost icon search" title={`${strings.sidebar.search}${store.keyHint('palette')}`} aria-label={strings.sidebar.search} data-testid="sidebar-search-open" data-preload-view="palette" onclick={() => store.paletteOpen = true}><Search size={16} /></button>
      {#if addProject}<button class="ghost icon add-project" title={strings.sidebar.addProject} aria-label={strings.sidebar.addProject} data-testid="head-add-project" data-preload-view="project" onclick={addProject}><FolderPlus size={16} /></button>{/if}
      <button class="ghost icon" title={`${newLabel}${store.keyHint('new-thread')}`} aria-label={newLabel} data-testid="new-thread" onclick={create}><Plus size={16} /></button>
    {/if}
  </div>
</div>
<FilterChips {entries} owner={store} />
{/if}

<style>
  /* No rule under it: the rows fade out beneath it instead (RailFrame.svelte). Back starts on the cards' edge. */
  .list-head { display: flex; align-items: center; gap: 4px; min-width: 0; height: 36px; margin-top: 10px; padding: 0; }
  .history { display: flex; align-items: center; gap: 2px; flex: none; }
  .actions { display: flex; align-items: center; gap: 2px; flex: none; margin-left: auto; }
  /* A pointer's full 32 px target each. */
  .list-head :global(button.icon) { flex: none; width: 32px; height: 32px; border-radius: var(--radius-md); color: var(--color-muted-foreground); }
  .list-head :global(button.icon:hover:not(:disabled)) { color: var(--color-foreground); }
  /* Nothing that way: the arrow stays in place, faded, so the head never shifts. */
  .history button:disabled { opacity: 0.35; cursor: default; background: none; }
  /* Filter: its glyph and its word, 32 px high as the glyphs beside it. */
  .actions :global(button.worded) { flex: none; display: inline-flex; align-items: center; gap: 5px; height: 32px; padding: 0 7px; border-radius: var(--radius-md);
    font-size: var(--text-sm); font-weight: 500; color: var(--color-muted-foreground); white-space: nowrap; }
  .actions :global(button.worded:hover) { color: var(--color-foreground); }
  /* Its ring inside its own edge, as a row's: the 4 px beside the switch stay clear. */
  .actions :global(button.worded:focus-visible) { outline-offset: -2px; }
  /* Too narrow for the word: the glyph alone, the word kept for screen readers. */
  @container sidebar (max-width: 319px) {
    .actions :global(button.worded) { width: 32px; padding: 0; justify-content: center; }
    .actions :global(button.worded .word) { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  }
  /* The narrowest column: the glyphs 28 px; search leaves the head for its shortcut and the palette, Add a project
     for the Filter menu's last row, so the arrows, Filter and New thread stay inside it at 208 px in English and French. */
  @container sidebar (max-width: 239px) {
    .list-head :global(button.icon), .actions :global(button.worded) { width: 28px; height: 28px; }
    .actions :is(.search, .add-project) { display: none; }
    .list-head { gap: 2px; }
    .actions, .history { gap: 0; }
  }
  /* Level with the main column's bar: the head's middle on the title band's (RailFrame.svelte pulls the column up
     over that band and pads it 6 px), so the arrows, Filter and search share one line with the bar's buttons. */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) {
    .list-head { margin-top: calc(var(--titlebar) / 2 - 18px - 6px); }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    /* `button.icon` grows to the touch target on a phone. */
    .list-head :global(button.icon) { width: var(--touch-target); height: var(--touch-target); }
  }
</style>
