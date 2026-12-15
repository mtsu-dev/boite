<script lang="ts">
  import { untrack } from 'svelte';
  import { codeRow } from '../lib/code-highlight';
  import { strings } from '../lib/strings';
  import WindowList from './WindowList.svelte';

  let { lines, colored, highlight }: {
    lines: string[];
    colored: string[] | null;
    highlight: number | null;
  } = $props();

  /** Past this many lines a paired device's list mounts only the lines near its view. */
  const WINDOW_LINES = 1000;
  /** One unwrapped read-only line, `--text-xs` at a line height of 1.6: what an unmeasured row is worth. */
  const ROW = 21;

  let lineCount = $derived(lines.length);
  let lineList = $state<HTMLElement | undefined>(undefined);
  let windowed = $derived(lineCount > WINDOW_LINES);
  let lineNumbers = $derived(windowed ? Array.from({ length: lineCount }, (_, index) => index + 1) : []);
  /** Measured row heights, by key. A new text or width keys every row anew, so the heights measured for another go. */
  const lineHeights = new Map<string, number>();
  let resized = $state(0);
  let revisions = 0;
  let lineKey = $derived.by(() => {
    void lines;
    void resized;
    const revision = ++revisions;
    return (line: number) => `${revision}:${line}`;
  });
  let reveals = 0;

  /**
   * Brings a line of the windowed list into view, mounted or not: the list moves by the
   * estimated height of the lines above it, then aligns the row each frame until the rows
   * mounted around it are measured and it stays put. `start` puts the share `within` of the
   * row above the top edge. The reader's own scroll ends it.
   */
  async function reveal(list: HTMLElement, line: number, block: 'center' | 'start', within = 0): Promise<void> {
    const token = ++reveals;
    const key = lineKey;
    const seek = () => {
      let above = 0;
      for (let at = 1; at < line; at++) above += lineHeights.get(key(at)) ?? ROW;
      list.scrollTop = block === 'center' ? above - list.clientHeight / 2 : above;
    };
    seek();
    const stop = () => { if (token === reveals) reveals++; };
    const inputs = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;
    for (const input of inputs) list.addEventListener(input, stop, { passive: true });
    const frame = () => new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
    try {
      let moved = true;
      for (let frames = 0; frames < 20; frames++) {
        await frame();
        if (token !== reveals || !list.isConnected) return;
        const node = list.querySelector<HTMLElement>(`[data-line="${line}"]`);
        // A newly measured wrapped row can push the target out of the mounted range.
        if (!node) { seek(); moved = true; continue; }
        const row = node.getBoundingClientRect();
        const view = list.getBoundingClientRect().top + list.clientTop;
        const off = row.top - view + (block === 'center' ? (row.height - list.clientHeight) / 2 : within * row.height);
        if (Math.abs(off) < 1 && !moved) return;
        moved = Math.abs(off) >= 1;
        if (moved) list.scrollTop += off;
      }
    } finally {
      for (const input of inputs) list.removeEventListener(input, stop);
    }
  }

  $effect(() => {
    const line = highlight;
    const list = lineList;
    if (line === null || !list) return;
    if (!untrack(() => windowed)) {
      list.querySelector<HTMLElement>(`[data-line="${line}"]`)?.scrollIntoView?.({ block: 'center' });
      return;
    }
    untrack(() => void reveal(list, line, 'center'));
    return () => { reveals++; };
  });

  // A turned phone or a dragged panel wraps the lines anew: the line at the top stays there. This observer is made
  // before the list's own, so it reads that line from the heights measured at the old width, before they change.
  let listWidth: number | null = null;
  let rewrap = 0;
  const widths = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(([entry]) => {
    const list = lineList;
    const next = Math.round(entry?.contentRect.width ?? 0);
    if (!list || entry?.target !== list || listWidth === null || next === listWidth) { listWidth = next; return; }
    listWidth = next;
    const rows = list.firstElementChild;
    const view = list.getBoundingClientRect().top + list.clientTop;
    const y = rows ? view - rows.getBoundingClientRect().top : list.scrollTop;
    const key = lineKey;
    let line = 1, top = 0;
    for (; line < lineCount && top + (lineHeights.get(key(line)) ?? ROW) <= y; line++) top += lineHeights.get(key(line)) ?? ROW;
    const within = Math.max(0, y - top) / (lineHeights.get(key(line)) ?? ROW);
    cancelAnimationFrame(rewrap);
    rewrap = requestAnimationFrame(() => {
      resized++;
      void reveal(list, line, 'start', within);
    });
  });
  $effect(() => {
    const list = lineList;
    if (!list || !windowed || !widths) return;
    listWidth = null;
    widths.observe(list);
    return () => { widths.unobserve(list); cancelAnimationFrame(rewrap); };
  });
  $effect(() => () => widths?.disconnect());
</script>

{#snippet numbered(line: number, text: string)}
  <span class="line-number" aria-hidden="true">{line}</span>
  <!-- highlightCode escapes the file and emits only token spans. -->
  <span class="line-text code-syntax">{#if colored?.[line - 1] !== undefined}{@html colored[line - 1]}{:else}{codeRow(text)}{/if}</span>
{/snippet}

{#if windowed}
  <!-- A long file mounts only the lines near the view, each still told where it sits in the whole. -->
  <div role="list" class="lines mono" data-testid="file-lines" aria-label={strings.files.editorLabel} bind:this={lineList}>
    <WindowList items={lineNumbers} keyOf={lineKey} scrollRoot={lineList} estimate={ROW} measurements={lineHeights}>
      {#snippet row(line)}
        <div role="listitem" class="line" class:on={line === highlight} data-testid="file-line" data-line={line}
          aria-posinset={line} aria-setsize={lineCount}>{@render numbered(line, lines[line - 1] ?? '')}</div>
      {/snippet}
    </WindowList>
  </div>
{:else}
  <!-- A paired device only reads: no editor, and lines that wrap to the
       panel's width, each under its own number, so a phone never scrolls sideways. -->
  <ol class="lines mono" data-testid="file-lines" aria-label={strings.files.editorLabel} bind:this={lineList}>
    {#each lines as text, index (index)}
      <li class="line" class:on={index + 1 === highlight} data-testid="file-line" data-line={index + 1}>{@render numbered(index + 1, text)}</li>
    {/each}
  </ol>
{/if}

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
    transition-property: none;
    flex: 1;
    min-width: 0;
    padding-right: 10px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 2;
  }
</style>
