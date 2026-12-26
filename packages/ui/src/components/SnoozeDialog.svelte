<script lang="ts">
  import { AlarmClock, X } from '@lucide/svelte';
  import { snoozeUntilRefusal, type ThreadSummary } from '@boite/contracts';
  import { onMount } from 'svelte';
  import { Closing } from '../lib/closing.svelte';
  import { focusedElement, restoreFocus } from '../lib/focus';
  import { mobileOverlay } from '../lib/mobile-history';
  import { snoozeBack, snoozeThread, snoozeTime } from '../lib/snooze';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import PrivateText from './PrivateText.svelte';

  /** The date and time a thread is put off until, when no preset of the menu fits. */
  let { store, thread, onclose }: { store: Store; thread: ThreadSummary; onclose: () => void } = $props();
  let dialog: HTMLDialogElement;
  let input = $state<HTMLInputElement>();
  let releaseHistory: (() => void) | null = null;
  const overlay = new Closing();
  overlay.show();

  /** A `datetime-local` value for an instant, in this device's time. */
  function local(value: number): string {
    const d = new Date(value);
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
  }

  // Tomorrow morning, the most picked: the field starts there.
  let value = $state(local(snoozeTime('morning') ?? Date.now() + 3_600_000));
  let busy = $state(false);
  const until = $derived(value ? new Date(value).getTime() : Number.NaN);
  const invalid = $derived(snoozeUntilRefusal(until, Date.now()) !== null);

  onMount(() => {
    const focused = focusedElement();
    const trigger = document.querySelector<HTMLElement>('[data-testid="thread-menu-trigger"]');
    const previous = !focused || focused.closest('[role="menu"]') ? trigger : focused;
    dialog.showModal();
    input?.focus();
    releaseHistory = mobileOverlay(close);
    return () => {
      releaseHistory?.();
      releaseHistory = null;
      dialog.close();
      restoreFocus(previous?.isConnected ? previous : trigger);
    };
  });

  function close(): void {
    releaseHistory?.();
    releaseHistory = null;
    overlay.hide();
  }

  $effect(() => { if (!overlay.shown) onclose(); });

  function keydown(event: KeyboardEvent): void {
    event.stopPropagation();
    if (event.key !== 'Escape') return;
    event.preventDefault();
    close();
  }

  function backdrop(event: MouseEvent): void {
    if (event.target !== dialog) return;
    const box = dialog.getBoundingClientRect();
    if (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom) close();
  }

  async function hide(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (busy || invalid) return;
    busy = true;
    try {
      if (await snoozeThread(store, thread.id, until)) close();
    } finally { busy = false; }
  }
</script>

<dialog bind:this={dialog} use:overlay.attach class:closing={overlay.closing} onanimationend={overlay.end}
  aria-labelledby="snooze-title" aria-describedby="snooze-thread"
  data-testid="snooze-dialog" onclick={backdrop} onkeydown={keydown} oncancel={(event) => { event.preventDefault(); close(); }}>
  <form onsubmit={hide}>
    <header>
      <div class="heading">
        <h2 id="snooze-title">{strings.snooze.title}</h2>
        <p id="snooze-thread" class="muted"><PrivateText text={thread.title} /></p>
      </div>
      <button type="button" class="ghost icon close-btn" aria-label={strings.common.close} onclick={close}><X size={16} /></button>
    </header>
    <div class="fields">
      <label>{strings.snooze.dateAndTime}
        <input bind:this={input} type="datetime-local" required bind:value min={local(Date.now())} aria-invalid={invalid} data-testid="snooze-at" />
      </label>
      <p class:error={invalid} class="when" role={invalid ? 'alert' : 'status'} data-testid="snooze-when">{invalid ? strings.snooze.invalid : snoozeBack(until)}</p>
    </div>
    <footer>
      <button type="button" class="ghost" onclick={close}>{strings.common.cancel}</button>
      <button type="submit" class="primary" disabled={busy || invalid} aria-busy={busy} data-testid="snooze-hide"><AlarmClock size={15} /><span>{strings.snooze.hide}</span></button>
    </footer>
  </form>
</dialog>

<style>
  dialog {
    width: min(380px, calc(100vw - 24px));
    max-height: calc(100dvh - 24px);
    margin: auto;
    padding: 0;
    color: var(--color-foreground);
    background: var(--overlay-surface);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--motion-duration) var(--motion-curve) var(--motion-lead);
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  dialog.closing { animation-name: pop-out; }
  dialog::backdrop { background: var(--color-scrim); }
  header, .fields, footer { padding: var(--space-4) var(--space-5); }
  header { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-3); }
  .heading { min-width: 0; }
  h2 { margin: 0; font-size: var(--text-md); font-weight: 650; }
  .muted { margin: var(--space-1) 0 0; font-size: var(--text-sm); overflow-wrap: anywhere; }
  .fields, footer { border-top: 1px solid var(--color-border); }
  label { display: grid; gap: var(--space-2); font-size: var(--text-sm); }
  input { min-height: var(--control); font: inherit; }
  .when { margin: var(--space-2) 0 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .when.error { color: var(--color-danger); }
  footer { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: var(--space-2); }
  footer button { display: inline-flex; align-items: center; justify-content: center; gap: var(--space-2); min-height: var(--control); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .close-btn { min-width: var(--touch-target); min-height: var(--touch-target); }
    input, footer button { min-height: var(--touch-target); }
  }
</style>
