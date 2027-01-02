<script lang="ts">
  import { ArrowUpRight, PenTool, X } from '@lucide/svelte';
  import { markFeature, type PreviewReference } from '@boite/contracts';
  import { Closing } from '../lib/closing.svelte';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  markFeature('boite-feature:design');

  /** Attached Design annotation pins above the composer box, matching ComposerAttachments. */
  let { pins, store, threadId, compactTop = false, onremove, onfocus }: {
    pins: PreviewReference[];
    store: Store;
    threadId: string;
    compactTop?: boolean;
    onremove: (id: string) => void;
    onfocus: () => void;
  } = $props();

  let selectedId = $state<string | null>(null);
  let previewElement = $state<HTMLElement>();
  const preview = new Closing();
  const visible = $derived(selectedId ? (pins.find((p) => p.id === selectedId) ?? null) : null);
  const visibleIndex = $derived(visible ? pins.indexOf(visible) + 1 : 0);

  function subtitleOf(pin: PreviewReference): string {
    const where = pin.design?.frameTitle ?? pin.design?.frameId ?? '';
    const extra = pin.selector ? pin.selector : `(${Math.round(pin.bounds.x)}, ${Math.round(pin.bounds.y)})`;
    return where ? `${where} · ${extra}` : extra;
  }

  function togglePreview(pin: PreviewReference) {
    if (visible?.id === pin.id && preview.shown) {
      preview.hide();
    } else {
      selectedId = pin.id;
      preview.show();
    }
    onfocus();
  }

  export function closePreview(): boolean {
    if (!visible || !preview.shown) return false;
    preview.hide();
    onfocus();
    return true;
  }
</script>

<svelte:document onpointerdowncapture={(event) => {
  if (preview.open && event.target instanceof Node && !previewElement?.closest('[data-testid="composer"]')?.contains(event.target)) preview.hide();
}} />

