<script lang="ts" module>
  /** The tip shown on the page, put away when another opens: two bubbles never cover each other. */
  let shownTip: (() => void) | null = null;
</script>

<script lang="ts">
  // The explanation behind a setting, one "i" away. A mouse shows it on hover,
  // a finger, a click or Enter pins it open, Escape or a press elsewhere puts it away.
  // Tabbing past the "i" opens nothing: its name shows (lib/focus-names.ts), its text waits for Enter.
  // Screen readers get it as the button's description while it is shown, and
  // the button names what it explains, so nothing hides from them.
  import { Info } from '@lucide/svelte';
  import type { Snippet } from 'svelte';
  import { Closing } from '../lib/closing.svelte';
  import { floating } from '../lib/floating';
  import { fill, strings } from '../lib/strings';

  /**
   * `icon` replaces the "i" where the mark itself says more, as the lock of a control the policy holds.
   * `gather`: the one "i" of a section, beside its title. It also says what every
   * other "i" of its card says, and those step aside (app.css), so a section
   * carries one "i" rather than one a row. The "i" beside a settings card's
   * title gathers on its own.
   * `lines`: the text's line breaks stay, for a tip that lists one fact a line.
   * `children`: words beside the mark, inside the same button, so a press on them opens the tip too.
   * `heading`: what the bubble holds, on its first line and as the button's name, for a tip of raw details.
   * `placement: 'top'` opens it above the "i" while there is room, clear of what stands under it.
   */
  let { text, topic, testid, icon: Icon = Info, gather = false, lines = false, children, heading, placement, extra, textOnly = false }: { text: string; topic: string; testid?: string; icon?: typeof Info; gather?: boolean; lines?: boolean; children?: Snippet; extra?: Snippet; textOnly?: boolean; heading?: string; placement?: 'top' | 'bottom' } = $props();
  let titled = $state(false);
  let gathering = $derived(gather || titled);
  /** A plain "i" its section's tip may gather: a lock or another mark stays on its row. */
  let plain = $derived(Icon === Info && !gathering);

  const tip = new Closing();
  const id = `info-${Math.random().toString(36).slice(2, 10)}`;
  let trigger = $state<HTMLButtonElement>();
  let bubble = $state<HTMLElement>();
  /** Opened by a click or a tap: a pointer leaving does not close it. */
  let pinned = $state(false);

  /** The rows' tips of the section, read again when the bubble opens: the rows a page shows can change. */
  let rows = $state<{ topic: string; text: string }[]>([]);
  function gathered(): { topic: string; text: string }[] {
    const scope = trigger?.closest('.card');
    return scope ? [...scope.querySelectorAll<HTMLElement>('.info-tip[data-tip-text]')]
      .map((row) => ({ topic: row.dataset.tipTopic ?? '', text: row.dataset.tipText ?? '' }))
      .filter((row) => row.text) : [];
  }
  $effect(() => {
    titled = Icon === Info && trigger?.closest('.settings .card > h2, .settings .card > header > h2') != null;
  });
  $effect(() => {
    if (gathering) rows = gathered();
  });
  function open(): void {
    if (gathering) rows = gathered();
    if (shownTip !== close) shownTip?.();
    shownTip = close;
    tip.show();
  }

  function close(): void {
    pinned = false;
    tip.hide();
  }

  function onclick(event: MouseEvent): void {
    // Inside a `label`, the click must not also flip the switch it sits beside.
    event.preventDefault();
    if (pinned) close();
    else {
      pinned = true;
      open();
    }
  }

  /**
   * A phone shows the tip as a sheet over a scrim: opened on hover, the scrim came under the pointer, which left
   * the "i" and closed the sheet, or took the click meant to pin it. There, only a press opens it.
   */
  function onpointerenter(event: PointerEvent): void {
    if (event.pointerType === 'mouse' && !window.matchMedia?.('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches) open();
  }

  function onpointerleave(event: PointerEvent): void {
    if (event.pointerType === 'mouse' && !pinned) tip.hide();
  }

  $effect(() => {
    if (!tip.open) return;
    const onkey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      // Restoring keyboard focus can open the tip again from its focus handler.
      trigger?.focus();
      close();
    };
    const onpress = (event: Event) => {
      const target = event.target as Node | null;
      if (target && (trigger?.contains(target) || bubble?.contains(target))) return;
      close();
    };
    // The keyboard gone elsewhere (the palette's field, a dialog) puts it away too: its Escape would take the
    // keyboard back to the "i" from there.
    window.addEventListener('keydown', onkey, true);
    document.addEventListener('pointerdown', onpress, true);
    document.addEventListener('focusin', onpress, true);
    return () => {
      window.removeEventListener('keydown', onkey, true);
      document.removeEventListener('pointerdown', onpress, true);
      document.removeEventListener('focusin', onpress, true);
    };
  });
</script>

<button
  type="button"
  class="info-tip ghost"
  class:icon={!children}
  class:worded={!!children}
  aria-label={heading ?? fill(strings.common.moreInfo, { topic })}
  aria-expanded={tip.open}
  aria-describedby={tip.shown ? id : undefined}
  data-testid={testid ?? 'info-tip'}
  data-tip-topic={plain ? topic : undefined}
  data-tip-text={plain ? text : undefined}
  data-gather={gathering ? '' : undefined}
  hidden={gathering && !text && rows.length === 0}
  bind:this={trigger}
  {onclick}
  {onpointerenter}
  {onpointerleave}
  onblur={() => { if (!pinned) tip.hide(); }}
>
  {#if !textOnly}<Icon size={14} strokeWidth={1.75} />{/if}{@render children?.()}
</button>
{#if tip.shown}
  <span
    {id}
    class="info-bubble tooltip-surface"
    class:closing={tip.closing}
    class:rich={!!extra}
    class:lines
    role="tooltip"
    data-testid="{testid ?? 'info-tip'}-text"
    bind:this={bubble}
    use:tip.attach
    use:floating={{ anchor: () => trigger ?? null, dismiss: close, ...(extra ? { cap: 520 } : {}), ...(placement ? { placement } : {}) }}
    onanimationend={tip.end}
  >{#if gathering}{#if text}<span class="lead">{text}</span>{/if}{#each rows as row, index (index)}<span class="gathered"><strong>{row.topic}</strong> {row.text}</span>{/each}{:else}{#if heading}<strong class="heading" data-testid="{testid ?? 'info-tip'}-heading">{heading}</strong>{/if}{text}{/if}{@render extra?.()}</span>
{/if}

<style>
  /* A 24 px target around the 14 px mark; the negative margin keeps the line's height. */
  .info-tip {
    width: 24px;
    height: 24px;
    margin: -4px -2px -4px 2px;
    padding: 0;
    border-radius: 50%;
    vertical-align: middle;
    color: var(--color-muted-foreground);
  }

  .info-tip[hidden] { display: none; }
  /* A finger needs the touch target: the mark and its line keep their size, the press area reaches over the air around them. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .info-tip.icon { position: relative; }
    .info-tip.icon::before { content: ''; position: absolute; top: 50%; left: 50%; width: var(--touch-target); height: var(--touch-target); translate: -50% -50%; border-radius: 50%; }
  }
  /* With words: the chip around it keeps its size, the whole of it a press target. */
  .info-tip.worded { width: auto; height: auto; min-height: 0; margin: 0; padding: 0; gap: inherit; border-radius: inherit; color: inherit; font: inherit; }

  .info-tip[aria-expanded='true'] {
    color: var(--color-foreground);
    background: var(--color-surface-3);
  }

  .info-bubble.rich { overflow-y: auto; }
  .info-bubble {
    position: fixed;
    z-index: 60;
    display: block;
    max-width: min(340px, calc(100vw - 24px));
    padding: 8px 10px;
    font-weight: 400;
    line-height: 1.5;
    letter-spacing: normal;
    text-transform: none;
    white-space: normal;
    animation: pop var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  /* A section's tip: its rows' tips one after another, each led by the row it explains. */
  .info-bubble:has(.gathered) { max-width: min(420px, calc(100vw - 24px)); max-height: min(60vh, 520px); overflow-x: hidden; overflow-y: auto; }
  .lead, .gathered { display: block; }
  .lead + .gathered, .gathered + .gathered { margin-top: var(--space-2); }
  .gathered strong { font-weight: 600; }
  /* Raw details under their name: the heading in the interface's face, whatever face the details take. */
  .heading { display: block; margin-bottom: var(--space-1); font-family: var(--font-sans); font-size: var(--text-xs); font-weight: 600; white-space: normal; }

  .info-bubble.lines { white-space: pre-line; }

  .info-bubble.closing {
    animation: pop-out var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }

  /* A phone gets it as a sheet, where there is room to read. */
  .info-bubble:global([data-mobile-sheet='true']) {
    max-width: none;
    padding: 14px 16px;
    font-size: var(--text-md);
  }

  /* A finger gets a bigger target that takes no more room on the line, and
     the open state shows in the icon alone: a filled disc that size is loud. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .info-tip { width: 30px; height: 30px; margin: -8px -6px -8px -2px; }
    .info-tip[aria-expanded='true'] { background: transparent; color: var(--color-foreground); }
  }
</style>
