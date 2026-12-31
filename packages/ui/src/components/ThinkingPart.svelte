<script lang="ts">
  import { secondClock } from '../lib/clock.svelte';
  import { Brain, ChevronRight } from '@lucide/svelte';
  import { renderMarkdown } from '../lib/markdown';
  import { workspace } from '../lib/workspace.svelte';
  import { ParagraphScan } from '../lib/message-display';
  import Draft from './Draft.svelte';
  import { strings } from '../lib/strings';
  import { elapsed } from '../lib/format';
  import { ThoughtTitleScan } from '../lib/tool-groups';
  import type { Store } from '../lib/store.svelte';
  import { richMarkdown } from '../lib/rich-markdown';
  import { viewerHost } from '../lib/media-gallery';
  import { errorText } from '../lib/errors';
  import { wasClosed, wasDropped } from '../lib/rpc-error';
  import { untrack } from 'svelte';

  /** `store` and `threadId` say where a thread link in the reasoning starts from. */
  /** `open` is the fold, the part's alone: a long run binds it to keep it while the row is away. */
  /** A `deferred` step's `text` is its first words: `title` is its fold's line, and `load` reads the rest on open. One whose words Boite no longer keeps has its `title` alone. */
  /** `says`: what a turn at work thinks (`LiveWork`), on two lines, over the line that says how long it has. */
  let { text, live = false, startedAt = null, finishedAt = null, store, threadId, revision, open = $bindable(false), deferred = false, title = null, says = null, load }: { text: string; live?: boolean; startedAt?: number | null; finishedAt?: number | null; store?: Store; threadId?: string; revision?: object; open?: boolean; deferred?: boolean; title?: string | null; says?: string | null; load?: () => Promise<void> } = $props();

  const took = $derived(says !== null || startedAt === null || (!live && finishedAt === null) ? '' : elapsed((live ? secondClock.now : finishedAt!) - startedAt));
  // A diagram in the reasoning opens in the timeline's viewer.
  const viewers = viewerHost();

  const empty = $derived(text.trim().length === 0);
  // What the step is about ("Inspecting the driver"), the plain word while it has none.
  // The scan resumes where the last delta left off.
  const titles = new ThoughtTitleScan();
  const label = $derived(says ?? title ?? titles.title(text) ?? strings.chat.thinking);
  const shown = $derived(open && !empty);

  // Each open of a preview reads the rest once; a failure says why and the next open tries again.
  // A read the connection lost waits for it and asks again: it changes nothing on the core.
  let loading = $state(false);
  let loadError = $state<string | null>(null);
  let offline = $state(false);
  $effect(() => {
    if (!shown || !deferred || !load || (offline && store!.connection !== 'ready')) return;
    untrack(() => {
      if (loading) return;
      loading = true;
      loadError = null;
      offline = false;
      // `loading` clears before `offline` sets: a reconnect can drop the call after
      // the connection already reads ready, and the rerun must find it free.
      load().then(() => { loading = false; }, reason => {
        loading = false;
        if (store && (wasDropped(reason) || wasClosed(reason))) offline = true;
        else loadError = errorText(reason);
      });
    });
  });
  $effect(() => { if (!open) { loadError = null; offline = false; } });

  // Built on the first open, then folded rather than thrown away: that is what
  // gives the height something to animate on the way back.
  let built = $state(false);
  $effect(() => {
    if (open) built = true;
  });

  // One block per paragraph, like Prose: a new paragraph renders alone and the
  // earlier ones keep their nodes, folded or not.
  const scan = new ParagraphScan();
  const content = $derived.by(() => {
    const blocks = scan.blocks(text, live, revision);
    return { blocks, pending: live ? scan.draft(text) : { parts: [], drawing: false } };
  });
</script>


