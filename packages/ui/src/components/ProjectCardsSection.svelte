<script lang="ts">
  import type { Snippet } from 'svelte';
  import { Ellipsis, LoaderCircle, Pause } from '@lucide/svelte';
  import { projectThreadView } from '../lib/project-threads.svelte';
  import type { CategoryCounts } from '../lib/project-categories.svelte';
  import { strings } from '../lib/strings';
  import FoldHeader from './FoldHeader.svelte';
  import CategoryCounters from './CategoryCounters.svelte';

  /**
   * A section of project cards in the Projects view, on desktop and phone:
   * the projects at work on top, or the paused ones under the open cards. Its
   * header folds it for the session (PROJECT_FOLDS_OPEN says how it starts);
   * the cards stay mounted under the fold.
   * `category` is one of the user's own categories in the custom order
   * (lib/project-categories.svelte.ts): its name, its fold kept by the device,
   * while folded how many of its threads need the user or work (`counts`), its menu
   * (`onmenu`), and a head that drags (`ongrab`) and takes a dragged project
   * (`target`). `loose` is the fold of the projects in no category, under the
   * categories: it folds and takes a dragged project, but never moves.
   */
  type Category = {
    key: string;
    name: string;
    open: boolean;
    ontoggle: () => void;
    ongrab?: (event: PointerEvent) => void;
    target?: boolean;
    lifted?: boolean;
    insert?: 'before' | 'after' | null;
    counts?: CategoryCounts | null;
    onmenu?: (event: MouseEvent) => void;
    loose?: boolean;
  };
  let { kind, count, children, category }: { kind: 'working' | 'paused' | 'category'; count: number; children: Snippet; category?: Category } = $props();
  const uid = $props.id();
  const open = $derived(kind === 'category' ? category?.open ?? true : projectThreadView.foldOpen(kind));
  const label = $derived(kind === 'category' ? category?.name ?? '' : kind === 'working' ? strings.sidebar.workingProjects : strings.sidebar.pausedProjects);
  const hint = $derived(kind === 'working' ? strings.sidebar.workingProjectsHint : kind === 'paused' ? strings.sidebar.pausedProjectsHint : undefined);
</script>

{#snippet countsBadge()}{#if category?.counts}<CategoryCounters counts={category.counts} name={category.name} />{/if}{/snippet}

{#if kind === 'category' && category}
  <section class="section category" class:lifted={category.lifted} class:target={category.target} class:insert-before={category.insert === 'before'} class:insert-after={category.insert === 'after'}
    data-testid={category.loose ? 'loose-projects' : 'category-projects'} data-category-section={category.loose ? undefined : ''}
    data-category-key={category.key} data-category-name={category.loose ? undefined : category.name}>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="head" class:target={category.target} class:grab={category.ongrab !== undefined} data-category-head data-category-key={category.key}
      onpointerdown={(event) => { if (!(event.target instanceof Element && event.target.closest('.category-actions'))) category.ongrab?.(event); }}
      ondragstart={(event) => event.preventDefault()}
      oncontextmenu={(event) => { if (category.onmenu) { event.preventDefault(); category.onmenu(event); } }}>
      <FoldHeader {label} {count} {open} controls={uid} testid="category-projects-toggle" onclick={category.ontoggle} badge={!open && category.counts ? countsBadge : undefined} />
      {#if category.onmenu}
        <button type="button" class="ghost small icon category-actions" data-testid="category-menu" title={strings.sidebar.categoryMenu} aria-label={strings.sidebar.categoryMenu}
          onclick={(event) => category.onmenu?.(event)}><Ellipsis size={15} /></button>
      {/if}
    </div>
    <div id={uid} class="disclosure-fold" class:open inert={!open}><div class="cards">{@render children()}</div></div>
  </section>
{:else}
  <section class="section {kind}" data-testid="{kind}-projects">
    <FoldHeader {label} {count} {open} controls={uid} testid="{kind}-projects-toggle" {hint} onclick={() => projectThreadView.toggleFold(kind as 'working' | 'paused')}>
      {#snippet icon()}<span class="glyph">{#if kind === 'working'}<LoaderCircle size={14} aria-hidden="true" />{:else}<Pause size={14} aria-hidden="true" />{/if}</span>{/snippet}
    </FoldHeader>
    <div id={uid} class="disclosure-fold" class:open inert={!open}><div class="cards">{@render children()}</div></div>
  </section>
{/if}

<style>
  /* At work on top, under a line that sets it apart from the open projects; paused under them, above the folds below. */
  .working { margin-bottom: 10px; border-bottom: 1px solid var(--color-border); }
  .paused { border-top: 1px solid var(--color-border); }
  /* A category opens with a rule, as Inactive does: the cards under it are its own. */
  .category { position: relative; border-top: 1px solid var(--color-border); }
  .category .head { display: flex; align-items: center; border-radius: var(--radius-md); transition: background var(--dur-2) var(--ease-out-quint); }
  .category .head :global(.fold-header) { flex: 1 1 auto; min-width: 0; }
  /* A project dragged over the head joins the category: the head takes the selection fill. */
  .category .head.target { background: var(--color-active); outline: 1px solid var(--color-muted-foreground); outline-offset: -1px; }
  /* Its open body takes the drop too: the whole section says so, as far down as the pointer may be. */
  .category.target { border-radius: var(--radius-lg); outline: 1px dashed var(--color-muted-foreground); outline-offset: -1px; }
  .category.lifted { opacity: 0.4; }
  .category.insert-before::before,
  .category.insert-after::after {
    content: '';
    position: absolute;
    left: 6px;
    right: 6px;
    height: 2px;
    border-radius: var(--radius-full);
    background: var(--color-foreground);
    pointer-events: none;
  }
  .category.insert-before::before { top: -2px; }
  .category.insert-after::after { bottom: -2px; }
  /* In the custom order the head is a handle, as a project's: no phone callout on the long press that lifts it. */
  .category .head.grab { -webkit-touch-callout: none; user-select: none; }
  .category .head.grab :global(.fold-header) { cursor: grab; }
  /* The menu keeps its slot at the right end, shown under the pointer or the focus, as a project card's. */
  .category-actions { flex: none; margin-right: 2px; opacity: 0; }
  .category-actions:focus-visible { outline-offset: -2px; }
  .category .head:hover .category-actions,
  .category .head:focus-within .category-actions { opacity: 1; }
  /* Clipped for the fold without being a scroll box: a card's head inside sticks to the list's scroll, not to this. */
  .cards { padding-top: 2px; overflow: clip; }
  .glyph { display: inline-flex; flex: none; color: var(--color-muted-foreground); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .working { margin-bottom: 12px; }
    .category-actions { opacity: 1; }
  }
</style>
