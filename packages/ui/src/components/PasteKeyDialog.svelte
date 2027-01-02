<script lang="ts">
  import { Eye, EyeOff, ShieldAlert, X } from '@lucide/svelte';
  import { SECRET_DEFAULT_LIFETIME, SECRET_LIFETIMES, SECRET_PASTE_BATCH_LIMIT, type SecretLifetime } from '@boite/contracts';
  import { onDestroy, tick } from 'svelte';
  import { Closing } from '../lib/closing.svelte';
  import { mobileOverlay } from '../lib/mobile-history';
  import { focusInitial, stepChoice, trapModalTab } from '../lib/focus';
  import { pastedKeys } from '../lib/pasted-keys';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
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
  // Keep the clipboard in local callbacks. Only render a full key on explicit reveal.
  let choose: ((secure: boolean) => Promise<void>) | undefined;
  let previews = $state.raw<string[]>([]);
  let reveal = $state<((index: number) => string) | undefined>();
  let revealed = $state<number | null>(null);
  let count = $state(0);
  const many = $derived(count > 1);
  const tooMany = $derived(count > SECRET_PASTE_BATCH_LIMIT);

  function preview(value: string) {
    return value.length < 32 ? '••••' + value.slice(-2) : value.slice(0, 6) + '••••••••' + value.slice(-4);
  }

  function close() {
    choose = undefined;
    revealed = null;
    reveal = undefined;
    overlay.hide();
  }

  onDestroy(() => { choose = undefined; reveal = undefined; });
  $effect(() => { if (overlay.open) return mobileOverlay(close); });
  // Settings opens over the conversation too. A teardown reads the values from before the change, so it compares none.
  const place = $derived([store.page, store.openThread?.id, store.draft?.id].join(' '));
  $effect(() => { void [store, place]; return close; });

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
      revealed = null;
      let insertion = raw;
      if (secure) {
        busy = true;
        error = '';
        const client = owner.client;
        try {
          if (!client || owner.connection !== 'ready') throw new Error();
          const scope = threadId ? { threadId } : { projectId: project ?? owner.draftsProject?.id ?? (await client.call('projects.drafts', {})).id };
          const listed = await client.call('secrets.list', scope);
          if (!current() || client !== owner.client) return;
          if (!owner.link && !listed.encrypted) { error = s.plainLinkPaste; return; }
          if (!listed.protectPaste) throw new Error();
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
    count = keys.values.length;
    previews = keys.values.slice(0, SECRET_PASTE_BATCH_LIMIT).map(preview);
    reveal = i => keys.values[i]!;
    revealed = null;
    lifetime = SECRET_DEFAULT_LIFETIME;
    busy = false;
    error = '';
    overlay.show();
    void tick().then(() => focusInitial(tooMany || owner.link === 'plain' ? dialog : protect, dialog));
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

<svelte:window onkeydowncapture={keydown} onblur={() => revealed = null} />
{#if overlay.shown}
  <ModalScrim {overlay} portal onclose={close}>
    <div class="dialog" class:closing={overlay.closing} role="alertdialog" aria-modal="true" aria-labelledby="{id}-title"
      aria-describedby="{id}-warning" tabindex="-1" bind:this={dialog} data-testid="paste-key">
      <header>
        <ShieldAlert size={20} aria-hidden="true" />
        <h2 id="{id}-title">{many ? fill(s.detectedMany, { count: String(count) }) : s.detected}</h2>
        <button class="ghost icon small" type="button" aria-label={strings.common.close} onclick={close}><X size={16} /></button>
      </header>
      <p id="{id}-warning" class="muted">{#each (many ? s.warningMany : s.warning).split('*') as part, index}{#if index % 2}<strong>{part}</strong>{:else}{part}{/if}{/each}</p>
      <ol>
        {#each previews as key, i (i)}
          {@const visible = revealed === i}
          <li>
            <code dir="ltr">{visible ? reveal?.(i) : key}</code>
            <button type="button" class="ghost icon" disabled={busy}
              aria-label={fill(visible ? s.hideKey : s.showKey, { number: String(i + 1) })}
              onfocus={event => event.currentTarget.scrollIntoView?.({ block: 'nearest' })}
              onclick={() => revealed = visible ? null : i}>
              {#if visible}<EyeOff size={16} />{:else}<Eye size={16} />{/if}
            </button>
          </li>
        {/each}
      </ol>
      <div class="segmented lifetime" role="radiogroup" aria-label={s.lifetimeLabel}>
        {#each SECRET_LIFETIMES as step (step)}
          <button type="button" role="radio" class:on={lifetime === step} aria-checked={lifetime === step}
            tabindex={lifetime === step ? 0 : -1} disabled={busy} onkeydown={stepChoice} onclick={() => lifetime = step}
            title={s.lifetimeNotes[step]}>{s.lifetimes[step]}</button>
        {/each}
      </div>
      {#if tooMany}<p role="alert">{fill(s.tooMany, { max: String(SECRET_PASTE_BATCH_LIMIT) })}</p>
      {:else if store.link === 'plain'}<p role="alert">{s.plainLinkPaste}</p>
      {:else if error}<p role="alert">{error}</p>
      {:else if store.link === 'private'}<p class="muted" data-testid="paste-key-link">{s.privateLink}</p>{/if}
      <div class="actions">
        <button type="button" class="primary" data-testid="protect-key" disabled={busy || tooMany || store.link === 'plain'} bind:this={protect} onclick={() => choose?.(true)}>{many ? s.protectMany : s.protect}</button>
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
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-4);
    padding: var(--space-5);
    background: var(--overlay-surface);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
    animation: pop var(--motion-duration) var(--motion-curve) var(--motion-lead);
  }
  .dialog.closing { animation-name: pop-out; }
  header { display: flex; align-items: center; gap: var(--space-2); color: var(--color-live-text); }
  h2 { flex: 1; font-size: var(--text-md); font-weight: 600; color: var(--color-foreground); }
  p { line-height: 1.55; }
  strong { color: var(--color-foreground); }
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: min(28dvh, 12rem);
    overflow: auto;
    overscroll-behavior: contain;
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
  }
  li { display: flex; align-items: flex-start; gap: var(--space-2); padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3); }
  li + li { border-top: 1px solid var(--color-border); }
  code { flex: 1; align-self: center; font: var(--text-sm)/1.5 var(--font-mono); white-space: pre-wrap; word-break: break-all; }
  li button { flex: none; position: sticky; top: var(--space-1); }
  [role=alert] { color: var(--color-danger); }
  .lifetime { display: flex; min-width: 0; }
  .lifetime button { flex: 1 1 auto; padding: 0 6px; white-space: nowrap; }
  .actions { display: flex; flex-direction: row-reverse; flex-wrap: wrap; gap: var(--space-2); }
  @media (max-width: 480px) {
    .dialog { padding: var(--space-4); }
    .lifetime { display: grid; grid-template-columns: repeat(2, 1fr); }
    .actions { flex-direction: column; }
  }
  @media (max-height: 640px) {
    .dialog { gap: var(--space-2); }
    ol { max-height: max(4rem, 18dvh); }
  }
</style>