<div class="thinking" class:says={says !== null} class:ended={!live && says === null} data-testid="thinking-part">
  <button
    type="button"
    class="ghost head"
    data-testid="thinking-toggle"
    aria-expanded={empty ? undefined : shown}
    title={empty ? undefined : shown ? strings.chat.thinkingHide : strings.chat.thinkingShow}
    onclick={() => (open = !open)}
  >
    <span class="glyph"><Brain size={15} strokeWidth={1.75} /></span>
    <span class="label ui-label" data-testid="thinking-label" title={empty ? undefined : label}>{label}</span>
    {#if took}<span class="took ui-label" class:settled={!live} data-testid="thinking-elapsed">{took}</span>{/if}
    {#if live && says === null}
      <span class="dot" aria-label={strings.chat.streaming}></span>
    {/if}
    {#if !empty}<span class="fold-caret" class:open={shown} aria-hidden="true"><ChevronRight size={12} /></span>{/if}
  </button>

  <div class="disclosure-fold" class:open={shown} inert={!shown}>
    <div>
      {#if built}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="body" data-testid="thinking-text" use:richMarkdown={{ onenlarge: viewers ? item => { viewers.open({ items: [item], index: 0 }); viewers.release(item.src); } : undefined, viewBlock: store ? html => store.viewBlock(html) : undefined }} onclick={event => workspace.followThreadLink(event, store, threadId)}>
          {#each content.blocks as block, index (index)}<div class="paragraph">{@html renderMarkdown(block)}</div>{/each}
          {#if content.pending.parts.length}<div class="paragraph"><Draft parts={content.pending.parts} /></div>{/if}
          {#if content.pending.drawing}<div class="drawing-pending" role="status" aria-label={strings.chat.drawingPending}></div>{/if}
          {#if deferred && (loading || offline)}<p class="note" role="status" data-testid="thinking-loading">{strings.chat.thinkingLoading}</p>{/if}
          {#if deferred && loadError}<p class="note error" role="alert">{loadError}</p>{/if}
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .thinking {
    max-width: 100%;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--activity-gap);
    min-height: var(--control);
    height: auto;
    max-width: 100%;
    padding: var(--activity-padding);
    color: var(--color-muted-foreground);
    font-size: var(--step-size, var(--text-sm));
  }

  .glyph { display: inline-flex; flex: none; width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .took { flex: none; color: var(--color-muted-foreground); font-size: var(--text-sm); font-variant-numeric: tabular-nums; }
  /* A finished thought's time is read on demand, like a finished step's (ToolCard). */
  .took.settled { opacity: 0; transition: opacity var(--dur-2); }
  .head:hover > .took.settled, .head:focus-visible > .took.settled, .head[aria-expanded='true'] > .took.settled { opacity: 1; }

  .head:hover:not(:disabled) {
    color: var(--color-foreground);
  }

  .label {
    /* A thought's title can be a whole sentence: it shrinks to an ellipsis, the time and caret stay. */
    flex: 0 1 auto;
    min-width: 0;
    font-weight: 400;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* A phone's column cuts most titles: two lines read it whole, the glyph stays on the first. Not while it is
     thought: the title is then each new paragraph's, written letter by letter, and the row went up and down with it.
     What a turn at work thinks has them in any window. The lines keep their own box: in the padding of a trimmed
     one (`ui-label`), the top of a third showed. */
  .says > .head { display: grid; grid-auto-flow: column; justify-content: start; align-content: center; align-items: start; }
  .says .label { white-space: normal; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; max-height: 2lh; }
  .says :is(.label, .took) { padding-block: 0; text-box: normal; }
  .says :is(.glyph, .fold-caret) { height: 1lh; align-items: center; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .ended > .head { display: grid; grid-auto-flow: column; justify-content: start; align-content: center; align-items: start; }
    .ended .label { white-space: normal; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; max-height: 2lh; }
    .ended :is(.label, .took) { padding-block: 0; text-box: normal; }
    .ended :is(.glyph, .fold-caret) { height: 1lh; align-items: center; }
  }

  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    /* Thinking is working: the accent, never the amber that asks for the owner. */
    background: var(--color-accent);
    animation: pulse 1.6s var(--loop-ease-in-out-48) infinite var(--loops);
  }

  .body {
    margin: 4px 0 8px calc(var(--activity-padding) + var(--activity-glyph) / 2);
    padding: 4px var(--activity-padding) 4px calc(var(--activity-glyph) / 2 + var(--activity-gap));
    border-left: 1px solid var(--color-border);
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    white-space: pre-wrap;
    word-break: break-word;
  }

  .note { margin: 4px 0 0; white-space: normal; }
  .note.error { color: var(--color-danger); overflow-wrap: anywhere; }

  /* An endless loop stops under reduced motion; the static mark keeps its colour. */
  @media (prefers-reduced-motion: reduce) { .dot { animation: none; } }
  :global(html[data-motion='reduced']) .dot { animation: none; }
</style>
