<script lang="ts">
  import { ChevronDown, Scale } from '@lucide/svelte';
  import type { DecisionAsk, QuestionAnswer } from '@boite/contracts';
  import { keepFocus } from '../lib/focus';
  import { mailPlanText } from '../lib/mail-plan';
  import { openDecisionReview } from '../lib/question-page';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import DecisionActions from './DecisionActions.svelte';

  /**
   * A mochi's decision card (`boite ask --decide`): its title, exactly what
   * goes, what it leaves undone, then Not yet, Review and Go. Go is good once,
   * for these lines only; the core refuses an answer from anyone but the owner
   * and holds the same card back for a day after Not yet (agents/decisions.ts).
   */
  let {
    store,
    threadId,
    questionId,
    text,
    decision,
    answer,
    withdrawn = false,
    pending,
    docked = false,
    respond
  }: {
    /** The store of the machine that owns the thread. */
    store: Store;
    threadId: string;
    questionId: string;
    /** The card's title. */
    text: string;
    decision: DecisionAsk;
    answer: QuestionAnswer | null;
    /** The mochi took it back before anyone answered. */
    withdrawn?: boolean;
    /** False on a card that closed without an answer. */
    pending: boolean;
    /** Drawn inside the dock above the composer, whose own row names it: no frame, no heading. */
    docked?: boolean;
    /** Answers the card. False gives it back. */
    respond: (optionId: 'go' | 'later') => Promise<unknown>;
  } = $props();

  const words = $derived(strings.decisions);
  /** A Mail trigger's plan (`boite mochi mail plan`) reads in the user's language; any other card as its mochi wrote it. */
  const shown = $derived(decision.mail ? mailPlanText(decision.mail) : { title: text, lines: decision.lines, notDone: decision.notDone });
  let expanded = $state(false);
  let busy = $state(false);

  async function pick(optionId: 'go' | 'later'): Promise<void> {
    if (busy) return;
    busy = true;
    if ((await respond(optionId)) === false) busy = false;
  }

  function verdict(given: QuestionAnswer | null): string {
    const outcome = given?.optionIds[0];
    if (given === null) return withdrawn ? words.withdrawn : words.closed;
    return outcome === 'go' ? words.went : outcome === 'later' ? words.heldBack : words.dismissed;
  }
</script>

{#snippet scope()}
  <div class="goes">
    <p class="lead">{words.goes}</p>
    <ul data-testid="decision-lines">
      {#each shown.lines as line, index (index)}<li>{line}</li>{/each}
    </ul>
  </div>
  <p class="not-done" data-testid="decision-not-done">{fill(words.notDone, { text: shown.notDone })}</p>
{/snippet}

<!-- An answer this client just sent clears the pending list before the card's answer arrives: it stays busy until then. -->
{#if answer !== null || (!pending && !busy)}
  <div class="decision-card resolved" data-testid="decision-card" data-state={answer === null ? 'closed' : 'answered'} data-outcome={answer?.optionIds[0]}>
    <button class="ghost receipt" type="button" aria-expanded={expanded} onclick={() => expanded = !expanded}>
      <span class="glyph"><Scale size={15} strokeWidth={1.75} /></span>
      <span class="verdict ui-label" data-testid="decision-verdict">{verdict(answer)}</span>
      <span class="given ui-label">{shown.title}</span>
      <ChevronDown size={14} aria-hidden="true" />
    </button>
    {#if expanded}
      {@render scope()}
      {#if decision.review}
        {@const review = decision.review}
        <p class="lead">{words.review}: {review.kind === 'browser' ? review.url : review.kind === 'diff' ? review.path ?? strings.decisions.diff : review.path + (review.line ? ':' + review.line : '')}</p>
      {/if}
    {/if}
  </div>
{:else}
  <div class="decision-card" class:docked data-testid="decision-card" data-state="pending" role="group" aria-label={words.heading}>
    {#if !docked}
      <div class="head">
        <span class="glyph"><Scale size={15} strokeWidth={1.75} /></span>
        <span class="muted ui-label">{words.heading}</span>
      </div>
    {/if}
    <p class="title" data-testid="decision-title">{shown.title}</p>
    {@render scope()}

    <!-- The app's one decision pair (DecisionActions.svelte): outlines first, the solid primary last. -->
    <DecisionActions>
      <button type="button" class="secondary" data-testid="decision-later" disabled={busy} onmousedown={keepFocus} onclick={() => pick('later')}><span class="ui-label">{words.later}</span></button>
      {#if decision.review}
        {@const review = decision.review}
        <button type="button" class="secondary" data-testid="decision-review" onmousedown={keepFocus} onclick={() => void openDecisionReview(store, threadId, questionId, review)}><span class="ui-label">{words.review}</span></button>
      {/if}
      <button type="button" class="primary" data-testid="decision-go" disabled={busy} onmousedown={keepFocus} onclick={() => pick('go')}><span class="ui-label">{words.go}</span></button>
    </DecisionActions>
  </div>
{/if}

<style>
  .decision-card {
    border: 1px solid var(--color-accent);
    border-radius: var(--radius-md);
    background: var(--color-surface);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }

  .decision-card.docked {
    border: none;
    background: transparent;
    padding: 4px 10px 8px;
  }
  /* Docked, the card stands under the composer's cap (ThreadDecision): the
     list gives way and scrolls down to one line, so the pair under it stays
     whole even with six lines on a small phone (as AgentSettingCard). */
  .decision-card.docked { min-height: 0; }
  .decision-card.docked > :global(*) { flex: none; }
  .decision-card.docked > .goes { flex: 0 1000 auto; min-height: calc(2lh + 4px); display: flex; flex-direction: column; }
  .decision-card.docked > .goes > ul { flex: 0 1 auto; min-height: 1lh; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  /* Shorter still (a phone with its keyboard up), the card scrolls whole (ThreadDecision) and its pair sticks to the foot. */
  .decision-card.docked > :global(.decision-actions) { position: sticky; bottom: 0; z-index: 1; background: var(--decision-fill, var(--color-composer-surface)); }

  .head { display: flex; align-items: center; gap: 6px; min-width: 0; }
  .head .muted { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--color-muted-foreground); }
  .glyph { display: inline-flex; flex: none; color: var(--color-muted-foreground); }

  .title { margin: 0; font-size: var(--text-sm); font-weight: 600; overflow-wrap: anywhere; }
  .goes { display: grid; gap: 4px; min-width: 0; }
  .lead, .not-done { margin: 0; font-size: var(--text-xs); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }
  li { overflow-wrap: anywhere; }
  li::before { content: '· '; color: var(--color-subtle); }

  /* Closed: one quiet row in the timeline, like an answered question. */
  .decision-card.resolved {

    border: none;
    background: transparent;
    min-height: var(--control);
    padding: 0;
    color: var(--color-muted-foreground);
  }
  .receipt { justify-content: flex-start; gap: var(--activity-gap); padding: var(--activity-padding); min-width: 0; width: 100%; color: inherit; }
  .receipt :global(svg) { flex: none; }
  .receipt[aria-expanded=true] > :global(svg) { transform: rotate(180deg); }
  .receipt[aria-expanded=true] { height: auto; min-height: var(--control); }
  .receipt[aria-expanded=true] .given { white-space: normal; text-align: left; overflow-wrap: anywhere; }
  .resolved .glyph { width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .verdict { flex: none; font-size: var(--text-sm); }
  .given { min-width: 0; font-size: var(--text-sm); color: var(--color-foreground); overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
