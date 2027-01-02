<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import { count as formatCount } from '../lib/format';
  import { deskTells, type DeskThread } from '../lib/mochi-desk';
  import { fill, strings } from '../lib/strings';
  import FailMark from './FailMark.svelte';

  /**
   * The threads a mochi still handles, stacked in one line under its card: how many, how many of them need the user
   * and how many are at work. The user unfolds them and folds them back (lib/mochi-stacks.svelte.ts). Folded, the
   * edges of the cards below show under it, and it is lit while it holds the thread on screen.
   */
  let { threads, name, open, lit, controls, ontoggle }: {
    threads: DeskThread[];
    /** The mochi's name, for the spoken one. */
    name: string;
    open: boolean;
    /** One of these threads is on screen. */
    lit: boolean;
    controls: string;
    ontoggle: () => void;
  } = $props();
  const words = $derived(strings.sidebar.mochis);
  const many = $derived(threads.length === 1 ? words.stackOne : fill(words.stackMany, { count: formatCount(threads.length) }));
  const tells = $derived(deskTells(threads));
  const label = $derived(fill(words.stack, { name, what: [many, ...tells.map(tell => `${strings.sidebar.state[tell.kind]} ${tell.count}`)].join(', ') }));
</script>

<div class="stack" class:open class:two={threads.length === 2} class:one={threads.length === 1}>
  <button type="button" class="ghost line" class:lit={lit && !open} data-testid="sidebar-mochi-stack" aria-label={label} title={label}
    aria-expanded={open} aria-controls={controls} onclick={ontoggle}>
    <span class="fold-caret" class:open><ChevronRight size={12} aria-hidden="true" /></span>
    <span class="many">{many}</span>
    <span class="tells" class:pair={tells.length > 1} aria-hidden="true">
      {#each tells as tell (tell.kind)}
        <span class="tell" data-state={tell.kind} data-count={tell.count}>
          {#if tell.kind === 'working'}<span class="work-ring"></span>{:else if tell.kind === 'error'}<FailMark size={10} />{:else}<span class="dot"></span>{/if}
          <span class="word">{strings.sidebar.state[tell.kind]}</span><span class="number">{formatCount(tell.count)}</span>
        </span>
      {/each}
    </span>
  </button>
</div>

<style>
  /* Its own width decides whether the marks keep their words, in the size of its text. */
  .stack { --edge: 3px; container: mochi-stack / inline-size; position: relative; margin-top: 2px; padding-bottom: calc(2 * var(--edge)); font-size: var(--text-xs);
    transition: padding-bottom var(--dur-3) var(--ease-out-quint); }
  /* The cards under the first: an edge each, narrower the deeper it is. Unfolded, they are the rows. */
  .stack::before, .stack::after { content: ''; position: absolute; box-sizing: border-box; height: 12px; border: 1px solid var(--color-border); border-top: none;
    border-radius: 0 0 var(--radius-md) var(--radius-md); background: var(--color-hover); transition: opacity var(--dur-2) var(--ease-out-quint); }
  .stack::before { inset: auto 7px var(--edge); z-index: 1; }
  .stack::after { inset: auto 14px 0; }
  .stack.two::after, .stack.one::before, .stack.one::after, .stack.open::before, .stack.open::after { opacity: 0; }
  .stack.two { padding-bottom: var(--edge); }
  .stack.two::before { bottom: 0; }
  .stack.one, .stack.open { padding-bottom: 0; }
  .line { position: relative; z-index: 2; display: flex; align-items: center; justify-content: flex-start; gap: 6px; width: 100%; height: 30px; padding: 0 10px 0 8px;
    border-radius: var(--radius-md); background: color-mix(in srgb, var(--color-foreground) 4%, var(--color-surface)); box-shadow: inset 0 0 0 1px var(--color-border);
    color: var(--color-muted-foreground); font-size: inherit; font-weight: 500; text-align: left; }
  .line:hover:not(:disabled), .line.lit { background: color-mix(in srgb, var(--color-foreground) 8%, var(--color-surface)); color: var(--color-foreground); }
  .line:active:not(:disabled) { transform: none; }
  .line:focus-visible { outline-offset: -2px; }
  .many { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tells { display: flex; flex: none; gap: 12px; color: var(--color-muted-foreground); font-weight: 400; font-variant-numeric: tabular-nums; }
  .tell { display: inline-flex; align-items: center; gap: 5px; white-space: nowrap; }
  .tell[data-state='waiting'] .number { color: var(--color-live-text); font-weight: var(--weight-title); }
  .tell[data-state='error'] .number { color: var(--color-danger); font-weight: var(--weight-title); }
  @container mochi-stack (width < 20em) { .word { display: none; } }
  @container mochi-stack (width < 27em) { .pair .word { display: none; } }
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-live); }
  .work-ring { box-sizing: border-box; width: 10px; height: 10px; flex: none; border: 1.5px solid var(--color-accent); border-top-color: transparent; border-radius: var(--radius-full); animation: spin 0.9s steps(54) infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .work-ring { animation: none; } .stack, .stack::before, .stack::after { transition: none; } }
  :global(html[data-motion='reduced']) .work-ring { animation: none; }
</style>
