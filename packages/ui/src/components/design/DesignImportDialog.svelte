<script lang="ts">
  import { Code2, FileUp, Link2, X } from '@lucide/svelte';
  import { markFeature, type DesignImportSource } from '@boite/contracts';
  import { fileToImportSource } from '../../lib/design/io';
  import { strings } from '../../lib/strings';
  import { untrack } from 'svelte';
  import { focusedElement, restoreFocus, trapModalTab } from '../../lib/focus';

  markFeature('boite-feature:design');

  type ImportTab = 'file' | 'figma-url' | 'html';

  let {
    busy = false,
    error = null,
    onclose,
    onimport
  }: {
    busy?: boolean;
    error?: string | null;
    onclose: () => void;
    onimport: (source: DesignImportSource, title?: string) => void;
  } = $props();

  let tab = $state<ImportTab>('file');
  let title = $state('');
  let figmaUrl = $state('');
  let figmaToken = $state('');
  let htmlInput = $state('');
  let pickedFile = $state<File | null>(null);

  let fileError = $state('');
  let reading = $state(false);
  let pending = $derived(reading || busy);

  function close(): void {
    if (!pending) onclose();
  }

  let dialog = $state<HTMLElement>();
  // The keyboard enters with the dialog and goes back to what opened it, never to the page, where Escape stops the turn.
  $effect(() => {
    const opener = untrack(focusedElement);
    untrack(() => dialog?.focus({ preventScroll: true }));
    return () => restoreFocus(opener);
  });

  async function submit(): Promise<void> {
    if (!canSubmit) return;
    const cleanTitle = title.trim() || undefined;
    if (tab === 'file') {
      if (!pickedFile) return;
      reading = true;
      fileError = '';
      try {
        const source = await fileToImportSource(pickedFile);
        if (source) onimport(source, cleanTitle);
        else fileError = strings.design.importFileLabel;
      } catch (err) {
        fileError = err instanceof Error ? err.message : String(err);
      } finally {
        reading = false;
      }
      return;
    }
    if (tab === 'figma-url') {
      const url = figmaUrl.trim();
      if (!url) return;
      const token = figmaToken.trim();
      onimport({ kind: 'figma-api', url, ...(token ? { token } : {}) }, cleanTitle);
      return;
    }
    const raw = htmlInput.trim();
    if (!raw) return;
    if (raw.includes('<!--(figma)') || raw.includes('data-buffer=')) {
      onimport({ kind: 'figma-clipboard', html: raw }, cleanTitle);
    } else {
      onimport({ kind: 'claude-design', html: raw }, cleanTitle);
    }
  }

  let canSubmit = $derived(
    !pending &&
      ((tab === 'file' && pickedFile !== null) ||
        (tab === 'figma-url' && figmaUrl.trim().length > 0) ||
        (tab === 'html' && htmlInput.trim().length > 0))
  );
</script>

