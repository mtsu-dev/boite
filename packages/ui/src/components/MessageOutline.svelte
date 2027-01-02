<script lang="ts">
  import { ChevronUp } from '@lucide/svelte';
  import type { Message } from '@boite/contracts';
  import { untrack } from 'svelte';
  import { fill, strings } from '../lib/strings';
  import { focusComposer } from '../lib/focus';
  import { messagePreview, promptCommand } from '../lib/message-display';
  import { MARK_STEP, markCount, markOf, promptAt } from '../lib/message-outline';
  import { OutlinePrompts } from '../lib/outline-prompts.svelte';

  let { messages, active, jump, hasOlder, loading, loadOlder }: {
    messages: Message[]; active: string | null; jump: (id: string) => void;
    hasOlder: boolean; loading: boolean; loadOlder: () => void;
  } = $props();
  const promptHistory = new OutlinePrompts(() => messages);
  const prompts = $derived(promptHistory.current);
  const promptIndexes = $derived(new Map(prompts.map((message, index) => [message.id, index])));
  /** The prompt being read; the first one above them all. */
  const reading = $derived((active === null ? undefined : promptIndexes.get(active)) ?? 0);
  let rail = $state<HTMLElement>();
  let strip = $state<HTMLElement>();
  let height = $state(0);
  // The marks never move: the pointer or the keyboard aims at a prompt, its mark lengthens and the preview says it.
  const marks = $derived(markCount(prompts.length, height));
  /** Whether the page is too low for them. */
  const cramped = $derived(height < MARK_STEP * Math.min(4, prompts.length - 1));
  // Kept by name: an earlier page that lands gives every prompt another number.
  let aim = $state<string | null>(null);
  const aimed = $derived(aim === null ? null : promptIndexes.get(aim) ?? null);
  /** How long the marks beside the aimed one are, by distance. */
  const WAVE = [1, 0.5, 0.06];
  const near = (mark: number) => aimed === null ? 0 : WAVE[Math.abs(mark - markOf(aimed, prompts.length, marks))] ?? 0;
  /** Where the rail is on screen, read as something aims at it: the preview is placed from there. */
  let frame = $state({ top: 0, height: 0, right: 0 });
  /** True while a button or a finger pressed on the rail is down. The release goes to the prompt under it. */
  let held = false;
  /** Where the pointer rests on the rail, from the top of the window. */
  let rests: number | null = null;
  const said = (index: number) => messagePreview(prompts[index]!) || strings.chat.imagePart;
  const preview = $derived.by(() => {
    if (aimed === null) return null;
    const text = said(aimed);
    // The first line of the bubble sits level with the prompt's place on the rail.
    const middle = frame.top + frame.height * (prompts.length > 1 ? aimed / (prompts.length - 1) : 0);
    return { text, command: promptCommand(text), number: aimed + 1, top: Math.max(12, Math.min(window.innerHeight - 130, middle - 21)), left: frame.right + 8 };
  });
  function measure(): DOMRect | undefined {
    const place = rail?.getBoundingClientRect();
    if (place) frame = { top: place.top, height: place.height, right: place.right };
    return place;
  }
  /** The marks moved under a pointer that rests there. A held one keeps what it says. */
  function moved() {
    if (aim === null) return;
    const place = measure();
    if (place && rests !== null && !held) aim = under(rests, place);
  }
  $effect(() => { void height; void prompts; untrack(moved); });
  // They stand in the middle of the page: when it changes its size they move, and may keep their own.
  $effect(() => {
    const page = rail?.offsetParent;
    if (!page) return;
    const observer = new ResizeObserver(moved);
    observer.observe(page);
    return () => observer.disconnect();
  });
  // Nothing aims at marks that are no longer drawn.
  $effect(() => { if (!strip) untrack(leave); });
  function under(y: number, place: DOMRect) {
    return prompts[promptAt(y - place.top, place.height, prompts.length)]?.id ?? null;
  }
  function over(event: PointerEvent & { currentTarget: HTMLElement }) {
    const place = event.currentTarget.getBoundingClientRect();
    return event.clientX >= place.left && event.clientX <= place.right && event.clientY >= place.top && event.clientY <= place.bottom;
  }
  /** The pointer aims at nothing any more. The keyboard keeps its place. */
  function lets() {
    rests = null;
    if (!strip || document.activeElement !== strip) aim = null;
  }
  /** Aims at the prompt under the pointer; at none once a held one left the rail. */
  function point(event: PointerEvent & { currentTarget: HTMLElement }) {
    const place = measure();
    if (!place || !over(event)) return lets();
    rests = event.clientY;
    aim = under(rests, place);
  }
  function onpointerdown(event: PointerEvent & { currentTarget: HTMLElement }) {
    if (event.button !== 0) return;
    held = true;
    event.currentTarget.setPointerCapture(event.pointerId);
    point(event);
  }
  function onpointermove(event: PointerEvent & { currentTarget: HTMLElement }) {
    // A selection dragged across the rail is not aiming at it.
    if (held || event.buttons === 0) point(event);
  }
  function onpointerup(event: PointerEvent & { currentTarget: HTMLElement }) {
    if (!held) return;
    held = false;
    // To the prompt the preview says, even when an earlier page moved the marks under a still finger.
    if (!over(event)) lets();
    else if (aimed !== null) go(aimed);
  }
  /** Goes there, and lets go of the keyboard: what was said of that prompt would stay over the page. */
  function go(prompt: number) {
    jump(prompts[prompt]!.id);
    strip?.blur();
  }
  function leave() {
    held = false;
    lets();
  }
  function onkeydown(event: KeyboardEvent) {
    // With one of those the arrows go to another conversation.
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const from = aimed ?? reading, last = prompts.length - 1;
    const to = { ArrowUp: from - 1, ArrowDown: from + 1, Home: 0, End: last }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      rests = null;
      aim = prompts[Math.max(0, Math.min(last, to))]?.id ?? null;
    } else if (event.key === 'Escape') {
      event.preventDefault(); event.stopPropagation(); aim = null;
      // Blurred onto the page, the next Escape would stop the running turn.
      if (!focusComposer()) (event.target as HTMLElement).blur();
    }
  }
