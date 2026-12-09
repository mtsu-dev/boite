<script lang="ts">
  import { SquareKanban, SquareTerminal } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  /**
   * The two tabs at the start of the drawer under the chat: the project's
   * board and the thread's terminal. A paired device runs no shell, so it
   * shows the board alone. Their names and icons are the panel selector's
   * (`lib/panel-choices.ts`), so a drawer reads as the row that opened it.
   */
  let { store, current }: { store: Store; current: 'board' | 'terminal' } = $props();
</script>

<div class="tabs" role="tablist" aria-label={strings.board.tabs} data-testid="drawer-tabs">
  <button type="button" class="ghost tab ui-label" role="tab" aria-selected={current === 'board'} class:selected={current === 'board'}
    title={strings.board.open} data-testid="drawer-tab-board" data-preload-view="board" onclick={() => { if (current !== 'board') store.showBoard(); }}>
    <SquareKanban size={14} aria-hidden="true" /><span class="name">{strings.board.open}</span>
  </button>
  {#if store.owner}
    <button type="button" class="ghost tab ui-label" role="tab" aria-selected={current === 'terminal'} class:selected={current === 'terminal'}
      title={strings.terminal.title} data-testid="drawer-tab-terminal" data-preload-view="terminal" onclick={() => { if (current !== 'terminal') store.toggleTerminal(); }}>
      <SquareTerminal size={14} aria-hidden="true" /><span class="name">{strings.terminal.title}</span>
    </button>
  {/if}
</div>

<style>
  .tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
    margin-left: -6px;
  }

  .tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: var(--control-sm);
    padding: 0 8px;
    border-radius: var(--radius-sm);
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--color-muted-foreground);
    background: none;
    white-space: nowrap;
  }

  .tab:not(.selected):hover { background: var(--color-hover); color: var(--color-foreground); }
  .tab.selected { background: var(--color-active); color: var(--color-foreground); }

  /* A terminal header short of room (TerminalDrawer.svelte) keeps the glyphs, named in their tooltips: its shell tabs need the width. */
  @container drawer-head (max-width: 640px) {
    .name { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
    .tab { padding: 0; width: var(--control-sm); justify-content: center; }
  }
</style>
