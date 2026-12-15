<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { MarkdownTab } from '../lib/markdown-view.svelte';
  import type { Store } from '../lib/store.svelte';
  import Prose from './Prose.svelte';

  /**
   * A Markdown file as its page, its source (the editor `source` draws), or
   * both. The page is drawn from the draft, so unsaved edits show; beside the
   * editor it follows typing after a pause, so a long file is not drawn again
   * on each key.
   */
  let { tab, text, store, threadId, source }: {
    tab: MarkdownTab; text: string; store: Store; threadId: string | undefined; source: Snippet;
  } = $props();

  let page = $state('');
  $effect(() => {
    const next = text;
    if (tab.view === 'source') return;
    if (tab.view !== 'split' || page === '') { page = next; return; }
    const timer = setTimeout(() => { page = next; }, 150);
    return () => clearTimeout(timer);
  });

  let sheet = $state<HTMLDivElement | undefined>(undefined);
  /** Side by side, the page scrolls to the same share of its height as the source. */
  function follow(event: Event): void {
    const node = event.target;
    const target = sheet;
    if (tab.view !== 'split' || !(node instanceof HTMLElement) || !target || target.contains(node)) return;
    const range = node.scrollHeight - node.clientHeight;
    target.scrollTop = range > 0 ? (node.scrollTop / range) * (target.scrollHeight - target.clientHeight) : 0;
  }
</script>

{#snippet rendered()}
  <!-- Drawn as the chat draws an answer: its links open as the chat's do. -->
  <div class="page" data-testid="file-preview" data-own-scroll bind:this={sheet}>
    <div class="sheet"><Prose text={page} {store} {threadId} /></div>
  </div>
{/snippet}

<!-- One frame for the three views, so the editor stays mounted (its scroll,
     selection and undo) between the source alone and the split. -->
<div class="views" class:split={tab.view === 'split'} data-testid={tab.view === 'split' ? 'file-split' : undefined}
  onscrollcapture={follow}>
  {#if tab.view !== 'preview'}{@render source()}{/if}
  {#if tab.view !== 'source'}{@render rendered()}{/if}
</div>

<style>
  .page {
    flex: 1;
    min-height: 0;
    min-width: 0;
    overflow: auto;
    padding: 14px 18px 24px;
    border-top: 1px solid var(--color-border);
  }

  .sheet { max-width: var(--prose); margin: 0 auto; }

  /* The chat draws `#` two levels down, sized for an answer; a document's
     own headings read a step larger, its first two levels ruled. */
  .sheet :global(h3) { font-size: 1.6em; }
  .sheet :global(h4) { font-size: 1.3em; }
  .sheet :global(h3),
  .sheet :global(h4) { padding-bottom: 0.25em; border-bottom: 1px solid var(--color-border); }

  .views { flex: 1; min-height: 0; display: flex; flex-direction: column; }

  /* Source and page share the surface: side by side, stacked when the panel is narrow. */
  .split {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }

  .split > .page { border-left: 1px solid var(--color-border); }

  @container right-panel (width < 560px) {
    .split { grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(0, 1fr) minmax(0, 1fr); }
    .split > .page { border-left: none; }
  }
</style>
