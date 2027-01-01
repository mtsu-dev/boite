<script lang="ts">
  /**
   * The menu of a dictation: the bin, its spectrum, the time, and where its words go when that is not the message box in
   * view. It floats at the corner of the message box beside the microphone: under the composer, or above it when
   * the window has no room below inside the chat's card (a terminal drawer under it keeps its tabs). Nothing in the
   * composer moves while it runs but the box, which grows with its words, and the menu never covers these. Where the
   * microphone itself is not that of this dictation or not in view, the menu has the button that ends it. Without a
   * message box it stands where the notices do (`App.svelte`).
   */
  import type { Action } from 'svelte/action';
  import { Check, LoaderCircle, RotateCcw, Settings2, Trash2, X } from '@lucide/svelte';
  import DictationSpectrum from './DictationSpectrum.svelte';
  import { agentDirectory } from '../lib/agent-directory.svelte';
  import type { Dictation } from '../lib/dictation.svelte';
  import { floating } from '../lib/floating';
  import { clock } from '../lib/spoken-clock';
  import { fill, strings } from '../lib/strings';
  import { workspace } from '../lib/workspace.svelte';

  let { one, anchor, elsewhere = false, covered = false, onopen, closing = false, attach = () => {}, onanimationend }: {
    one: Dictation;
    /** What it floats at, or nothing when it stands alone. */
    anchor?: () => HTMLElement | null;
    /** Its box is not the one in view. */
    elsewhere?: boolean;
    /** Something is over its box. */
    covered?: boolean;
    /** The person goes to its conversation. */
    onopen?: () => void;
    closing?: boolean;
    attach?: Action<HTMLElement>;
    onanimationend?: (event: AnimationEvent) => void;
  } = $props();
  const draft = $derived(one.store.draftInput?.(one.of) !== undefined);
  const where = $derived(fill(strings.speech.elsewhere, { title: (!draft && one.store.rowOf(one.of)?.title) || strings.sidebar.newThread }));
  const away = $derived(elsewhere || covered);
  const wrong = $derived(one.error || one.trouble);
  const holding = $derived(one.busy || one.keeps);
  const needsSetup = $derived(one.phase === 'error' && one.needsSetup && one.store.owner);
  async function open() {
    const row = draft ? undefined : one.store.rowOf(one.of), mochi = row && !row.parentThreadId ? agentDirectory(one.store).ownerOf(row) : null;
    if (mochi) workspace.showAgents(one.store, mochi.id);
    else await workspace.select(one.store, draft ? undefined : one.of);
    if (draft) one.store.startDraft(undefined, { draftId: one.of });
    onopen?.();
  }
  let panel = $state<HTMLElement>();
  function place(node: HTMLElement) {
    return anchor && floating(node, { anchor, placement: 'bottom', floor: () => anchor()?.closest<HTMLElement>('.thread-chat') ?? null, align: 'end', sheet: false });
  }
  /** What opened after the menu is over it in the top layer, until the menu enters that once more. */
  function rise() {
    if (!panel?.hasAttribute('popover') || !panel.showPopover) return;
    const focused = panel.contains(document.activeElement) ? document.activeElement as HTMLElement : null;
    panel.hidePopover(); panel.showPopover();
    focused?.focus({ preventScroll: true });
  }
  $effect(() => { if (covered) rise(); });
</script>

<svelte:document onfullscreenchange={rise} />

