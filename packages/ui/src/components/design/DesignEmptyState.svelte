<script lang="ts">
  import { FileUp, Plus } from '@lucide/svelte';
  import { markFeature } from '@boite/contracts';
  import { strings } from '../../lib/strings';

  markFeature('boite-feature:design');

  let {
    mode,
    owner,
    oncreate,
    onimport,
    onaddframe
  }: {
    mode: 'loading' | 'empty' | 'no-frames';
    owner: boolean;
    oncreate?: () => void;
    onimport?: () => void;
    onaddframe?: () => void;
  } = $props();
</script>

{#if mode === 'loading'}
  <div class="empty-state"><p>{strings.design.loading}</p></div>
{:else if mode === 'empty'}
  <div class="empty-state" data-testid="design-empty">
    <h3>{strings.design.emptyTitle}</h3>
    <p>{strings.design.emptyBody}</p>
    {#if owner}
      <div class="empty-actions">
        <button type="button" class="action-btn accent" onclick={oncreate}>
          <Plus size={14} strokeWidth={1.8} /> {strings.design.newDesign}
        </button>
        <button type="button" class="action-btn" onclick={onimport}>
          <FileUp size={14} strokeWidth={1.8} /> {strings.design.import}
        </button>
      </div>
      <span class="drop-hint">{strings.design.importDropHint}</span>
    {/if}
  </div>
{:else}
  <div class="empty-state" data-testid="design-no-frames">
    <h3>{strings.design.noFramesTitle}</h3>
    <p>{strings.design.noFramesBody}</p>
    {#if owner}
      <div class="empty-actions">
        <button type="button" class="action-btn accent" onclick={onaddframe}>
          <Plus size={14} strokeWidth={1.8} /> {strings.design.addFrame}
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .empty-state {
    flex: 1;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 28px;
    gap: 10px;
    color: var(--color-muted-foreground);
  }
  .empty-state h3 {
    margin: 0;
    font-size: 15px;
    color: var(--color-foreground);
  }
  .empty-state p {
    margin: 0;
    max-width: 380px;
    font-size: 13px;
    line-height: 1.5;
  }
  .empty-actions {
    display: flex;
    gap: 8px;
    margin-top: 6px;
  }
  .drop-hint {
    font-size: 11px;
    color: var(--color-subtle);
  }
  .action-btn {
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
  .action-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }
  .action-btn.accent {
    background: var(--color-accent);
    color: var(--color-accent-ink);
    border-color: transparent;
  }
  .action-btn.accent:hover:not(:disabled) {
    background: var(--color-control-primary-hover);
  }
</style>
