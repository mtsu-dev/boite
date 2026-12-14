<script lang="ts">
  import { SquareKanban, SquareTerminal } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  /**
   * The two tabs at the start of the drawer under the chat: the project's
   * board and the thread's terminal. A paired device runs no shell, so it
   * shows the board alone. Their names and icons are the panel selector's
   * (`lib/panel-choices.ts`), so a drawer reads as the row that opened it.
   */
  let { store, current }: { store: Store; current: 'board' | 'terminal' } = $props();

  type Tab = 'board' | 'terminal';

  function select(tab: Tab): void {
    if (tab === current) return;
    if (tab === 'board') store.showBoard();
    else store.toggleTerminal();
  }

  /** A click on the terminal tab already showing gives the keyboard back to its shell, which the click took. */
  function pick(tab: Tab): void {
    const open = store.openThread;
    const active = tab === current && tab === 'terminal' && open ? store.terminalLayout(open.id)?.active : undefined;
    if (active !== undefined) store.focusShell(active);
    else select(tab);
  }

  /*
   * Left and Right step through the tabs, Home and End reach the ends, as a
   * tab strip does. The other tab is the other drawer, mounted once it loads:
   * the focus follows it there.
   */
  async function keydown(event: KeyboardEvent): Promise<void> {
    const order: Tab[] = store.owner ? ['board', 'terminal'] : ['board'];
    const at = order.indexOf(current);
    const next = { ArrowRight: order[(at + 1) % order.length], ArrowLeft: order[(at - 1 + order.length) % order.length], Home: order[0], End: order.at(-1) }[event.key];
    if (!next) return;
    event.preventDefault();
    select(next);
    await tick();
    for (let frame = 0; frame < 30; frame++) {
      const tab = document.querySelector<HTMLElement>(`[data-testid=drawer-tab-${next}]`);
      if (tab) { tab.focus(); return; }
      await new Promise((resolve) => requestAnimationFrame(resolve));
    }
  }
</script>

<div class="tabs" role="tablist" tabindex="-1" aria-label={strings.board.tabs} data-testid="drawer-tabs" onkeydown={(event) => void keydown(event)}>
  <button type="button" class="ghost tab ui-label" role="tab" aria-selected={current === 'board'} class:selected={current === 'board'} tabindex={current === 'board' ? 0 : -1}
    title={strings.board.open} data-testid="drawer-tab-board" data-preload-view="board" onclick={() => select('board')}>
    <SquareKanban size={14} aria-hidden="true" /><span class="name">{strings.board.open}</span>
  </button>
  {#if store.owner}
    <button type="button" class="ghost tab ui-label" role="tab" aria-selected={current === 'terminal'} class:selected={current === 'terminal'} tabindex={current === 'terminal' ? 0 : -1}
      title={strings.terminal.title} data-testid="drawer-tab-terminal" data-preload-view="terminal" onclick={() => pick('terminal')}>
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
