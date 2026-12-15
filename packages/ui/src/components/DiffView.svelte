<script module lang="ts">
  /** Under this width two columns of code are too narrow to read: one column, and no switch. A pane that draws the switch itself reads it. */
  export const SPLIT_MIN_WIDTH = 560;
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { diffCounts, diffRows, diffRowsOf, splitRows, type DiffRow, type DiffSource } from '../lib/diff';
  import { diffPrefs } from '../lib/diff-prefs.svelte';
  import { markHtml, markText, wordMarks } from '../lib/diff-words';
  import { breakAfterOperators, escapeCode } from '../lib/diff-breaks';
  import DiffOptions from './DiffOptions.svelte';
  import ChangeCount from './ChangeCount.svelte';
  import { fill, strings } from '../lib/strings';
  import { codeLanguage, codeRow, highlightCode } from '../lib/code-highlight';
  import { whenIdle } from '../lib/idle';
  import { boxWidth } from '../lib/box-width';
  import WindowList from './WindowList.svelte';

  let {
    path,
    oldText,
    newText,
    doc,
    headless = false,
    grow = false
  }: {
    path: string;
    oldText: string;
    newText: string;
    /** The document `oldText` and `newText` come from, when there is one: its rows are read once and kept across mounts. */
    doc?: DiffSource;
    /** Under a line that already names the file and counts the lines: no heading of its own. */
    headless?: boolean;
    /** The only thing in a scrolling pane: the rows grow with it instead of scrolling in a box of their own. */
    grow?: boolean;
  } = $props();

  /** Rows drawn before the show-all button: the box shows about fourteen. */
  const FIRST_ROWS = 300;
  /** Characters of one line drawn before the show-all button: a minified or generated line would otherwise fill many screens. */
  const FIRST_CHARS = 2000;
  let width = $state(0);
  let rows = $derived(doc ? diffRowsOf(doc, diffPrefs.ignoreWhitespace) : diffRows(oldText, newText, { ignoreWhitespace: diffPrefs.ignoreWhitespace }));
  let counts = $derived(diffCounts(rows));
  let expanded = $state(false);
  let shown = $derived(expanded ? rows : rows.slice(0, FIRST_ROWS));
  /** A drawn line longer than the first characters: it shows its start until the button opens it. */
  let longLine = $derived(!expanded && shown.some((row) => row.kind !== 'gap' && row.text.length > FIRST_CHARS));
  let splittable = $derived(width >= SPLIT_MIN_WIDTH);
  let split = $derived(splittable && diffPrefs.split);
  let pairs = $derived(split ? splitRows(shown) : []);
  /** The changed words of the drawn rows only: a folded tail costs nothing. */
  let words = $derived(wordMarks(shown));
  /** Above this many rows an opened single column draws only the rows in its box. */
  const WINDOW_ROWS = 1000;
  let rowsBox = $state<HTMLDivElement>();
  let windowed = $derived(expanded && !grow && !split && rows.length > WINDOW_ROWS);
  let indexed = $derived(windowed ? rows.map((row, index) => ({ row, index })) : []);
  /** The longest line, drawn hidden so the rows scroll as far sideways whichever of them are drawn. */
  let widest = $derived.by(() => {
    if (!windowed || diffPrefs.wrap) return null;
    let best: Exclude<DiffRow, { kind: 'gap' }> | null = null;
    for (const row of rows) if (row.kind !== 'gap' && row.text.length > (best?.text.length ?? -1)) best = row;
    return best;
  });
  /** The heights of the rows drawn before the button, read as it opens them, so the row in view stays put. */
  let seed: Map<string, number> | null = null;
  /** Bumped when the code face changes: every height read so far is stale. */
  let faces = $state(0);
  /** Row heights by row index, gap rows included. New rows, width, face or wrapping measure them again. */
  let measured = $derived.by(() => {
    void [rows, width, diffPrefs.wrap, faces];
    const heights = seed ?? new Map<string, number>();
    seed = null;
    return heights;
  });

  /** Estimate unseen rows once per layout, from the folded rows or the first new window. */
  let estimate = $derived(measured.size ? [...measured.values()].reduce((sum, height) => sum + height, 0) / measured.size : 20);
  $effect(() => {
    if (!windowed || measured.size) return;
    let cancelled = false;
    void tick().then(() => {
      if (cancelled || !rowsBox) return;
      const drawn = rowsBox.querySelectorAll('[data-window-key]');
      let total = 0;
      for (const row of drawn) total += row.getBoundingClientRect().height;
      if (total > 0) estimate = total / drawn.length;
    });
    return () => { cancelled = true; };
  });

  function expand(): void {
    if (!grow && !split && rows.length > WINDOW_ROWS && rowsBox) {
      const heights = new Map<string, number>();
      rowsBox.querySelectorAll(':scope > .row').forEach((node, index) => {
        const height = node.getBoundingClientRect().height;
        if (height > 0) heights.set(String(index), height);
      });
      if (heights.size > 0) seed = heights;
    }
    expanded = true;
  }

  $effect(() => {
    if (!windowed) return;
    const changed = () => faces++;
    const choice = new MutationObserver(changed);
    choice.observe(document.documentElement, { attributes: true, attributeFilter: ['data-font', 'data-mono'] });
    document.fonts?.addEventListener('loadingdone', changed);
    return () => { choice.disconnect(); document.fonts?.removeEventListener('loadingdone', changed); };
  });
  const language = $derived(codeLanguage(path));
  /** Highlighted lines, kept with the text and grammar they were read from so a changed text never shows stale colors. */
  type Coded = { text: string; grammar: string | null; lines: string[] | null };
  let oldCoded = $state.raw<Coded | null>(null);
  let newCoded = $state.raw<Coded | null>(null);
  const oldCode = $derived(oldCoded?.text === oldText && oldCoded.grammar === language ? oldCoded.lines : null);
  const newCode = $derived(newCoded?.text === newText && newCoded.grammar === language ? newCoded.lines : null);
  /** Only a removed line reads the old side: context lines read the new one. A new file or a pure addition skips it. */
  const needsOld = $derived(rows.some((row) => row.kind === 'remove'));

  $effect(() => {
    const before = needsOld ? oldText : null;
    const after = newText;
    const grammar = language;
    let cancelled = false;
    // The plain rows draw first; the grammar runs once the fold has opened and the page is idle.
    const cancel = whenIdle(() => {
      void Promise.all([before === null ? null : highlightCode(before, grammar), highlightCode(after, grammar)]).then(([oldLines, newLines]) => {
        if (cancelled) return;
        if (before !== null) oldCoded = { text: before, grammar, lines: oldLines };
        newCoded = { text: after, grammar, lines: newLines };
      }).catch(() => { /* The plain diff remains available if a grammar cannot load. */ });
    }, { timeout: 300, fallback: 0 });
    return () => { cancelled = true; cancel(); };
  });

  function codeOf(row: Exclude<DiffRow, { kind: 'gap' }>): string | undefined {
    return row.kind === 'remove' ? oldCode?.[row.oldLine - 1] : newCode?.[row.newLine - 1];
  }

  /**
   * A line's markup: the grammar's spans, or the escaped text before it has run, the changed words marked
   * (lib/diff-words) and a break opportunity after each operator (lib/diff-breaks), so a wrapped line
   * breaks at a space or an operator, never inside a name. The marks and breaks add only their own tags.
   */
  function lineHtml(row: Exclude<DiffRow, { kind: 'gap' }>): string {
    // A cut line draws its plain start: the grammar's spans cannot be cut safely.
    if (!expanded && row.text.length > FIRST_CHARS) return breakAfterOperators(escapeCode(codeRow(row.text.slice(0, FIRST_CHARS))));
    const html = codeOf(row);
    const marks = words.get(row);
    if (html !== undefined) return breakAfterOperators(marks ? markHtml(html, marks) : html);
    // A plain row reads a CR as the grammar's rows do (lib/code-grammar `codeRow`).
    const text = codeRow(row.text);
    if (!marks) return breakAfterOperators(escapeCode(text));
    return breakAfterOperators(markText(text, marks).map((part) => (part.marked ? `<mark class="word">${escapeCode(part.text)}</mark>` : escapeCode(part.text))).join(''));
  }

  /** The gutter of a row: what a patch puts in its first column. */
  function sign(kind: string): string {
    if (kind === 'add') return '+';
    if (kind === 'remove') return '-';
    return ' ';
  }