<div class="backdrop" role="presentation" onclick={close}>
  <div
    class="modal"
    role="dialog"
    aria-modal="true"
    aria-label={strings.design.importTitle}
    tabindex="-1"
    data-testid="design-import-dialog"
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); }
      else trapModalTab(e, dialog);
    }}
  >
    <header class="head">
      <h3>{strings.design.importTitle}</h3>
      <button type="button" class="close-btn" disabled={pending} aria-label={strings.common.close} onclick={close}>
        <X size={15} strokeWidth={1.8} />
      </button>
    </header>

    <div class="tab-bar" role="tablist">
      <button type="button" role="tab" aria-selected={tab === 'file'} class:active={tab === 'file'} onclick={() => (tab = 'file')}>
        <FileUp size={13} strokeWidth={1.8} /> {strings.design.importTabFile}
      </button>
      <button type="button" role="tab" aria-selected={tab === 'figma-url'} class:active={tab === 'figma-url'} onclick={() => (tab = 'figma-url')}>
        <Link2 size={13} strokeWidth={1.8} /> {strings.design.importTabFigmaUrl}
      </button>
      <button type="button" role="tab" aria-selected={tab === 'html'} class:active={tab === 'html'} onclick={() => (tab = 'html')}>
        <Code2 size={13} strokeWidth={1.8} /> {strings.design.importTabHtml}
      </button>
    </div>

    <div class="body">
      {#if tab === 'file'}
        <label class="dropzone">
          <FileUp size={20} strokeWidth={1.6} />
          <span>{pickedFile ? pickedFile.name : strings.design.importFileLabel}</span>
          <input
            type="file"
            accept=".fig,.zip,.html,.htm"
            onchange={(e) => {
              pickedFile = (e.currentTarget as HTMLInputElement).files?.[0] ?? null;
            }}
          />
        </label>
      {:else if tab === 'figma-url'}
        <label class="field">
          <span>{strings.design.importFigmaUrlLabel}</span>
          <input type="url" class="in" placeholder={strings.design.importFigmaUrlPlaceholder} bind:value={figmaUrl} />
        </label>
        <label class="field">
          <span>{strings.design.importFigmaTokenLabel}</span>
          <input type="password" class="in" placeholder={strings.design.importFigmaTokenPlaceholder} bind:value={figmaToken} />
        </label>
      {:else}
        <label class="field">
          <span>{strings.design.importHtmlLabel}</span>
          <textarea class="area" rows="6" placeholder={strings.design.importHtmlPlaceholder} bind:value={htmlInput}></textarea>
        </label>
      {/if}

      <label class="field">
        <span>{strings.design.importTitleLabel}</span>
        <input type="text" class="in" bind:value={title} />
      </label>

      {#if error || (fileError && tab === 'file')}
        <p class="err" role="alert">{error || fileError}</p>
      {/if}
    </div>

    <footer class="foot">
      <button type="button" class="btn ghost" disabled={pending} onclick={close}>{strings.common.cancel}</button>
      <button type="button" class="btn primary" disabled={!canSubmit} onclick={() => void submit()} data-testid="design-import-submit">
        {pending ? strings.design.importing : strings.design.importAction}
      </button>
    </footer>
  </div>
</div>

<style>
  .backdrop {
    position: absolute;
    inset: 0;
    z-index: 20;
    background: color-mix(in srgb, var(--color-background) 65%, transparent);
    display: grid;
    place-items: center;
    padding: 16px;
  }

  .modal {
    width: min(460px, 100%);
    background: var(--color-surface);
    border: 1px solid var(--color-border);
    border-radius: var(--radius-lg);
    box-shadow: 0 16px 40px color-mix(in srgb, var(--color-background) 60%, transparent);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 14px;
    border-bottom: 1px solid var(--color-border);
  }

  .head h3 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    color: var(--color-foreground);
  }

  .close-btn {
    width: 26px;
    height: 26px;
    padding: 0;
    flex-shrink: 0;
    border: none;
    background: transparent;
    color: var(--color-muted-foreground);
    border-radius: var(--radius-sm);
    cursor: pointer;
    display: grid;
    place-items: center;
  }

  .close-btn:hover:not(:disabled) {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  .tab-bar {
    display: flex;
    gap: 4px;
    padding: 8px 12px 0;
    border-bottom: 1px solid var(--color-border);
  }

  .tab-bar button {
    height: auto;
    border: none;
    border-radius: 0;
    background: transparent;
    color: var(--color-muted-foreground);
    font-size: 12px;
    font-weight: 500;
    padding: 6px 10px 8px;
    border-bottom: 2px solid transparent;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    cursor: pointer;
  }

  .tab-bar button:hover:not(:disabled) {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  .tab-bar button.active {
    color: var(--color-foreground);
    border-bottom-color: var(--color-accent);
  }

  .tab-bar button.active:hover:not(:disabled) {
    background: transparent;
  }

  .body {
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .dropzone {
    border: 1px dashed var(--color-edge);
    border-radius: var(--radius-md);
    padding: 24px 16px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    color: var(--color-muted-foreground);
    font-size: 12px;
    cursor: pointer;
    background: var(--color-surface-2);
    text-align: center;
  }

  .dropzone > span {
    margin: 0;
    font-size: 12px;
    color: inherit;
  }

  .dropzone input {
    display: none;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--color-muted-foreground);
  }

  .field > span {
    margin: 0;
    font-size: 12px;
    color: inherit;
  }

  .in,
  .area {
    width: 100%;
    padding: 7px 9px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-background);
    color: var(--color-foreground);
    font-size: 12px;
    font-family: inherit;
    box-sizing: border-box;
  }

  .area {
    height: auto;
    resize: vertical;
    font-family: var(--font-mono, monospace);
  }

  .err {
    margin: 0;
    font-size: 12px;
    color: var(--color-danger);
  }

  .foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 10px 14px;
    border-top: 1px solid var(--color-border);
  }

  .btn {
    height: 30px;
    padding: 0 12px;
    border-radius: var(--radius-sm);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }

  .btn.ghost {
    border: 1px solid var(--color-border);
    background: transparent;
    color: var(--color-foreground);
  }

  .btn.ghost:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .btn.primary {
    border: none;
    background: var(--color-accent);
    color: var(--color-accent-ink);
  }

  .btn.primary:hover:not(:disabled) {
    background: var(--color-control-primary-hover);
  }

  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
