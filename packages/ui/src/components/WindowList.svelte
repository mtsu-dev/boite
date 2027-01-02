<script lang="ts" module>
  /** Under this many rows a list renders whole: a window would cost more than it saves. */
  export const WINDOW_FROM = 24;
</script>

<script lang="ts" generics="T">
  import { tick, untrack, type Snippet } from 'svelte';
  import { isTab } from '../lib/focus';
  import { atOrBefore, reaches } from '../lib/message-window';
  import { anchoring } from '../lib/steady-after';
  import { subscribeScroll, type ScrollGeometry, type ScrollSubscription } from '../lib/scroll-coordinator';
  let { items, keyOf, row, scrollRoot, retainKey = null, estimate = 40, active = true, whole = false, steady = false, measurements = new Map<string, number>() }: {
    items: T[];
    keyOf: (item: T) => string;
    row: Snippet<[T]>;
    /** What scrolls the list. Bound after it is built, so undefined at first: no row is drawn until it is there. */
    scrollRoot: HTMLElement | undefined;
    /** A selection outside the window must have a row for scrollIntoView; rows that hold a state of their own stay as well. */
    retainKey?: string | readonly string[] | null;
    estimate?: number;
    active?: boolean;
    /** Under WINDOW_FROM, every row stays mounted wherever the list sits, off screen or not yet placed. */
    whole?: boolean;
    /** Rows read as one text, which changes above the line being read: an engine that anchors a scrolled list keeps that line, to the pixel, where the heights of whole rows cannot. */
    steady?: boolean;
    measurements?: Map<string, number>;
  } = $props();
  const overscan = 6;
  let container = $state<HTMLDivElement>();
  let top = $state(0), height = $state(600);
  let located = $state(false);
  let focusedKey = $state<string | null>(null);
  let focusedNode = $state<HTMLElement>();
  let revision = $state(0);
  const heights = untrack(() => measurements);
  type Entry = { key: string; item: T; gap: number };
  const cached = { keys: [] as string[], entries: [] as Entry[] };
  const keys = $derived.by(() => {
    const next = items.map(keyOf);
    if (next.length === cached.keys.length && next.every((key, index) => key === cached.keys[index])) return cached.keys;
    return cached.keys = next;
  });
  const keyIndex = $derived.by(() => {
    const map = new Map<string, number>();
    for (let i = 0; i < keys.length; i++) map.set(keys[i]!, i);
    return map;
  });
  const sums = $derived.by(() => {
    void revision;
    const result = [0];
    for (let i = 0; i < keys.length; i++) result.push(result[i]! + (heights.get(keys[i]!) ?? estimate));
    return result;
  });
  const windowed = $derived(items.length >= WINDOW_FROM);
  const range = $derived.by(() => {
    if (!active) return { start: 0, end: 0 };
    if (whole && !windowed) return { start: 0, end: items.length };
    // The scroller is often bound after its lists: drawn before, each list of a long page would build a viewport of rows and drop it.
    if (!located) return { start: 0, end: 0 };
    if (top + height < 0 || top > sums[items.length]!) return { start: 0, end: 0 };
    if (!windowed) return { start: 0, end: items.length };
    const first = atOrBefore(sums, items.length, Math.max(0, top));
    return { start: Math.max(0, first - overscan), end: Math.min(items.length, reaches(sums, items.length, first, top + height) + overscan) };
  });
  const rendered = $derived.by(() => {
    const indices = Array.from({ length: range.end - range.start }, (_, index) => range.start + index);
    // A scrolled-away focused button must remain a real focus target. One retained row costs no unbounded range.
    for (const key of [focusedKey, ...(typeof retainKey === 'string' ? [retainKey] : retainKey ?? [])]) {
      if (!active || key === null) continue;
      const index = keyIndex.get(key);
      if (index !== undefined && !indices.includes(index)) indices.push(index);
    }
    indices.sort((a, b) => a - b);
    const previous = new Map(cached.entries.map(entry => [entry.key, entry]));
    const next = indices.map((index, position) => {
      const key = keys[index]!, item = items[index]!;
      const gap = sums[index]! - sums[position === 0 ? 0 : indices[position - 1]! + 1]!;
      const held = previous.get(key);
      return held && held.item === item && held.gap === gap ? held : { key, item, gap };
    });
    if (next.length === cached.entries.length && next.every((entry, index) => entry === cached.entries[index])) return cached.entries;
    return cached.entries = next;
  });
  const bottom = $derived.by(() => {
    if (!active) return 0;
    const last = rendered.at(-1);
    const lastIdx = last ? (keyIndex.get(last.key) ?? -1) : -1;
    return sums[items.length]! - sums[lastIdx + 1]!;
  });
  $effect(() => {
    void rendered;
    const node = focusedNode;
    if (node) void tick().then(() => {
      if (focusedNode === node && node.isConnected && document.activeElement === document.body) node.focus({ preventScroll: true });
    });
  });
  function outsidePointer(event: PointerEvent): void {
    if (!container?.contains(event.target as Node)) focusedNode = undefined;
  }
  function refresh(geometry: ScrollGeometry): void {
    if (!container) return;
    top = geometry.top - container.getBoundingClientRect().top;
    height = geometry.height;
    located = true;
  }
  let scrolling: ScrollSubscription | undefined;
  function schedule(): void { scrolling?.schedule(); }
  $effect(() => {
    const root = scrollRoot;
    if (!root || !container || !active) return;
    scrolling = subscribeScroll(root, container, refresh);
    window.addEventListener('pointerdown', outsidePointer, true);
    // A list also moves without a scroll or a resize: rows above it leave or grow. Its own size does not change, so
    // only its place in the viewport says the window is stale, and a list that slid into view would keep its blank spacer.
    // A list taller than the viewport keeps the same visible share while it moves, so the drawn rows are watched too:
    // the ones on screen change their share with any move.
    placement = typeof IntersectionObserver === 'undefined' ? null
      : new IntersectionObserver(schedule, { root, threshold: Array.from({ length: 21 }, (_, step) => step / 20) });
    placement?.observe(container);
    for (const node of placed.keys()) placement?.observe(node);
    return () => {
      scrolling?.destroy(); scrolling = undefined;
      window.removeEventListener('pointerdown', outsidePointer, true);
      placement?.disconnect(); placement = null;
    };
  });
  $effect(() => {
    const present = new Set(keys);
    untrack(() => { for (const key of heights.keys()) if (!present.has(key)) heights.delete(key); });
  });
  /** Watches where the list and its drawn rows sit in the viewport; drawn rows join it as they mount. */
  let placement: IntersectionObserver | null = null;
  /** Each drawn row and its key. One observer sizes them all, batched into a single sums update and scroll correction. */
  const placed = new Map<Element, string>();
  function applySizes(updates: { key: string; value: number }[]): void {
    let changed = false;
    let scrollDelta = 0;
    const currentSums = scrollRoot ? sums : null;
    for (const { key, value } of updates) {
      if (!(value > 0)) continue;
      const previous = heights.get(key) ?? estimate;
      if (Math.abs(previous - value) < 0.5) continue;
      if (currentSums) {
        const index = keyIndex.get(key) ?? -1;
        if (index >= 0 && currentSums[index + 1]! <= top) scrollDelta += value - previous;
      }
      heights.set(key, value);
      changed = true;
    }
    if (scrollRoot && scrollDelta !== 0 && !(steady && anchoring)) scrollRoot.scrollTop += scrollDelta;
    if (changed) revision++;
  }
  const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver((entries) => {
    const updates: { key: string; value: number }[] = [];
    for (const entry of entries) {
      const key = placed.get(entry.target);
      if (!key) continue;
      const value = entry.borderBoxSize?.[0]?.blockSize ?? entry.target.getBoundingClientRect().height;
      updates.push({ key, value });
    }
    if (updates.length) applySizes(updates);
  });
  $effect(() => () => sizes?.disconnect());
  function measure(element: HTMLDivElement, key: string) {
    placed.set(element, key);
    placement?.observe(element);
    // ResizeObserver delivers the initial size with the other rows. Reading it
    // here would lay out the list after each insertion.
    if (sizes) sizes.observe(element);
    else applySizes([{ key, value: element.getBoundingClientRect().height }]);
    return { destroy: () => { sizes?.unobserve(element); placed.delete(element); placement?.unobserve(element); } };
  }
  function focusables(element: Element): HTMLElement[] {
    return [...element.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), a[href], [tabindex="0"]')]
      .filter(node => !node.closest('[inert]'));
  }
  /** Brings a row into view, drawn or not, and gives it the focus. */
  export async function focusAt(index: number, last = false): Promise<void> {
    if (!scrollRoot || index < 0 || index >= items.length) return;
    focusedKey = keys[index]!;
    const targetTop = sums[index]!, targetBottom = sums[index + 1]!;
    scrolling?.refresh();
    const origin = scrollRoot.scrollTop - top;
    if (targetTop < top) scrollRoot.scrollTop = origin + targetTop;
    else if (targetBottom > top + height) scrollRoot.scrollTop = origin + targetBottom - height;
    scrolling?.refresh();
    await tick();
    const slot = [...(container?.querySelectorAll<HTMLElement>('[data-window-key]') ?? [])].find(node => node.dataset.windowKey === focusedKey);
    if (!slot) return;
    const choices = focusables(slot);
    (last ? choices.at(-1) : choices[0])?.focus({ preventScroll: true });
  }
  function keydown(event: KeyboardEvent): void {
    if (!windowed || event.altKey || event.ctrlKey || event.metaKey || !(event.target instanceof HTMLElement)) return;
    const slot = event.target.closest<HTMLElement>('[data-window-key]');
    if (!slot || !container?.contains(slot)) return;
    const index = keys.indexOf(slot.dataset.windowKey!);
    const choices = focusables(slot);
    let target: number | null = null, last = false;
    if (isTab(event)) {
      if (!event.shiftKey && event.target === choices.at(-1) && index + 1 < items.length) target = index + 1;
      if (event.shiftKey && event.target === choices[0] && index > 0) { target = index - 1; last = true; }
    } else if (event.target instanceof HTMLButtonElement && !event.shiftKey) {
      if (event.key === 'ArrowDown') target = index + 1;
      if (event.key === 'ArrowUp') target = index - 1;
      if (event.key === 'Home') target = 0;
      if (event.key === 'End') target = items.length - 1;
    }
    if (target === null || target < 0 || target >= items.length) return;
    event.preventDefault();
    void focusAt(target, last);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="window-list" class:steady bind:this={container} onkeydown={keydown}
  onfocusout={event => { if (event.relatedTarget && !container?.contains(event.relatedTarget as Node)) focusedNode = undefined; }}
  onfocusin={event => { const slot = (event.target as HTMLElement).closest<HTMLElement>('[data-window-key]'); if (slot) { focusedKey = slot.dataset.windowKey ?? null; focusedNode = event.target as HTMLElement; } }}>
  {#each rendered as entry (entry.key)}
    {#if entry.gap > 0}<div class="spacer" style:height={`${entry.gap}px`} aria-hidden="true"></div>{/if}
    <div data-window-key={entry.key} use:measure={entry.key}>{@render row(entry.item)}</div>
  {/each}
  {#if bottom > 0}<div class="spacer" style:height={`${bottom}px`} aria-hidden="true"></div>{/if}
</div>

<style>
  .window-list:not(.steady) { overflow-anchor: none; }
  .spacer { pointer-events: none; }
</style>
