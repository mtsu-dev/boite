<script lang="ts">
  import { codeRow } from '../lib/code-highlight';
  import { strings } from '../lib/strings';

  /**
   * The read-only view a paired device gets: no editor, and lines that wrap to
   * the panel's width, each under its own number, so a phone never scrolls sideways.
   */
  let { text, colored, highlight }: { text: string; colored: string[] | null; highlight: number | null } = $props();

  let list = $state<HTMLOListElement | undefined>(undefined);
  // The line whoever opened the tab named, brought to the middle of the view.
  $effect(() => {
    const line = highlight;
    const node = list;
    if (line === null || !node) return;
    node.querySelector<HTMLElement>(`[data-line="${line}"]`)?.scrollIntoView?.({ block: 'center' });
  });
</script>

<ol class="lines mono" data-testid="file-lines" aria-label={strings.files.editorLabel} bind:this={list}>
  {#each text.split('\n') as row, index (index)}
    <li class="line" class:on={index + 1 === highlight} data-testid="file-line" data-line={index + 1}>
      <span class="line-number" aria-hidden="true">{index + 1}</span>
      <!-- highlightCode escapes the file and emits only token spans. -->
      <span class="line-text code-syntax">{#if colored?.[index] !== undefined}{@html colored[index]}{:else}{codeRow(row)}{/if}</span>
    </li>
  {/each}
</ol>

<style>
  .lines {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 6px 0;
    overflow-y: auto;
    overflow-x: hidden;
    list-style: none;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface-2);
    font-size: var(--text-xs);
    line-height: 1.6;
  }

  .line {
    display: flex;
    align-items: flex-start;
  }

  .line.on {
    background: var(--color-selection);
  }

  .line-number {
    flex: none;
    width: 44px;
    padding-right: 8px;
    text-align: right;
    color: var(--color-subtle);
    font-variant-numeric: tabular-nums;
    user-select: none;
  }

  .line.on .line-number { color: var(--color-foreground); font-weight: 600; }

  .line-text {
    flex: 1;
    min-width: 0;
    padding-right: 10px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 2;
  }
</style>
