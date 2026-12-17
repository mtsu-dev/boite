<script lang="ts">
  import { Columns2, Eye, Pencil } from '@lucide/svelte';
  import type { MarkdownTab } from '../lib/markdown-view.svelte';
  import { strings } from '../lib/strings';

  /** A Markdown file's two head buttons: the page or its source, and both side by side. */
  let { tab, readOnly }: { tab: MarkdownTab; readOnly: boolean } = $props();
  const toPage = $derived(tab.view !== 'preview');
  const label = $derived(toPage ? strings.files.showPage : readOnly ? strings.files.showSource : strings.files.editSource);
</script>

<button type="button" class="ghost small icon" data-testid="file-markdown-toggle" data-view={tab.view}
  title={label} aria-label={label} onclick={() => tab.toggle()}>
  {#if toPage}<Eye size={13} strokeWidth={1.75} />{:else}<Pencil size={13} strokeWidth={1.75} />{/if}
</button>
<button type="button" class="ghost small icon view-split" data-testid="file-markdown-split" title={strings.files.sideBySide}
  aria-label={strings.files.sideBySide} aria-pressed={tab.view === 'split'} onclick={() => tab.split()}>
  <Columns2 size={13} strokeWidth={1.75} />
</button>

<style>
  .view-split[aria-pressed='true'] { background: var(--color-active); color: var(--color-foreground); }
</style>