</script>

{#if prompts.length > 1 || hasOlder}
  <nav class="outline" bind:this={rail} bind:clientHeight={height} style:height={`min(${Math.max(0, prompts.length - 1) * MARK_STEP}px, calc(100% - 120px))`}
    aria-label={strings.chat.outline} data-testid="message-outline" data-message-count={prompts.length} data-active-message={active}>
    {#if hasOlder}
      <button class="older" disabled={loading} onclick={loadOlder} aria-label={strings.chat.earlierMessages} title={strings.chat.earlierMessages} data-testid="outline-earlier"><ChevronUp size={14} /></button>
    {/if}
    {#if prompts.length > 1 && !cramped}
      {#each { length: marks } as _, mark}
        <i class="mark" class:active={markOf(reading, prompts.length, marks) === mark} class:hot={near(mark) === 1} style:top={`${marks > 1 ? 100 * mark / (marks - 1) : 0}%`} style:--near={near(mark)} aria-hidden="true" data-testid="message-marker"></i>
      {/each}
      <!-- A press that moves is no click everywhere: the pointer's own release goes there, and a click is the keyboard's. -->
      <button class="strip" bind:this={strip} aria-label={fill(strings.chat.goToMessage, { number: String((aimed ?? reading) + 1), text: said(aimed ?? reading) })} aria-describedby={preview ? 'message-preview' : undefined}
        {onpointerdown} {onpointermove} {onpointerup} onpointercancel={leave} onpointerleave={leave} onmousedown={event => event.preventDefault()}
        onfocus={() => { measure(); aim ??= prompts[reading]?.id ?? null; }} onblur={() => { if (rests === null) aim = null; }} {onkeydown} onclick={event => { if (event.detail === 0) go(aimed ?? reading); }}
        data-testid="outline-strip"></button>
    {/if}
  </nav>
  {#if preview}
    <!-- Drawn as the prompt's own bubble, so the rail reads as the list of what was sent. -->
    <div class="preview" id="message-preview" role="tooltip" data-testid="message-preview" style:top={`${preview.top}px`} style:left={`${preview.left}px`}>
      <span class="number">{String(preview.number).padStart(2, '0')}</span>
      <p>{#if preview.command}<span class="command">{preview.command}</span>{preview.text.slice(preview.command.length)}{:else}{preview.text}{/if}</p>
    </div>
  {/if}
{/if}

<style>
  .outline { position: absolute; z-index: 5; left: 4px; top: 50%; transform: translateY(-50%); width: 28px; }
  button { position: absolute; left: 0; width: 100%; padding: 0; border: 0; border-radius: var(--radius-sm); background: transparent; color: var(--color-muted-foreground); }
  button:active { transform: none; }
  .older { display: flex; align-items: center; justify-content: center; bottom: calc(100% + 8px); height: 20px; min-height: 20px; }
  .older:hover:not(:disabled), .older:focus-visible { background: var(--color-hover); color: var(--color-foreground); }
  /* A finger moves along the marks, and does not scroll the page under them. */
  .strip { top: -6px; height: calc(100% + 12px); min-height: 0; touch-action: none; }
  .strip:hover:not(:disabled) { background: transparent; }
  .strip:focus-visible { outline: none; }
  /* A mark is its full 22 px scaled down: the active prompt changes on every few
     lines of a scroll, and a width easing there laid the page out again on each
     frame. A transform eases on the compositor. */
  .mark { position: absolute; left: 6px; width: 22px; height: 2px; margin-top: -1px; border-radius: 1px; background: currentColor; color: var(--color-muted-foreground); opacity: calc(0.45 + 0.55 * var(--near, 0)); transform-origin: left center; transform: scaleX(calc((10 + 12 * var(--near, 0)) / 22)); transition: transform var(--dur-2) var(--ease-out-quint), opacity var(--dur-2), box-shadow var(--dur-2); }
  .mark.hot { color: var(--color-foreground); }
  .mark.active { color: var(--color-accent); transform: scaleX(calc((16 + 6 * var(--near, 0)) / 22)); opacity: 1; box-shadow: 0 0 8px oklch(from var(--color-accent) l c h / 0.55); }
  .outline:has(.strip:focus-visible) .hot { outline: var(--focus-ring); outline-offset: 3px; }
  /* The user bubble of the timeline, laid on the page colour so the tint matches, its short corner toward the mark. */
  .preview { position: fixed; z-index: 30; display: flex; align-items: baseline; gap: 10px; width: max-content; max-width: min(360px, calc(100vw - 70px)); padding: 10px 14px; border: 1px solid oklch(from var(--color-accent) l c h / 0.35); border-radius: var(--radius-lg); border-top-left-radius: var(--radius-sm); background: linear-gradient(var(--color-accent-soft), var(--color-accent-soft)), var(--color-background); box-shadow: var(--shadow-e2), 0 0 28px -10px oklch(from var(--color-accent) l c h / 0.60); pointer-events: none; transform-origin: 0 21px; animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead); transition: top var(--dur-2) var(--ease-out-quint); }
  .number { flex: none; color: var(--color-accent-text); font-family: var(--font-mono); font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .command { color: var(--color-accent-text); font-weight: 600; }
  p { margin: 0; line-height: 1.5; color: var(--color-foreground); overflow-wrap: anywhere; white-space: pre-wrap; display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; }
  /* A finger's width, flush with the screen edge; the timeline keeps its text clear of it. */
  @media (pointer: coarse) {
    .outline { left: 0; width: var(--touch-target); min-height: var(--touch-target); }
    .older { height: var(--touch-target); min-height: var(--touch-target); }
  }
</style>