{#if visible && preview.shown}
  {@const d = visible.design!}
  <section
    bind:this={previewElement}
    class="pin-preview"
    class:closing={preview.closing}
    use:preview.attach
    onanimationend={preview.end}
    data-testid="composer-pin-preview"
    aria-label={fill(strings.design.pinPreview, { index: String(visibleIndex) })}
  >
    <header>
      <span class="pin-badge active">#{visibleIndex}</span>
      <span class="preview-title">{d.title ?? d.slug} · {d.frameTitle ?? d.frameId}</span>
      <button
        type="button"
        class="ghost small reveal-btn"
        data-testid="composer-pin-reveal"
        onclick={() => { void store.revealPreviewReference(threadId, visible); preview.hide(); }}
      >
        <span>{strings.design.pinOpenOnCanvas}</span>
        <ArrowUpRight size={13} />
      </button>
      <button
        type="button"
        class="ghost icon close-btn"
        data-testid="composer-pin-close"
        title={strings.design.pinPreviewClose}
        aria-label={strings.design.pinPreviewClose}
        onclick={closePreview}
      ><X size={15} /></button>
    </header>
    <div class="preview-body">
      <p class="preview-comment">{visible.text}</p>
      <div class="preview-meta">
        {#if d.frameFile}<code>{d.frameFile}</code>{/if}
        {#if visible.selector}<code>{visible.selector}</code>{/if}
        <code>({Math.round(visible.bounds.x)}, {Math.round(visible.bounds.y)})</code>
        {#if d.hasStroke}
          <span class="sketch-pill"><PenTool size={11} /> {strings.design.pinSketch}</span>
        {/if}
      </div>
    </div>
  </section>
{/if}

<div class="design-pins" class:compact-top={compactTop} data-testid="composer-design-pins">
  {#each pins as pin, idx (pin.id)}
    {@const num = idx + 1}
    {@const selected = visible?.id === pin.id && preview.shown}
    <div
      class="pin-card"
      class:selected
      data-testid="composer-design-pin"
      title={`${pin.design?.frameTitle ?? pin.design?.frameId ?? ''}: ${pin.text}`}
    >
      <button
        type="button"
        class="pin-open"
        data-testid="composer-design-pin-open"
        aria-label={fill(strings.design.pinPreview, { index: String(num) })}
        aria-expanded={selected}
        onclick={() => togglePreview(pin)}
      >
        <span class="pin-badge" class:active={selected}>#{num}</span>
        <span class="pin-info">
          <span class="pin-text">{pin.text}</span>
          <small class="pin-meta">
            {#if pin.design?.hasStroke}<PenTool size={10} />{/if}
            <span>{subtitleOf(pin)}</span>
          </small>
        </span>
      </button>
      <button
        type="button"
        class="icon small remove"
        data-testid="composer-design-pin-remove"
        title={fill(strings.design.pinRemove, { index: String(num) })}
        aria-label={fill(strings.design.pinRemove, { index: String(num) })}
        onclick={() => onremove(pin.id)}
      >
        <X size={12} strokeWidth={2.25} />
      </button>
    </div>
  {/each}
</div>

<style>
  .design-pins {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 10px 14px 0;
  }
  .design-pins.compact-top {
    padding-top: 6px;
  }

  .pin-card {
    position: relative;
    display: flex;
    align-items: stretch;
    max-width: min(248px, 100%);
    min-width: 148px;
    height: 52px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface);
    overflow: hidden;
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .pin-card:hover,
  .pin-card:focus-within,
  .pin-card.selected {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
  }

  .pin-open {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    height: 100%;
    padding: 0 28px 0 10px;
    border: none;
    border-radius: inherit;
    background: transparent;
    color: var(--color-foreground);
    text-align: left;
    font-weight: 400;
    min-width: 0;
  }
  .pin-open:hover:not(:disabled) {
    background: transparent;
    border-color: transparent;
    color: var(--color-foreground);
  }

  .pin-badge {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 24px;
    height: 24px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    background: var(--color-accent-soft);
    color: var(--color-accent-text);
    font-size: var(--text-xs);
    font-weight: 700;
    line-height: 1;
  }
  .pin-badge.active {
    background: var(--color-accent);
    color: var(--color-accent-ink);
  }

  .pin-info {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .pin-text {
    font-size: var(--text-sm);
    font-weight: 500;
    line-height: 1.25;
    color: var(--color-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pin-meta {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    font-size: var(--text-xs);
    line-height: 1.25;
    color: var(--color-muted-foreground);
  }
  .pin-meta > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pin-card .remove {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--color-muted-foreground);
  }
  .pin-card .remove:hover:not(:disabled) {
    background: var(--color-danger);
    color: var(--color-on-danger);
  }

  .pin-preview {
    margin: 10px 10px 0;
    overflow: hidden;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-lg);
    background: var(--color-background);
    animation: pop var(--dur-2) var(--ease-out-quint) var(--motion-lead);
  }
  .pin-preview.closing {
    animation-name: pop-out;
  }
  .pin-preview header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 6px 10px;
    border-bottom: 1px solid var(--color-border);
    font-size: var(--text-xs);
  }
  .preview-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--color-muted-foreground);
    font-weight: 500;
  }
  .reveal-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 24px;
    padding: 0 8px;
    font-size: var(--text-xs);
    color: var(--color-accent-text);
    flex: none;
  }
  .close-btn {
    width: 24px;
    height: 24px;
    padding: 0;
    flex: none;
  }
  .preview-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
  }
  .preview-comment {
    margin: 0;
    font-size: var(--text-sm);
    line-height: 1.45;
    color: var(--color-foreground);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .preview-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .preview-meta code,
  .sketch-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface);
    color: var(--color-muted-foreground);
    font-size: var(--text-xs);
    font-family: var(--font-mono);
  }
  .sketch-pill {
    font-family: inherit;
    color: var(--color-accent-text);
  }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .pin-card {
      max-width: 100%;
      flex: 1 1 180px;
    }
    .pin-card .remove {
      top: 50%;
      right: 6px;
      transform: translateY(-50%);
      width: 28px;
      height: 28px;
    }
    .pin-open {
      padding-right: 38px;
    }
  }
</style>
