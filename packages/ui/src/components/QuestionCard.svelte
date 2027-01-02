<script lang="ts">
  import type { Snippet } from 'svelte';
  import { Check, ChevronDown, ChevronRight, ChevronUp, Globe, MessageCircleQuestionMark, Paperclip } from '@lucide/svelte';
  import type { QuestionAnswer, QuestionOption } from '@boite/contracts';
  import { choiceDigit, keepFocus, stepChoice } from '../lib/focus';
  import { glides } from '../lib/motion';
  import { fill, strings } from '../lib/strings';
  import { answerSummary } from '../lib/answer-receipt';
  import CodeText from './CodeText.svelte';
  import DecisionHead from './DecisionHead.svelte';
  import DecisionActions from './DecisionActions.svelte';
  import { questionText } from '../lib/question-text';

  let {
    text,
    explains,
    options,
    allowText,
    multiple,
    async = false,
    docked = false,
    folded = false,
    compact = false,
    written = $bindable(''),
    ontoggle,
    count = 1,
    head,
    answer,
    withdrawn = false,
    pending,
    picked = $bindable([]),
    drafted = false,
    replying = false,
    next = false,
    submit,
    skip,
    onwrite,
    page,
    onopen
  }: {
    text: string;
    /** Draws the Markdown under the question. Its owner gives it: an answer's text loads lazy parts, and this card is one. */
    explains?: Snippet<[string]>;
    options: QuestionOption[];
    allowText: boolean;
    multiple: boolean;
    /** Asked with `boite ask`: the agent did not stop for it and the answer reaches it later. */
    async?: boolean;
    /**
     * Drawn at the top of the composer: the question once, in bold on a line
     * of its own, the fold a compact group at its end, what explains it under
     * it as Markdown (`lib/question-text.ts`), the options as rows
     * numbered for the keyboard (the composer's 1 to 9), then Skip question.
     * While the composer answers it (`replying`), the composer's Send reads
     * Answer and is the one commit: it takes the picks with its text and
     * files. A question the composer does not answer keeps its own Answer.
     */
    docked?: boolean;
    /** Docked and folded: the head alone, the question on one line. */
    folded?: boolean;
    compact?: boolean;
    written?: string;
    count?: number;
    ontoggle?: () => void;
    /** What the dock adds to the head's end: its fold. */
    head?: Snippet;
    answer: QuestionAnswer | null;
    /** The agent took it back before anyone answered. */
    withdrawn?: boolean;
    /** False on a card whose turn ended before anyone answered: nothing to press. */
    pending: boolean;
    /** The options picked, held outside so the composer's Send can take them (`lib/question-reply.svelte.ts`). */
    picked?: string[];
    /** The composer holds text or files for this answer: Answer needs no option then. */
    drafted?: boolean;
    /** The composer is this question's free field and its Send the commit: the card has no Answer of its own. */
    replying?: boolean;
    /** Another question follows this one in the dock: Answer's tooltip says it shows that one next. */
    next?: boolean;
    /** False when the answer did not reach the core: the card is given back to answer again. */
    submit: (optionIds: string[]) => unknown;
    /** Resolve without sending an answer. A failure leaves the card usable. */
    skip?: () => unknown;
    /** Hands the composer to this question, when another one or an ordinary message has it. */
    onwrite?: () => void;
    /** The page asked with `boite ask --open`, and what its Open button does. */
    page?: string;
    onopen?: () => unknown;
  } = $props();
  const uid = $props.id();

  const told = $derived(questionText(text));
  let sending = $state<'answer' | 'skip' | null>(null);
  const sent = $derived(sending !== null);
  let open = $state(false);
  const answered = $derived(answer?.byScript ? strings.chat.questionAnsweredByScript : strings.chat.questionAnswered);
  const verdict = $derived(answered.split('{answer}') as [string, string?]);
  let built = $state(false);
  $effect(() => { if (open) built = true; });

  const ready = $derived(picked.length > 0 || drafted || !!written.trim());
  /** The card's own Answer: on the timeline, and docked whenever the composer does not answer this question. */
  const answers = $derived(!docked || !replying);
  /**
   * Choices and nothing picked: Answer waits as an outline in the muted ink,
   * its tooltip says what makes it act, and a press goes to the first choice.
   * At the first pick it becomes the primary.
   */
  const waiting = $derived((options.length > 0 || compact) && !ready);
  let responseField = $state<HTMLInputElement>();

  /**
   * The docked choices get a room: the composer's cap on the question
   * (`ThreadDecision`'s `--question-cap`) less what the question holds
   * besides them, so its head and its pair always show whole. Whole rows
   * only: when they do not all fit, the list stops under the last row that
   * does and a line counts the rest. Settled before the card arrives, so its
   * growth never reflows the count, and the end frame is the reduced-motion one.
   */
  let list = $state<HTMLDivElement | undefined>(undefined);
  let below = $state(0);
  /** The rows over the list's top edge once it scrolled: Tab onto a lower choice scrolls the list too. */
  let above = $state(0);
  /** Where each row ends, from the list's top with no scroll. */
  function ends(): number[] {
    if (!list) return [];
    const top = list.getBoundingClientRect().top - list.scrollTop;
    return Array.from(list.children).map((row) => row.getBoundingClientRect().bottom - top);
  }
  /** The count line and its gap, kept free in case the rows do not all fit. */
  const MORE_LINE = 36;
  /** What the text under the question keeps in sight, three of its lines, before the choices give way too. */
  const BODY_KEEPS = 80;
  let body = $state<HTMLDivElement>();
  function roomOf(node: HTMLElement): number {
    const cap = parseFloat(getComputedStyle(node).maxHeight);
    const card = node.closest<HTMLElement>('[data-testid=thread-decision]');
    const total = card ? parseFloat(getComputedStyle(card).maxHeight) : NaN;
    if (!card || !Number.isFinite(total)) return cap;
    // scrollHeight counts the card whole while its arrival still squeezes it.
    // The text under the question scrolls first, so only what it keeps counts, even once the card squeezed it to less.
    const gives = body ? body.clientHeight - Math.min(body.scrollHeight, BODY_KEEPS) : 0;
    const around = card.scrollHeight - node.clientHeight - gives + MORE_LINE;
    const room = Math.max(96, total - around);
    return Number.isFinite(cap) ? Math.min(cap, room) : room;
  }
  function fit(): void {
    if (!list || !docked) return;
    list.style.maxHeight = '';
    const room = roomOf(list);
    const rows = ends();
    if (!Number.isFinite(room) || (rows.at(-1) ?? 0) <= room + 1) { below = 0; return; }
    const whole = rows.filter((end) => end <= room + 1);
    list.style.maxHeight = `${Math.ceil(whole.at(-1) ?? rows[0] ?? 0)}px`;
    measure();
  }
  /** The rows under the list's edge, counted from where it is scrolled. */
  function measure(): void {
    if (!list || !list.style.maxHeight) { below = 0; above = 0; return; }
    const edge = list.scrollTop + list.clientHeight + 1;
    below = ends().filter((end) => end > edge).length;
    above = hidden().length;
  }
  function hidden(): Element[] {
    const top = list!.getBoundingClientRect().top - 1;
    return Array.from(list!.children).filter((row) => row.getBoundingClientRect().top < top);
  }
  $effect(() => {
    void options.length;
    void told.body;
    if (!list || !docked || typeof ResizeObserver !== 'function') return;
    // A new width rewraps the rows; a new window height changes the cap (`svelte:window` below).
    let width = list.clientWidth;
    const watch = new ResizeObserver(() => {
      if (!list || list.clientWidth === width) return;
      width = list.clientWidth; fit();
    });
    watch.observe(list);
    fit();
    return () => watch.disconnect();
  });
  function more(): void {
    const next = Array.from(list?.children ?? []).find((option) => option.getBoundingClientRect().bottom > list!.getBoundingClientRect().bottom + 1);
    next?.scrollIntoView({ block: 'nearest', behavior: glides() ? 'smooth' : 'auto' });
  }
  function earlier(): void {
    hidden().at(-1)?.scrollIntoView({ block: 'nearest', behavior: glides() ? 'smooth' : 'auto' });
  }

  function toggle(id: string): void {
    if (multiple) {
      picked = picked.includes(id) ? picked.filter((one) => one !== id) : [...picked, id];
      return;
    }
    picked = picked[0] === id ? [] : [id];
  }

  /** Answer always answers to a press: with nothing picked it sends nothing and points at the choices, or hands a written answer to the composer. */
  async function send(): Promise<void> {
    if (!pending || sent) return;
    if (!ready) {
      if (options.length === 0) { if (responseField) responseField.focus(); else onwrite?.(); return; }
      list?.querySelector<HTMLButtonElement>('button')?.focus();
      return;
    }
    sending = 'answer';
    if ((await submit(picked)) === false) sending = null;
  }

  /** The composer's 1 to 9 still pick once the focus moved onto the choices. */
  function numbered(event: KeyboardEvent): void {
    const digit = choiceDigit(event);
    if (digit === null || Number(digit) > options.length || event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    toggle(options[Number(digit) - 1]!.id);
  }

  async function pass(): Promise<void> {
    if (!pending || sent || !skip) return;
    sending = 'skip';
    if ((await skip()) === false) sending = null;
  }
  /** What the folded card says (`lib/answer-receipt.ts`). */
  function summary(given: QuestionAnswer): string {
    return answerSummary(options, given.optionIds, given.text ?? '', given.attachments?.length ?? 0);
  }

  function fileNames(given: QuestionAnswer): string {
    return (given.attachments ?? []).map((file) => file.name ?? strings.composer.attachUnnamed).join(', ');
  }
</script>

<svelte:window onresize={fit} />
<div
  class="question"
  class:resolved={answer !== null || (!docked && (!async || !pending))}
  class:async
  class:docked
  data-testid="question-card"
  data-async={async ? 'true' : undefined}
  data-state={answer !== null ? 'answered' : pending ? 'pending' : 'cancelled'}
  role="group"
>
  {#if answer !== null}
    <button type="button" class="ghost answered-row" data-testid="question-toggle" aria-expanded={open} onclick={() => (open = !open)}>
      <span class="glyph"><MessageCircleQuestionMark size={15} strokeWidth={1.75} /></span>
      <!-- One sentence from one template: the answer sits inline in it, so no flex gap doubles the space. -->
      <span class="given ui-label" data-testid="question-verdict" title={fill(answered, { answer: summary(answer) })}><span class="verdict">{verdict[0]}</span><span data-testid="question-answer">{summary(answer)}</span><span class="verdict">{verdict[1] ?? ''}</span></span>
      {#if answer.attachments?.length}
        <span class="given-files" data-testid="question-answer-files" title={fileNames(answer)}><Paperclip size={12} strokeWidth={2} />{answer.attachments.length}</span>
      {/if}
      <span class="fold-caret" class:open aria-hidden="true"><ChevronRight size={12} /></span>
    </button>
    <div class="disclosure-fold" class:open inert={!open}>
      <div>
        {#if built}
          <div class="answer-detail">
            <p class="prompt" data-testid="question-text"><CodeText text={told.head} /></p>
            {#if told.body}<div class="body" data-testid="question-body">{@render explains?.(told.body)}</div>{/if}
            <p class="answered">{summary(answer)}</p>
            {#if answer.attachments?.length}
              <p class="muted">{fill(strings.media.answerFiles, { names: fileNames(answer) })}</p>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {:else if !pending && !docked}
    <!-- Skipped, withdrawn by its agent, or dropped with its turn: the receipt, one quiet line, never the card again. -->
    <div class="answered-row cancelled-row">
      <span class="glyph"><MessageCircleQuestionMark size={15} strokeWidth={1.75} /></span>
      <span class="given ui-label" data-testid="question-cancelled" title={text}>{fill(withdrawn ? strings.chat.questionWithdrawn : strings.chat.questionCancelled, { question: told.head })}</span>
    </div>
  {:else if !docked && !async && pending}
    <!-- The agent stopped for it: the question is written once, at the top of the composer; here a plain line and a quiet mark. -->
    <button type="button" class="ghost answered-row waiting-row" data-testid="question-waiting" title={strings.chat.questionDocked} disabled={!onwrite} onclick={() => onwrite?.()}>
      <span class="glyph"><MessageCircleQuestionMark size={15} strokeWidth={1.75} /></span>
      <span class="given ui-label">{strings.chat.questionHeading}</span>
      <span class="waiting-mark" role="img" aria-label={strings.chat.questionDocked}></span>
    </button>
  {:else}
  {#if docked}
    {#if compact && folded}
      <DecisionHead as="button" class="ghost" aria-expanded="false" onclick={ontoggle} data-testid="activity-question-toggle">
        <span class="prompt folded" data-testid="question-text"><CodeText text={told.head} /></span>
        {#snippet end()}
          {#if count > 1}<span class="total">{count}</span>{/if}
          {#if picked.length || written}<Check size={16} aria-hidden="true" />{/if}
          <ChevronUp size={18} />
        {/snippet}
      </DecisionHead>
    {:else}
    <DecisionHead end={head}>
      <span class="prompt" class:folded id="{uid}-question" data-testid="question-text"><CodeText text={told.head} /></span>
    </DecisionHead>
    {/if}
  {:else}
    <div class="head">
      <span class="glyph"><MessageCircleQuestionMark size={15} strokeWidth={1.75} /></span>
      <span class="muted ui-label">{async ? strings.chat.questionAsyncHeading : strings.chat.questionHeading}</span>
    </div>
    <p class="prompt" id="{uid}-question" data-testid="question-text"><CodeText text={told.head} /></p>
  {/if}
  {#if !folded}
  {#if told.body}<div class="body" class:scroll-edges={docked} data-testid="question-body" bind:this={body}>{@render explains?.(told.body)}</div>{/if}
  {#if async && answer === null && pending && !docked}
    <p class="muted description" data-testid="question-async-hint">{strings.chat.questionAsyncHint}</p>
  {/if}

    {#if options.length > 0}
      <div class="options" class:scroll-edges={docked} class:clipped={below > 0} role={multiple ? 'group' : 'radiogroup'} aria-labelledby="{uid}-question" bind:this={list} onscroll={measure} onkeydown={numbered}>
        {#each options as option, index (option.id)}
          <button
            type="button"
            class="option"
            class:picked={picked.includes(option.id)}
            role={multiple ? 'checkbox' : 'radio'}
            aria-checked={picked.includes(option.id)}
            data-testid="question-option"
            data-option={option.id}
            disabled={!pending || sent}
            onmousedown={keepFocus}
            onkeydown={multiple ? undefined : (event) => stepChoice(event)}
            tabindex={multiple || picked.includes(option.id) || (index === 0 && !options.some(other => picked.includes(other.id))) ? 0 : -1}
            onclick={() => toggle(option.id)}
          >
            <!-- Docked, the row leads with its number, the composer's 1 to 9, which turns to a check in the accent once
                 picked. In the timeline, a ring for one choice and a square for several. -->
            <span class="box" class:round={!multiple && !docked} class:key={docked} aria-hidden="true">
              {#if picked.includes(option.id) && (multiple || docked)}
                <Check size={docked ? 13 : 10} strokeWidth={3} />
              {:else if docked}
                <span class="ui-label">{index + 1}</span>
              {/if}
            </span>
            <span class="labels">
              <span class="label"><CodeText text={option.label} /></span>
              {#if option.description}
                <span class="muted description"><CodeText text={option.description} /></span>
              {/if}
            </span>
          </button>
        {/each}
      </div>
      {#if below > 0}
        <button type="button" class="ghost more" data-testid="question-more" onmousedown={keepFocus} onclick={more}><span class="ui-label">{below === 1 ? strings.chat.questionMoreOne : fill(strings.chat.questionMore, { count: String(below) })}</span><ChevronDown size={14} strokeWidth={2} aria-hidden="true" /></button>
      {:else if above > 0}
        <button type="button" class="ghost more" data-testid="question-earlier" onmousedown={keepFocus} onclick={earlier}><span class="ui-label">{above === 1 ? strings.chat.questionEarlierOne : fill(strings.chat.questionEarlier, { count: String(above) })}</span><ChevronUp size={14} strokeWidth={2} aria-hidden="true" /></button>
      {/if}
    {/if}
    {#if compact && allowText && !replying}
      <div class="writing">
      <input bind:this={responseField} class="written" data-testid="question-input" aria-label={strings.chat.questionWrite} placeholder={strings.chat.questionWrite} value={written} oninput={event => written = event.currentTarget.value} disabled={sent} />
      {#if onwrite && !written}
        <button type="button" class="ghost icon" aria-label={strings.composer.attach} onclick={(event) => {
          const picker = event.currentTarget.closest('.composer')?.querySelector<HTMLInputElement>('[data-testid=composer-file]');
          onwrite?.();
          picker?.click();
        }} disabled={sent}><Paperclip size={17} /></button>
      {/if}
      </div>
    {/if}
    <!-- The decision's pair closes the card: Skip question, then the card's own Answer when the composer's Send is not the commit. -->
    {#if pending && (skip || answers || page || (allowText && !replying && onwrite))}
      <DecisionActions>
        {#if page && onopen}
          <!-- The page the agent asks the user to act on is the card's way in: a button that reads as one, never a bare label. -->
          <button type="button" class="secondary" data-testid="question-open" title={page} onmousedown={keepFocus} onclick={onopen}><Globe size={14} strokeWidth={2} aria-hidden="true" /><span class="ui-label">{strings.chat.questionOpenPage}</span></button>
        {/if}
        {#if allowText && !replying && onwrite && !written && !compact}
          <button type="button" class="ghost" data-testid="question-write" disabled={sent} onclick={onwrite}><span class="ui-label">{strings.chat.questionWrite}</span></button>
        {/if}
        {#if skip}
          <button type="button" class="secondary" data-testid="question-skip" disabled={sent} onmousedown={keepFocus} onclick={pass}><span class="ui-label">{strings.chat.questionSkip}</span></button>
        {/if}
        {#if answers}
          <button type="button" class={waiting ? 'secondary waiting' : 'primary'} data-testid="question-submit" disabled={sent} aria-disabled={waiting ? 'true' : undefined} title={waiting ? (options.length ? strings.chat.questionPickFirst : strings.chat.questionWrite) : next ? strings.chat.questionAnswerNextHint : undefined} onmousedown={keepFocus} onclick={send}><span class="ui-label">{sending === 'answer' ? strings.chat.questionPending : strings.chat.questionAnswer}</span></button>
        {/if}
      </DecisionActions>
    {/if}
  {/if}
  {/if}
</div>

<style>
  .writing { display: flex; align-items: center; gap: 4px; }
  .written { width: 100%; min-width: 0; min-height: var(--touch-target); font-size: max(16px, var(--text-base)); }
  .total { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .docked :global(button.decision-head) { --decision-title: 0px; min-height: var(--touch-target); align-items: center; }
  .question {
    border-radius: var(--radius-lg);
    background: var(--color-surface);
    padding: 8px 12px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  /* Nobody waits on it: a dashed edge instead of the live one that says the agent is stopped. */
  /* At the top of the composer card, on its surface (`ThreadDecision`). */
  .question.docked {
    border: none;
    border-radius: 0;
    background: transparent;
    box-shadow: none;
    /* The card's inset on the sides, so the question starts where the field's text does. */
    padding: 10px var(--dock-inset, 10px);
    --card-gap: 8px;
    gap: var(--card-gap);
  }
  /* The choices take the room the composer's cap leaves them (`fit`), in
     whole rows, and the rest scroll in place. The edge fades and a line counts the rest. */
  .question.docked > :global(*) { flex: none; }
  /* Pressed under its room, the choices alone give way and scroll: the
     question over them and the pair under them stay whole. */
  .question.docked { min-height: 0; }
  .question.docked > .options { flex: 0 1 auto; min-height: calc(var(--touch-target) + 4px); overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; }
  /* A question of many lines gives way after the choices: it scrolls under its first line. */
  .question.docked > :global(.decision-head) { flex: 0 1 auto; min-height: var(--dock-row, var(--control)); overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  /* What explains the question reads as an answer does, in the question's own column, 6 px under it and 12 px over the
     choices. Of a long one, it is what scrolls: the question, the choices and the pair under them stay in view. */
  .question.docked > .body { flex: 0 1000 auto; min-height: 0; margin: calc(2px - var(--card-gap)) 0 calc(12px - var(--card-gap)) calc(var(--dock-icon, 6px) + 8px); overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
  /* A list that runs past its edge fades it, whether the budget or a tighter cap cut it (app.css `.scroll-edges`). */
  .docked :is(.options, .body) { --scroll-edge-ground: var(--decision-fill, var(--color-composer-surface)); }
  .docked .options.scroll-edges::before { margin-bottom: calc(-1 * var(--scroll-edge) - 2px); }
  .docked .options.scroll-edges::after { margin-top: calc(-1 * var(--scroll-edge) - 2px); }

  /* The question's own column beside the compact controls; folded, it holds one line. */
  .docked .prompt { display: block; min-width: 0; padding-block: calc((var(--dock-row, var(--control)) - 20px) / 2); font-weight: inherit; }
  .docked .prompt.folded { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .question.docked { padding: 8px var(--dock-inset, 8px); --card-gap: 4px; }
  }
  /* An action, not a caption: the words in ink, underlined like a link, the chevron saying the list goes on below. */
  .more { align-self: flex-start; gap: 4px; height: 28px; padding: 0 8px; color: var(--color-foreground); font-size: var(--text-sm); font-weight: 550; }
  .more .ui-label { text-decoration: underline; text-decoration-color: color-mix(in oklab, currentColor 45%, transparent); text-decoration-thickness: 1px; text-underline-offset: 3px; }
  .more:hover .ui-label { text-decoration-color: currentColor; }
  /* Answer before a pick: the family's outline in the muted ink, which reads at 4.5:1 and more on the card (lib/contrast.test.ts). */
  .waiting { color: var(--color-muted-foreground); }

  /* The choices are lines of the decision, not boxes in it: no fill and no
     edge at rest, a fill under the pointer. Each leads with its number in a
     keycap, the composer's 1 to 9. A row keeps its two lines when the list is
     shorter than its rows: the list scrolls, no row squeezes. */
  .docked .options { gap: 2px; }
  .docked .options > .option { flex-shrink: 0; }
  .docked .option { align-items: center; gap: 10px; padding: 6px 8px; border: 1px solid transparent; border-radius: var(--radius-md); background: transparent; box-shadow: none; }
  @media (hover: hover) {
    .docked .option:hover:not(:disabled) { transform: none; background: var(--color-hover); border-color: transparent; }
    .docked .option:hover:not(:disabled) .key { border-color: var(--color-accent); color: var(--color-accent-text); }
  }
  .docked .option:focus-visible { background: var(--color-hover); outline: 2px solid var(--color-accent); outline-offset: -1px; }
  /* The keycap: the number in the subtle ink on a raised square; picked, the accent fills it and its number
     turns to a check, and the row takes the accent's tint. */
  .docked .key { width: 22px; height: 22px; margin: 0; border: 1px solid var(--color-edge); border-radius: var(--radius-sm); background: var(--color-surface-2); color: var(--color-subtle); font-size: var(--text-xs); font-weight: 600; font-variant-numeric: tabular-nums; transition: background var(--dur-2) var(--ease-out-quint), border-color var(--dur-2) var(--ease-out-quint), color var(--dur-2) var(--ease-out-quint); }
  .docked .option.picked, .docked .option.picked:is(:hover, :focus-visible):not(:disabled) { background: var(--color-accent-soft); border-color: color-mix(in oklch, var(--color-accent) 55%, transparent); }
  .docked .option.picked .key, .docked .option.picked:hover .key { border-color: var(--color-accent); background: var(--color-accent); color: var(--color-accent-ink); }
  .docked .labels { flex: 1 1 auto; }
  .docked .label { font-weight: 550; }

  .waiting-row:disabled { opacity: 1; cursor: default; }
  /* Waiting on the owner: a small live dot, where to answer is in its tooltip. */
  .waiting-mark { flex: none; width: 6px; height: 6px; border-radius: var(--radius-full); background: var(--color-live); }

  /* Resolved questions use the same inset and touch target as tool disclosures. */
  .question.resolved {
    border: none;
    background: transparent;
    box-shadow: none;
    padding: 0;
    gap: 0;
    color: var(--color-muted-foreground);
    min-width: 0;
  }

  .question.resolved .prompt {
    font-weight: 500;
    font-size: var(--text-sm);
  }

  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .glyph {
    display: inline-flex;
    color: var(--color-live);
  }

  .resolved .glyph {
    color: var(--color-subtle);
  }

  .verdict {
    color: var(--color-muted-foreground);
  }

  .prompt {
    margin: 0;
    font-weight: 500;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .given {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--color-foreground);
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .answered-row { display: flex; align-items: center; justify-content: flex-start; gap: var(--activity-gap); width: 100%; height: auto; min-height: var(--control); padding: var(--activity-padding); border-radius: var(--radius-sm); font-weight: 400; text-align: left; }
  .answered-row:hover:not(:disabled) { background: var(--color-surface-2); }
  .answered-row:active:not(:disabled) { transform: none; }
  .cancelled-row .given { color: var(--color-muted-foreground); }
  .answered-row .glyph { flex: none; width: var(--activity-glyph); justify-content: center; }
  .answer-detail { margin: 4px 0 8px calc(var(--activity-padding) + var(--activity-glyph) / 2); padding: 4px var(--activity-padding) 4px calc(var(--activity-glyph) / 2 + var(--activity-gap)); border-left: 1px solid var(--color-border); font-size: var(--text-sm); }
  .answer-detail > p { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
  .answer-detail > :is(.answered, .answered ~ p) { margin-top: 8px; color: var(--color-foreground); }
  /* In a receipt it keeps the receipt's size. */
  .answer-detail > .body { --text-reading: var(--text-sm); --leading-reading: 1.5; margin-top: 6px; color: var(--color-foreground); }

  .options {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  /* The global button is one centred 28 px line; a row here is two lines tall. */
  .option {
    display: flex;
    align-items: flex-start;
    justify-content: flex-start;
    gap: 8px;
    width: 100%;
    height: auto;
    white-space: normal;
    text-align: left;
    padding: 6px 8px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    color: inherit;
    font: inherit;
    cursor: pointer;
    transition:
      background var(--dur-2) var(--ease-out-quint),
      border-color var(--dur-2) var(--ease-out-quint),
      transform var(--dur-1) var(--ease-out-quint);
  }

  /* The option lifts a pixel under the pointer and fills under the keyboard;
     neither one commits the pick, which is what the click is for. */
  .option:hover:not(:disabled) {
    border-color: var(--color-edge);
    transform: translateY(-1px);
  }

  .option:focus-visible {
    border-color: var(--color-edge);
    background: var(--color-surface-2);
  }

  .option:active:not(:disabled) {
    transform: none;
    background: var(--color-surface-3);
  }

  .option.picked {
    border-color: var(--color-live);
  }

  .option:disabled {
    cursor: default;
  }

  .box {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 12px;
    height: 12px;
    margin-top: 3px;
    flex: none;
    border: 1px solid var(--color-edge);
    border-radius: calc(var(--radius-sm) / 3);
    color: var(--color-accent-ink);
  }

  .box.round {
    border-radius: 50%;
  }

  .option.picked .box {
    border-color: var(--color-live);
    background: var(--color-live);
  }

  .labels {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    min-width: 0;
  }

  .description {
    font-size: var(--text-sm);
  }

  .given-files { display: inline-flex; align-items: center; gap: 2px; flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .options, .docked .options { gap: 6px; }
    :global(html[data-keyboard='open']) .docked .option { padding-block: 4px; }
    :global(html[data-keyboard='open']) .docked .labels { flex-direction: row; align-items: baseline; flex-wrap: wrap; gap: 2px 8px; }
    .option, .docked .option { min-height: 48px; padding: 10px 12px; gap: 12px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); }
    .option.picked { border-color: var(--color-live); }
    .docked .option.picked, .docked .option.picked:is(:hover, :focus-visible):not(:disabled) { background: var(--color-accent-soft); border-color: color-mix(in oklch, var(--color-accent) 55%, transparent); }
    .docked .label, .option .label { font-size: var(--text-reading); }
    /* Phones have no 1–9 keyboard shortcuts: draw a touch radio/check indicator instead of a keycap number. */
    .docked .key { width: 20px; height: 20px; border-width: 1.5px; }
    .docked .option[role='radio'] .key { border-radius: 50%; }
    .docked .key > .ui-label { display: none; }
    .more { min-height: var(--touch-target); padding: 0 10px; font-size: var(--text-base); }
  }
</style>
