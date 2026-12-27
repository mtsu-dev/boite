<script lang="ts">
  import type { DraftPart } from '../lib/draft-parts';
  import { writtenText } from '../lib/written-text';

  /**
   * The block an answer or a reasoning is writing (`DraftParts`). The lines
   * already complete keep their nodes and their layout: a new word changes the
   * end of the last run alone. What a line closes, `code`, bold or italics, shows as such at once.
   */
  let { parts }: { parts: DraftPart[] } = $props();
</script>

{#snippet lines(runs: string[][])}{#each runs as run, at (at)}<span class="lines" use:writtenText={run}></span>{/each}{/snippet}

{#each parts as part, index (index)}{#if part.fence !== null}<pre data-language={part.fence || undefined}><code>{@render lines(part.runs)}</code></pre>{:else}<p>{@render lines(part.runs)}</p>{/if}{/each}

<style>
  p { white-space: pre-wrap; }
  /* Blocks of their own: the engine keeps their layout while the lines under them grow. */
  .lines, pre > code { display: block; }
</style>