<div bind:this={panel} class="panel" class:recording={one.phase === 'recording'} class:closing class:failed={one.phase === 'error'} role="group" aria-label={strings.speech.heading} data-testid="dictation-panel" use:attach use:place {onanimationend}>
  {#if holding}
    <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.speech.discard} aria-label={strings.speech.discard} onclick={() => one.discard()}><Trash2 size={15} strokeWidth={1.75} /></button>
  {:else}
    <button type="button" class="icon ghost discard" data-testid="dictation-cancel" title={strings.common.cancel} aria-label={strings.common.cancel} onclick={() => one.discard()}><X size={15} /></button>
  {/if}
  {#if one.phase === 'recording'}<span class="dot" aria-hidden="true"></span>{/if}
  {#if away && wrong}
    <span class="reason" role="alert">{wrong}</span>
  {:else}
    <span class="wave"><DictationSpectrum analyser={one.analyser} mode={one.phase === 'recording' ? 'live' : one.phase === 'error' ? 'still' : 'busy'} /></span>
  {/if}
  {#if holding}<span class="duration ui-label">{clock(one.seconds)}</span>{/if}
  {#if elsewhere}<button type="button" class="where" data-testid="dictation-where" title={where} onclick={() => void open()}><span class="ui-label">{where}</span></button>{/if}
  {#if one.phase === 'error' && one.keeps}<button type="button" class="icon ghost" data-testid="dictation-retry" title={strings.speech.retry} aria-label={strings.speech.retry} onclick={() => void one.retry()}><RotateCcw size={15} /></button>{/if}
  {#if needsSetup}<button type="button" class="icon ghost" title={strings.speech.heading} aria-label={strings.speech.heading} onclick={() => one.store.showSettings('voice')}><Settings2 size={15} /></button>{/if}
  {#if away && one.busy}
    {@const label = one.note ? strings.speech.stopNote : strings.speech.stop}
    <button type="button" class="icon end" data-testid="dictation-finish" title={label} aria-label={label} disabled={one.phase !== 'recording'} onclick={() => void one.finish()}>
      {#if one.phase === 'recording'}<Check size={15} strokeWidth={2.25} />{:else}<LoaderCircle size={15} class="spinner" />{/if}
    </button>
  {/if}
</div>

<style>
  .panel {
    z-index: 40; display: flex; align-items: center; gap: 4px;
    max-width: calc(100vw - 24px); padding: 4px 10px 4px 4px;
    background: var(--overlay-surface); color: var(--color-foreground); border: 1px solid var(--overlay-edge); border-radius: var(--radius-full);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .panel.closing { animation-name: pop-out; pointer-events: none; }
  .panel.failed { border-color: color-mix(in oklch, var(--color-danger) 45%, var(--color-border)); }
  .panel button { flex: none; height: var(--control-sm); border-radius: var(--radius-full); color: var(--color-muted-foreground); }
  .panel .icon { width: var(--control-sm); }
  .panel .discard:hover { color: var(--color-danger); background: color-mix(in oklch, var(--color-danger) 14%, transparent); }
  .panel .end { color: var(--color-foreground); background: var(--color-active); }
  .panel:is(.recording, :has(.end)) { padding-right: 4px; }
  .dot { flex: none; width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-danger); }
  .wave { flex: 0 1 140px; min-width: 48px; display: block; width: 140px; height: 22px; margin: 0 4px; }
  .duration { min-width: 3.4ch; font-size: var(--text-xs); font-variant-numeric: tabular-nums; color: var(--color-muted-foreground); text-align: right; }
  .panel.recording .duration { color: var(--color-foreground); font-size: var(--text-sm); }
  .panel .where { flex: 0 1 auto; min-width: 0; max-width: 190px; padding: 0 8px; overflow: hidden; background: none; border: none; font-size: var(--text-xs); white-space: nowrap; }
  .where .ui-label { display: block; overflow: hidden; text-overflow: ellipsis; }
  .panel .where:hover { color: var(--color-foreground); background: var(--color-hover); }
  .reason { min-width: 0; max-width: 300px; margin: 0 4px; font-size: var(--text-xs); color: var(--color-danger); overflow-wrap: anywhere; }
  .panel:has(.reason) { border-radius: var(--radius-lg); }
  .panel :global(.spinner) { animation: spin 1s linear infinite var(--loops); }
  @keyframes spin { to { transform: rotate(360deg); } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .panel button { height: var(--touch-target); }
    .panel .icon { width: var(--touch-target); }
    .wave { flex-basis: 150px; height: 26px; }
    /* The name of the conversation needs the room more than the wave does. */
    .panel:has(.where) .wave { flex-basis: 56px; }
  }
  @media (prefers-reduced-motion: reduce) { .panel :global(.spinner) { animation: none; } }
</style>