</script>

<div class="diff code-syntax" class:grow data-testid="diff-view" data-path={path} data-language={language ?? 'text'} data-layout={split ? 'split' : diffPrefs.wrap ? 'wrapped' : 'unified'} use:boxWidth={(value) => (width = value)}>
  {#if !headless}
    <div class="head">
      <span class="path mono ui-label" title={path}>{path}</span>
      {#if counts.added > 0 || counts.removed > 0}
        <span class="count"><ChangeCount added={counts.added} removed={counts.removed} /></span>
      {/if}
      <DiffOptions split={splittable} />
    </div>
  {/if}
  <div class="well"><div class="rows mono" bind:this={rowsBox}>
    {#if rows.length === 0 && diffPrefs.ignoreWhitespace && oldText !== newText}
      <p class="same" data-testid="diff-whitespace-only">{strings.chat.diffWhitespaceOnly}</p>
    {:else if split}
      {#each pairs as pair, index (index)}
        {#if pair.kind === 'gap'}
          {@render gap(pair.hidden)}
        {:else}
          <div class="pair" data-testid="diff-pair">
            {@render side(pair.left, 'old')}
            {@render side(pair.right, 'new')}
          </div>
        {/if}
      {/each}
    {:else if windowed}
      {#if widest}
        <div class="row widest" aria-hidden="true"><span class="num"></span><span class="gutter"></span><span class="text">{codeRow(widest.text)}</span></div>
      {/if}
      {#key measured}
        <WindowList items={indexed} keyOf={(item) => String(item.index)} scrollRoot={rowsBox} {estimate} measurements={measured}>
          {#snippet row(item)}{@render unified(item.row)}{/snippet}
        </WindowList>
      {/key}
    {:else}
      {#each shown as row, index (index)}
        {@render unified(row)}
      {/each}
    {/if}
    {#if shown.length < rows.length}
      <button type="button" class="ghost small more" data-testid="diff-show-all" onclick={expand}>
        <span class="ui-label">{fill(strings.chat.diffShowAll, { count: String(rows.length) })}</span>
      </button>
    {:else if longLine}
      <button type="button" class="ghost small more" data-testid="diff-show-all" onclick={expand}>
        <span class="ui-label">{strings.chat.diffShowLong}</span>
      </button>
    {/if}
  </div></div>
</div>

{#snippet gap(hidden: number)}
  <div class="row gap" data-kind="gap">
    <span class="num"></span>
    <span class="gutter"></span>
    <span class="text">{fill(strings.chat.diffHidden, { count: String(hidden) })}</span>
  </div>
{/snippet}

{#snippet unified(row: DiffRow)}
  {#if row.kind === 'gap'}
    {@render gap(row.hidden)}
  {:else}
    <div class="row {row.kind}" data-kind={row.kind} data-testid="diff-row">
      <span class="num">{row.kind === 'remove' ? row.oldLine : row.newLine}</span>
      <span class="gutter">{sign(row.kind)}</span>
      <span class="text">{@render code(row)}</span>
    </div>
  {/if}
{/snippet}

{#snippet code(row: Exclude<DiffRow, { kind: 'gap' }>)}
  <!-- highlightCode escapes source text before adding its token spans, and lineHtml escapes a plain line. -->
  {@html lineHtml(row)}
{/snippet}

{#snippet side(row: Exclude<DiffRow, { kind: 'gap' }> | null, which: 'old' | 'new')}
  {#if row === null}
    <div class="row empty"><span class="num"></span><span class="gutter"></span><span class="text"></span></div>
  {:else}
    <div class="row {row.kind}" data-kind={row.kind}>
      <span class="num">{row.kind === 'context' ? (which === 'old' ? row.oldLine : row.newLine) : row.kind === 'remove' ? row.oldLine : row.newLine}</span>
      <span class="gutter">{sign(row.kind)}</span>
      <span class="text">{@render code(row)}</span>
    </div>
  {/if}
{/snippet}

<style>
  .diff {
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    max-width: 100%;
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-surface-3);
  }

  .path {
    flex: 1;
    min-width: 0;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .count {
    display: inline-flex;
    font-size: var(--text-xs);
    flex: none;
  }

  .rows {
    max-height: 320px;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 4px 0;
  }

  /* One scroll for the page, not one inside another: what a finger can drag. */
  .grow .rows {
    max-height: none;
    overflow-y: visible;
  }

  /* The whole panel is the diff: no card inside the card, the code to the edges and the bottom. */
  .diff.grow {
    border: none;
    border-radius: 0;
    flex: 1 0 auto;
  }

  /* Each row names its fill once: the fixed number column wears it too, so code scrolling under it never shows through. */
  .row {
    --row-bg: var(--color-surface-2);
    display: flex;
    align-items: flex-start;
    gap: 0;
    line-height: 1.55;
    background: var(--row-bg);
  }

  .more {
    margin: 4px 10px;
  }

  /* Two halves of one line: each keeps its own number, sign and wrap. */
  .pair {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  }

  .pair > .row:first-child {
    border-right: 1px solid var(--color-border);
  }

  /* Its text overflows the empty box sideways, as wide as a drawn row of it would. */
  .row.widest {
    height: 0;
    visibility: hidden;
  }

  .row.empty {
    --row-bg: var(--color-surface-3);
  }

  .same {
    margin: 0;
    padding: 6px 10px;
    color: var(--color-subtle);
    font-size: var(--text-sm);
  }

  /* The line number in the secondary ink: read beside the code, not hunted for. */
  .num {
    flex: none;
    width: var(--num-w);
    padding-right: 8px;
    text-align: right;
    color: var(--color-muted-foreground);
    font-variant-numeric: tabular-nums;
    user-select: none;
    background: var(--row-bg);
  }

  .gutter {
    flex: none;
    width: 14px;
    text-align: center;
    color: var(--color-subtle);
    user-select: none;
    background: var(--row-bg);
  }

  /* Split halves and the wrapped layout: a line breaks at a space or after an operator first (the <wbr>
     of lib/diff-breaks), inside a name only when it alone is wider than the column. A wrapped line
     hangs 2ch in under its first, and only the first carries a number, so a
     continuation never reads as a line of its own. */
  .text {
    flex: 1;
    min-width: 0;
    padding: 0 10px 0 2ch;
    text-indent: -2ch;
    white-space: pre-wrap;
    overflow-wrap: break-word;
  }

  /* A changed line keeps its code's own colours on a light tint (app.css's
     diff washes), marked by a bar in its gutter and its sign: no saturated
     block to read through. */
  .row.add {
    --row-bg: var(--diff-add-wash);
  }

  .row.remove {
    --row-bg: var(--diff-remove-wash);
  }

  /* The words that changed inside a changed line: a deeper wash of the line's own status colour. */
  .text :global(mark.word) {
    border-radius: 2px;
    color: inherit;
    background: var(--diff-add-word);
  }
  .row.remove .text :global(mark.word) { background: var(--diff-remove-word); }

  .row.add .gutter { color: var(--color-success); }
  .row.remove .gutter { color: var(--color-danger); }

  .row.gap {
    --row-bg: var(--color-surface-3);
    color: var(--color-subtle);
    font-size: var(--text-sm);
  }

  .row.gap .text { text-indent: 0; }
  /* A phone's column: a narrower number column leaves the code its width. */
  .diff { --num-w: 34px; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .diff { --num-w: 28px; }
    .num { padding-right: 6px; }
    .gutter { width: 12px; }
  }

  /* The default reads code as code, on desktop and phone: every line whole on
     one line, the rows scrolling sideways together under numbers that stay put,
     so no token is ever cut. The column is as wide as the longest line, so
     every row's fill reaches the end. "Wrap lines" and side by side wrap. */
  [data-layout='unified'] .rows { display: grid; grid-template-columns: minmax(100%, max-content); align-content: start; overflow-x: auto; }
  [data-layout='unified'] .text { padding-left: 0; text-indent: 0; white-space: pre; overflow-wrap: normal; }
  /* Chrome breaks at a <wbr> even under white-space: pre; one row a line means none of them. */
  [data-layout='unified'] .text :global(wbr) { display: none; }
  [data-layout='unified'] .num { position: sticky; left: 0; z-index: 1; }
  [data-layout='unified'] .gutter { position: sticky; left: var(--num-w); z-index: 1; }
  [data-layout='unified'] .more { justify-self: start; }

  /* One line a row runs past the right edge: a fade there says the line goes on, gone once scrolled to its
     end. It follows the rows' own sideways scroll, and a diff with nothing past the edge never draws it. */
  .well { position: relative; }
  @supports (animation-timeline: scroll()) {
    .well { timeline-scope: --diff-x; }
    [data-layout='unified'] .rows { scroll-timeline: --diff-x x; }
    [data-layout='unified'] .well::after {
      content: '';
      position: absolute;
      top: 0;
      right: 0;
      bottom: 0;
      width: 28px;
      background: linear-gradient(to left, var(--color-surface-2), transparent);
      pointer-events: none;
      opacity: 0;
      animation: scroll-edge-out linear both;
      animation-timeline: --diff-x;
      animation-range: calc(100% - 28px) 100%;
    }
  }
</style>
