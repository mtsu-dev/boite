<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { ChevronDown, ChevronUp, X } from '@lucide/svelte';
  import type { Message } from '@boite/contracts';
  import { clearFind, findExcerpts, findHits, findRanges, paintFind, unfold, type FindHit } from '../lib/find';
  import { WholeFind } from '../lib/find-whole.svelte';
  import type { Store } from '../lib/store.svelte';
  import { dayLabel } from '../lib/day-breaks';
  import { dayClock, fullTime } from '../lib/format';
  import { menuRows, moveMenuFocus } from '../lib/menu';
  import { sentByScript } from '../lib/message-display';
  import { focusComposer, focusWithin } from '../lib/focus';
  import { fill, strings } from '../lib/strings';

  /**
   * Ctrl+F over the open thread. The count comes from the messages, so a match
   * the window has not drawn yet is counted, and so is one in a message it does
   * not hold (`WholeFind`); the arrows jump to its message and the page paints
   * what is drawn. Enter goes down, Shift+Enter up, Escape
   * closes and hands the keyboard back to the composer's side of the page.
   * The count opens every match as a list, by day, each with its time, who
   * wrote it and its words around it: a pick goes straight to that one.
   * Closed without a pick, the bar puts the reader back where they were
   * reading when it opened (`reading`).
   */
  let {
    messages,
    store,
    threadId = '',
    viewport,
    request,
    jump,
    rowOf,
    found,
    reading,
    onclose
  }: {
    messages: Message[];
    /** Where the rest of a conversation held in part is searched. */
    store?: Store;
    threadId?: string;
    viewport: HTMLElement | undefined;
    /** Bumped by each Ctrl+F: a second one while open selects the query again. */
    request: number;
    jump: (messageId: string, part: number, offset: number) => void;
    /** The row of the timeline that draws a part of a message at `offset` of its text. `folded`: no row does until the jump opens what hides it. */
    rowOf: (messageId: string, part: number, offset: number) => { id: string; folded?: boolean };
    /** The match is drawn and the bar brings it into view: the list stops holding the top of the row it jumped to, which can be screens above the match. */
    found?: () => void;
    /** Called once as the bar opens: reads where the reader is and returns what puts them back there, once the page being read for a match has landed. */
    reading?: () => (read?: Promise<void>) => void;
    onclose: () => void;
  } = $props();

  /** Where the reader was when the bar opened; dropped once they pick a match from the list, the passage they chose. */
  let back: ((read?: Promise<void>) => void) | null = untrack(() => reading?.() ?? null);
  /** The list of every match, opened from the count. */
  let listOpen = $state(false);
  let list = $state<HTMLElement>();
  /** Enough rows to find one by its day or its words; past that, a narrower query does better. */
  const LIST_CAP = 200;
  const byId = $derived(new Map(messages.map((message) => [message.id, message])));
  /** Each match with its message, under the day it opens, oldest first: the order the thread reads. */
  const entries = $derived.by(() => {
    if (!listOpen) return [];
    let day = '';
    const quotes = new Map<Message, ReturnType<typeof findExcerpts>>();
    return hits.slice(0, LIST_CAP).flatMap((hit, at) => {
      const message = byId.get(hit.messageId) ?? whole.message(hit.messageId);
      if (!message) return [];
      const label = dayLabel(message.createdAt);
      const opens = label !== day;
      day = label;
      let quote = quotes.get(message);
      if (!quote) quotes.set(message, quote = findExcerpts(message, query));
      return [{ hit, at, message, words: quote(hit), day: opens ? label : null }];
    });
  });

  function author(message: Message): string {
    return sentByScript(message) ? strings.chat.findScript : strings.chat.findAuthor[message.role];
  }

  /** The reader chose this match: the bar goes there, and closing keeps them on it. */
  function pick(at: number) {
    chosen = hits[at] ?? null;
    back = null;
    listOpen = false;
    input?.focus();
  }

  /** Escape or the cross: the search is given up, the reader goes back where they were. */
  function cancel() {
    const restore = back, { reading: read } = whole;
    onclose();
    restore?.(read);
  }

  async function openList() {
    if (hits.length === 0) return;
    listOpen = !listOpen;
    if (!listOpen) return;
    await tick();
    const current = list?.querySelector<HTMLElement>('[aria-current="true"]');
    current?.scrollIntoView?.({ block: 'nearest' });
  }

  async function intoList() {
    if (!listOpen) await openList();
    await tick();
    (list?.querySelector<HTMLElement>('[aria-current="true"]') ?? menuRows(list)[0])?.focus();
  }

  function onlistkey(event: KeyboardEvent) {
    if (['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) {
      event.preventDefault();
      moveMenuFocus(event, menuRows(list));
    }
  }

  let input = $state<HTMLInputElement>();
  let query = $state('');
  const whole = new WholeFind(() => store, () => threadId, () => messages);
  let held = $derived(findHits(messages, query));
  let hits = $derived(whole.with(held));
  /** The match the reader is on, by its place in its message: those found before it move its number, not the reader. */
  let chosen = $state.raw<FindHit | null>(null);
  const index = $derived.by(() => {
    const at = chosen ? hits.findIndex((hit) => hit.messageId === chosen!.messageId && hit.nth === chosen!.nth) : -1;
    // A new query starts from the newest match on hand: what was just read is usually what is wanted.
    return at >= 0 ? at : Math.max(0, held.length ? hits.indexOf(held.at(-1)!) : hits.length - 1);
  });
  let current = $derived(hits[index] ?? null);

  let bar = $state<HTMLElement>();

  // Closed from inside, the keys go back to what held them: left on the page, the next Escape would stop a running turn.
  $effect(() => {
    const from = document.activeElement;
    const root = untrack(() => bar);
    return () => {
      if (!focusWithin(root) && document.activeElement !== document.body) return;
      if (from instanceof HTMLElement && from !== document.body && from.isConnected) from.focus({ preventScroll: true });
      else focusComposer();
    };
  });

  $effect(() => {
    void request;
    input?.focus();
    input?.select();
  });

  $effect(() => {
    void query;
    chosen = null;
  });
  // Back from an outage, or once the window lets go of a part it held, the rest of the conversation is read again.
  $effect(() => {
    const asked = query;
    void [store?.connection, whole.partial];
    return untrack(() => whole.ask(asked));
  });
  $effect(() => {
    if (!chosen && current) chosen = current;
  });

  $effect(() => {
    const hit = current;
    const q = query;
    void messages.length;
    if (!hit) {
      clearFind();
      return;
    }
    if (whole.message(hit.messageId)) {
      // Read where it stands: its message in the window brings this back.
      void [store?.loadingRange, store?.loadingNewer];
      untrack(() => { clearFind(); whole.reach(hit.messageId); });
      return;
    }
    untrack(() => whole.arrived());
    const row = rowOf(hit.messageId, hit.part, hit.at);
    // A long message is cut in rows, a long answer in slices, and a fold leaves parts out: the match is the nth its own row draws.
    let nth = 0;
    for (let at = hits.indexOf(hit) - 1; !row.folded && hits[at]?.messageId === hit.messageId; at -= 1) {
      const before = rowOf(hit.messageId, hits[at]!.part, hits[at]!.at);
      if (before.folded) continue;
      if (before.id !== row.id) break;
      nth += 1;
    }
    void show(row.folded ? null : row.id, hit.messageId, hit.part, hit.at, nth, q);
  });

  $effect(() => () => clearFind());

  let shown = 0;
  async function show(rowId: string | null, messageId: string, part: number, offset: number, nth: number, q: string) {
    const box = viewport;
    if (!box) return;
    const call = ++shown;
    // The fold it opens moves every row: the new ones bring this back with the row that holds the match.
    if (rowId === null) { paintFind(findRanges(box, q), null); jump(messageId, part, offset); return; }
    let article = box.querySelector<HTMLElement>(`[data-mid="${CSS.escape(rowId)}"]`);
    if (!article) {
      jump(messageId, part, offset);
      await tick();
      await new Promise((resolve) => requestAnimationFrame(resolve));
      article = box.querySelector<HTMLElement>(`[data-mid="${CSS.escape(rowId)}"]`);
    }
    const mine = article ? findRanges(article, q) : [];
    const target = mine[Math.min(nth, mine.length - 1)] ?? null;
    paintFind(findRanges(box, q), target);
    if (!target) return;
    // A match in a closed note opens it; its rows then grow like any fold below.
    if (unfold(target)) await tick();
    if (call !== shown) return;
    found?.();
    const reveal = () => {
      const rect = target.getBoundingClientRect();
      const view = box.getBoundingClientRect();
      if (rect.top < view.top + 40 || rect.bottom > view.bottom - 40) box.scrollTop += rect.top - view.top - view.height / 2;
    };
    reveal();
    // A fold the jump opened (failed attempts, a folded history) is still growing, so the list could not scroll that far yet.
    const growing = (box.getAnimations?.({ subtree: true }) ?? []).filter((animation) => typeof CSSTransition !== 'undefined' && animation instanceof CSSTransition);
    if (growing.length === 0) return;
    await Promise.all(growing.map((animation) => animation.finished.catch(() => undefined)));
    if (call === shown) reveal();
  }

  function step(by: number) {
    if (hits.length === 0) return;
    const next = hits[(index + by + hits.length) % hits.length]!;
    if (next === current) whole.again(next.messageId);
    chosen = next;
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault();
      step(event.shiftKey ? -1 : 1);
    } else if (event.key === 'ArrowDown' && hits.length > 0) {
      // Down from the field goes into the list of matches, opening it.
      event.preventDefault();
      void intoList();
    }
  }

  function escape(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    if (listOpen) {
      listOpen = false;
      input?.focus();
    } else cancel();
  }

  // A new query closes a list drawn for the last one only when nothing matches any more.
  $effect(() => {
    if (hits.length === 0) untrack(() => { listOpen = false; });
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape belongs to the whole search bar) -->
<div class="find" role="search" bind:this={bar} data-testid="find-bar" onkeydown={escape}>
  <div class="bar">
    <input
      bind:this={input}
      bind:value={query}
      {onkeydown}
      placeholder={strings.chat.findPlaceholder}
      aria-label={strings.palette.find}
      spellcheck="false"
      data-testid="find-input"
    />
    <!-- The count is the list's door: every match, by day, to go straight to one. -->
    <button type="button" class="ghost small count" data-testid="find-count" aria-live="polite" aria-expanded={hits.length > 0 ? listOpen : undefined} aria-controls={listOpen ? 'find-results' : undefined}
      title={hits.length > 0 ? (listOpen ? strings.chat.findListHide : strings.chat.findListShow) : undefined} disabled={hits.length === 0} onclick={() => void openList()}>
      {#if query.trim()}{hits.length === 0 ? (whole.searching ? strings.chat.findSearching : strings.chat.findNone) : fill(strings.chat.findCount, { at: String(index + 1), total: `${hits.length}${whole.capped ? '+' : ''}` })}{/if}
    </button>
    <button type="button" class="ghost small icon" title={strings.chat.findPrevious} aria-label={strings.chat.findPrevious} disabled={hits.length === 0} onclick={() => step(-1)} data-testid="find-previous"><ChevronUp size={14} /></button>
    <button type="button" class="ghost small icon" title={strings.chat.findNext} aria-label={strings.chat.findNext} disabled={hits.length === 0} onclick={() => step(1)} data-testid="find-next"><ChevronDown size={14} /></button>
    <button type="button" class="ghost small icon" title={strings.chat.findCancel} aria-label={strings.chat.findCancel} onclick={cancel} data-testid="find-close"><X size={14} /></button>
  </div>
  {#if listOpen}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="results" id="find-results" role="group" aria-label={strings.chat.findListLabel} bind:this={list} onkeydown={onlistkey} data-testid="find-results">
      {#each entries as entry (`${entry.hit.messageId} ${entry.hit.nth}`)}
        {#if entry.day}<p class="day ui-label" data-testid="find-result-day">{entry.day}</p>{/if}
        <button type="button" class="result" data-row aria-current={current === entry.hit ? 'true' : undefined} data-testid="find-result" onclick={() => pick(entry.at)}>
          <span class="meta"><time datetime={new Date(entry.message.createdAt).toISOString()} title={fullTime(entry.message.createdAt)}>{dayClock(entry.message.createdAt)}</time><span class="who" data-testid="find-result-author">{author(entry.message)}</span></span>
          <span class="words" data-testid="find-result-words">{entry.words.lead}<mark>{entry.words.match}</mark>{entry.words.tail}</span>
        </button>
      {/each}
      {#if hits.length > LIST_CAP}<p class="more ui-label" data-testid="find-results-more">{fill(strings.chat.findListMore, { count: String(hits.length - LIST_CAP) })}</p>{/if}
    </div>
  {/if}
</div>

<style>
  .find {
    position: absolute;
    top: 8px;
    right: 16px;
    z-index: 4;
    display: flex;
    flex-direction: column;
    width: max-content;
    max-width: calc(100% - 32px);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    background: var(--overlay-surface);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 4px 4px 10px;
  }
  input {
    width: 180px;
    height: var(--control-sm);
    padding: 0;
    border: none;
    background: transparent;
    font-size: var(--text-sm);
  }
  input:focus {
    outline: none;
  }
  .count {
    min-width: 48px;
    padding: 0 6px;
    color: var(--color-muted-foreground);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    justify-content: flex-end;
  }
  .count:disabled { opacity: 1; cursor: default; }
  .count[aria-expanded='true'] { color: var(--color-foreground); background: var(--color-active); }
  /* Every match, under its day: the time and who wrote it, then the words around it. */
  .results {
    display: flex;
    flex-direction: column;
    width: 360px;
    max-width: 100%;
    max-height: min(360px, 50vh);
    overflow-x: hidden;
    overflow-y: auto;
    padding: 4px;
    border-top: 1px solid var(--color-border);
    overscroll-behavior: contain;
  }
  .day {
    margin: 6px 8px 2px;
    color: var(--color-subtle);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .result {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 2px;
    height: auto;
    min-height: var(--control);
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--color-foreground);
    font-size: var(--text-sm);
    font-weight: 400;
    text-align: left;
    cursor: pointer;
  }
  .result:hover, .result:focus-visible { background: var(--color-hover); }
  .result[aria-current='true'] { background: var(--color-active); }
  .meta { display: flex; gap: 8px; color: var(--color-muted-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .who { font-weight: 600; }
  .words { white-space: normal; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; line-height: 1.35; }
  .words mark { border-radius: 2px; background: color-mix(in oklch, var(--color-live) 35%, transparent); color: inherit; font-weight: 600; }
  .more { margin: 6px 8px; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .find {
      left: 12px;
      right: 12px;
      width: auto;
      max-width: none;
    }
    .results { width: auto; }
    /* A finger's row, and a count a thumb can open. */
    .result { min-height: var(--touch-target); }
    .count { min-height: var(--touch-target); }
    input {
      flex: 1;
      width: auto;
      /* An input's own minimum is about twenty characters, which pushed the close button off a phone. */
      min-width: 0;
    }
  }
</style>
