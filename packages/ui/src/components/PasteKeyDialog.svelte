<script lang="ts">
  import { ShieldAlert, X } from '@lucide/svelte';
  import { SECRET_DEFAULT_LIFETIME, SECRET_LIFETIMES, type SecretLifetime } from '@boite/contracts';
  import { onDestroy, tick } from 'svelte';
  import { Closing } from '../lib/closing.svelte';
  import { mobileOverlay } from '../lib/mobile-history';
  import { focusInitial, stepChoice, trapModalTab } from '../lib/focus';
  import { pastedKeys } from '../lib/pasted-keys';
  import type { Store } from '../lib/store.svelte';
  import { strings } from '../lib/strings';
  import ModalScrim from './ModalScrim.svelte';

  let { store }: { store: Store } = $props();
  const s = strings.secrets;
  const overlay = new Closing();
  const id = $props.id();
  let dialog = $state<HTMLDivElement>();
  let protect = $state<HTMLButtonElement>();
  let lifetime = $state<SecretLifetime>(SECRET_DEFAULT_LIFETIME);
  let busy = $state(false);
  let error = $state('');
  // The clipboard lives only in this callback. No component state, draft, history or RPC sees it before consent.
  let choose: ((secure: boolean) => Promise<void>) | undefined;

  function close() {
    choose = undefined;
    overlay.hide();
  }

  onDestroy(() => { choose = undefined; });
  $effect(() => { if (overlay.open) return mobileOverlay(close); });
  $effect(() => {
    const owner = store, thread = store.openThread?.id, draft = store.draft?.id;
    return () => { if (owner !== store || thread !== store.openThread?.id || draft !== store.draft?.id) close(); };
  });

  export function intercept(event: ClipboardEvent, box: HTMLTextAreaElement): boolean {
    const raw = event.clipboardData?.getData?.('text/plain') ?? '';
    const keys = pastedKeys(raw);
    if (!keys) return false;
    event.preventDefault();
    event.stopPropagation();
    if (overlay.open) return true;
    const owner = store, threadId = store.openThread?.id, draft = store.draft?.id, project = store.draft?.projectId;
    const { selectionStart: start, selectionEnd: end, value } = box;
    const current = () => choose === answer && owner === store && threadId === store.openThread?.id &&
      draft === store.draft?.id && project === store.draft?.projectId && box.isConnected && !box.disabled && box.value === value;
    async function answer(secure: boolean) {
      if (busy) return;
      if (!current() || !keys) return close();
      let insertion = raw;
      if (secure) {
        busy = true;
        error = '';
        const client = owner.client;
        try {
          if (!client || owner.connection !== 'ready') throw new Error();
          const scope = threadId ? { threadId } : { projectId: project ?? owner.draftsProject?.id ?? (await client.call('projects.drafts', {})).id };
          const link = await client.call('secrets.list', scope);
          if (!current() || client !== owner.client) return;
          if (!link.encrypted) { error = s.plainLinkPaste; return; }
          if (!link.protectPaste) throw new Error();
          const { refs } = await client.call('secrets.protect', { ...scope, lifetime, values: keys.values });
          if (!current() || client !== owner.client) return;
          insertion = keys.replace(refs);
        } catch {
          if (current()) error = s.failed;
          return;
        } finally {
          if (choose === answer) busy = false;
        }
      }
      close();
      box.setSelectionRange(start, end);
      box.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, inputType: 'insertFromPaste' }));
      box.setRangeText(insertion.replace(/\r\n?/g, '\n'), start, end, 'end');
      box.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' }));
    }
    choose = answer;
    lifetime = SECRET_DEFAULT_LIFETIME;
    busy = false;
    error = '';
    overlay.show();
    void tick().then(() => focusInitial(protect, dialog));
    return true;
  }

  function keydown(event: KeyboardEvent) {
    if (!overlay.open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else trapModalTab(event, dialog);
  }
</script>

<svelte:window onkeydowncapture={keydown} />
{#if overlay.shown}
  <ModalScrim {overlay} portal onclose={close}>
    <div class="dialog" class:closing={overlay.closing} role="alertdialog" aria-modal="true" aria-labelledby="{id}-title"
      aria-describedby="{id}-warning" tabindex="-1" bind:this={dialog} data-testid="paste-key">
      <header>
        <ShieldAlert size={20} aria-hidden="true" />
        <h2 id="{id}-title">{s.detected}</h2>
        <button class="ghost icon small" type="button" aria-label={strings.common.close} onclick={close}><X size={16} /></button>
      </header>
      <p id="{id}-warning" class="muted">{#each s.warning.split('*') as part, index}{#if index % 2}<strong>{part}</strong>{:else}{part}{/if}{/each}</p>
      <div class="segmented lifetime" role="radiogroup" aria-label={s.lifetimeLabel}>
        {#each SECRET_LIFETIMES as step (step)}
          <button type="button" role="radio" class:on={lifetime === step} aria-checked={lifetime === step}
            tabindex={lifetime === step ? 0 : -1} disabled={busy} onkeydown={stepChoice} onclick={() => lifetime = step}
            title={s.lifetimeNotes[step]}>{s.lifetimes[step]}</button>
        {/each}
      </div>
      {#if error}<p role="alert">{error}</p>{/if}
      <div class="actions">
        <button type="button" class="primary" data-testid="protect-key" disabled={busy} bind:this={protect} onclick={() => choose?.(true)}>{s.protect}</button>
        <button type="button" class="ghost" data-testid="paste-anyway" disabled={busy} onclick={() => choose?.(false)}>{s.pasteAnyway}</button>
      </div>
    </div>
  </ModalScrim>
{/if}

<style>
  .dialog {
    width: min(460px, calc(100vw - 32px));
    max-height: calc(100dvh - 32px);
    overflow: auto;
    display: grid;
    gap: var(--space-4);
    padding: var(--space-5);
    background: var(--overlay-surface);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--motion-duration) var(--motion-curve);
  }
  .dialog.closing { animation-name: pop-out; }
  header { display: flex; align-items: center; gap: var(--space-2); color: var(--color-live); }
  h2 { flex: 1; font-size: var(--text-md); font-weight: 600; color: var(--color-foreground); }
  p { line-height: 1.55; }
  strong { color: var(--color-foreground); }
  [role=alert] { color: var(--color-danger); }
  .lifetime { display: flex; min-width: 0; }
  .lifetime button { flex: 1 1 auto; padding: 0 6px; white-space: nowrap; }
  .actions { display: flex; flex-direction: row-reverse; flex-wrap: wrap; gap: var(--space-2); }
  @media (max-width: 480px) {
    .dialog { padding: var(--space-4); }
    .lifetime { display: grid; grid-template-columns: repeat(2, 1fr); }
    .actions { flex-direction: column; }
  }
</style>
