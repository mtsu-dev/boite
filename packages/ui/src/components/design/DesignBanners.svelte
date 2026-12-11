<script lang="ts">
  import { X } from '@lucide/svelte';
  import { fill, strings } from '../../lib/strings';

  let {
    createOpen,
    deleteConfirmTitle,
    notice,
    error,
    pendingPinOpen,
    oncreate,
    onclosecreate,
    onconfirmdelete,
    oncancendelete,
    ondismisserror,
    onsubmitpin,
    oncancelpin
  }: {
    createOpen: boolean;
    deleteConfirmTitle: string | null;
    notice: string | null;
    error: string | null;
    pendingPinOpen: boolean;
    oncreate: (title: string, fromProject: boolean) => void;
    onclosecreate: () => void;
    onconfirmdelete: () => void;
    oncancendelete: () => void;
    ondismisserror: () => void;
    onsubmitpin: (text: string) => void;
    oncancelpin: () => void;
  } = $props();

  let createTitle = $state('');
  let createFromProject = $state(true);
  let pinText = $state('');

  $effect(() => {
    if (!createOpen) createTitle = '';
  });

  $effect(() => {
    if (!pendingPinOpen) pinText = '';
  });

  function submitCreate(e: SubmitEvent): void {
    e.preventDefault();
    const trimmed = createTitle.trim();
    if (!trimmed) return;
    oncreate(trimmed, createFromProject);
    createTitle = '';
  }

  function submitPin(e: SubmitEvent): void {
    e.preventDefault();
    const trimmed = pinText.trim();
    if (!trimmed) return;
    onsubmitpin(trimmed);
    pinText = '';
  }
</script>

{#if createOpen}
  <form class="bar" onsubmit={submitCreate}>
    <input
      type="text"
      class="field"
      placeholder={strings.design.newDesignPlaceholder}
      aria-label={strings.design.newDesignTitle}
      bind:value={createTitle}
    />
    <label class="check">
      <input type="checkbox" bind:checked={createFromProject} />
      <span>{strings.design.createFromProject}</span>
    </label>
    <button type="submit" class="btn accent" disabled={!createTitle.trim()}>{strings.design.create}</button>
    <button type="button" class="btn" onclick={onclosecreate}>{strings.common.cancel}</button>
  </form>
{/if}

{#if deleteConfirmTitle}
  <div class="bar danger-bar" role="alertdialog" aria-label={strings.design.deleteDesign} data-testid="design-delete-confirm">
    <span class="confirm-text">{fill(strings.design.deleteConfirm, { title: deleteConfirmTitle })}</span>
    <button type="button" class="btn danger" onclick={onconfirmdelete}>{strings.design.deleteDesign}</button>
    <button type="button" class="btn" onclick={oncancendelete}>{strings.common.cancel}</button>
  </div>
{/if}

{#if notice}
  <div class="toast" role="status">{notice}</div>
{/if}

{#if error}
  <div class="toast error" role="alert">
    <span>{error}</span>
    <button type="button" class="toast-close" aria-label={strings.common.close} onclick={ondismisserror}>
      <X size={12} strokeWidth={2} />
    </button>
  </div>
{/if}

{#if pendingPinOpen}
  <form class="bar pin-popover" onsubmit={submitPin} data-testid="design-pin-form">
    <input type="text" class="field" placeholder={strings.design.pinPrompt} bind:value={pinText} />
    <button type="submit" class="btn accent" disabled={!pinText.trim()}>{strings.design.pinAdd}</button>
    <button type="button" class="btn" onclick={oncancelpin}>{strings.common.cancel}</button>
  </form>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    background: var(--color-surface);
    border-bottom: 1px solid var(--color-border);
    flex-wrap: wrap;
  }
  .danger-bar {
    background: color-mix(in srgb, var(--color-danger) 10%, var(--color-surface));
  }
  .confirm-text {
    flex: 1;
    font-size: 12px;
    color: var(--color-foreground);
  }
  .pin-popover {
    position: absolute;
    left: 16px;
    right: 16px;
    bottom: 54px;
    z-index: 15;
    border: 1px solid var(--color-accent);
    border-radius: var(--radius-md);
    box-shadow: 0 8px 24px color-mix(in srgb, var(--color-background) 55%, transparent);
  }
  .field {
    flex: 1;
    min-width: 160px;
    height: 28px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-background);
    color: var(--color-foreground);
    font-size: 12px;
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--color-muted-foreground);
  }
  .btn {
    height: 28px;
    padding: 0 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: 12px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    cursor: pointer;
  }
  .btn.accent {
    background: var(--color-accent);
    color: var(--color-accent-ink);
    border-color: transparent;
  }
  .btn.danger {
    background: var(--color-danger);
    color: var(--color-accent-ink);
    border-color: transparent;
  }
  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .toast {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 12px;
    font-size: 12px;
    background: var(--color-accent-soft);
    color: var(--color-foreground);
    border-bottom: 1px solid var(--color-border);
  }
  .toast.error {
    background: color-mix(in srgb, var(--color-danger) 16%, var(--color-surface));
    color: var(--color-danger);
  }
  .toast-close {
    background: transparent;
    border: none;
    color: inherit;
    cursor: pointer;
    display: inline-flex;
    padding: 2px;
  }
</style>
