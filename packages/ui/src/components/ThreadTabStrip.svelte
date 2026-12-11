<script lang="ts">
  import { untrack } from 'svelte';
  import { X } from '@lucide/svelte';
  import { fill, strings } from '../lib/strings';
  import { workspace, machineName } from '../lib/workspace.svelte';
  import { sameTab, threadTabs, type ThreadTab } from '../lib/thread-tabs.svelte';
  import { closeTab, showTab, storeOfTab, tabbable, tabOnScreen } from '../lib/thread-tab-open';

  /**
   * The conversations kept open side by side (`lib/thread-tabs.svelte.ts`),
   * above the chat at every width. A tab is its thread's title, a dot while it
   * holds something unread; a click shows it with its place and its draft,
   * a middle click or its cross closes it.
   */

  let current = $derived(tabOnScreen());
  let tabs = $derived.by(() => threadTabs.tabs.flatMap(tab => {
    const store = storeOfTab(tab);
    const row = store?.threads.find(thread => thread.id === tab.thread);
    return store && row && tabbable(store, row) ? [{ tab, store, row }] : [];
  }));
  let several = $derived(workspace.machines.length > 1);

  // The tab on screen follows the chat once a selection has landed: one on its way passes through the target machine's last thread.
  $effect(() => {
    if (workspace.selecting > 0) return;
    const tab = current;
    untrack(() => threadTabs.follow(tab));
  });

  // A thread archived, done or deleted on a machine that listed everything leaves its tab.
  $effect(() => {
    const gone = threadTabs.tabs.filter(tab => {
      const store = storeOfTab(tab);
      if (!store) return workspace.settled;
      if (store.connection !== 'ready' || !store.booted || store.threadListIssue) return false;
      const row = store.threads.find(thread => thread.id === tab.thread);
      return !row || !tabbable(store, row);
    });
    if (gone.length) untrack(() => threadTabs.prune(tab => gone.some(entry => sameTab(entry, tab))));
  });

  let strip = $state<HTMLElement>();
  // The tab on screen stays in view when the strip scrolls.
  $effect(() => {
    const at = current;
    if (!strip || !at) return;
    const index = tabs.findIndex(entry => sameTab(entry.tab, at));
    (strip.children[index] as HTMLElement | undefined)?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  });

  function label(title: string, unread: boolean, machine: string | null): string {
    const named = machine ? `${title}, ${machine}` : title;
    return unread ? fill(strings.sidebar.threadTabUnread, { title: named }) : named;
  }

  function onkey(event: KeyboardEvent, index: number): void {
    if (event.key === 'Delete') { event.preventDefault(); closeTab(tabs[index]!.tab); return; }
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft' && event.key !== 'Home' && event.key !== 'End') return;
    event.preventDefault();
    const last = tabs.length - 1;
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? last : event.key === 'ArrowRight' ? (index === last ? 0 : index + 1) : (index === 0 ? last : index - 1);
    (strip?.children[next]?.querySelector('.pick') as HTMLElement | null)?.focus();
  }

  function middle(event: MouseEvent, tab: ThreadTab): void {
    if (event.button !== 1) return;
    event.preventDefault();
    closeTab(tab);
  }
</script>

{#if tabs.length > 1}
  <div class="thread-tabs" role="tablist" aria-label={strings.sidebar.threadTabs} data-testid="thread-tabs" bind:this={strip}>
    {#each tabs as { tab, store, row }, index (`${tab.machine}\u0000${tab.thread}`)}
      {@const active = sameTab(tab, current)}
      {@const machine = several ? workspace.machines.find(entry => entry.store === store) : undefined}
      {@const title = row.title || strings.sidebar.threadTabUntitled}
      <div class="tab" class:active data-testid="thread-tab" data-thread-id={tab.thread} data-machine-id={tab.machine} data-unread={row.unread && !active ? 'true' : undefined}>
        <button type="button" class="pick" role="tab" aria-selected={active} tabindex={active || (!current && index === 0) ? 0 : -1}
          title={machine ? `${title}\n${machineName(machine)}` : title}
          aria-label={label(title, row.unread && !active, machine ? machineName(machine) : null)}
          data-preload-thread={tab.thread}
          onclick={() => { if (!active) showTab(tab); }}
          onauxclick={(event) => middle(event, tab)}
          onmousedown={(event) => { if (event.button === 1) event.preventDefault(); }}
          onmouseup={(event) => { if (event.button === 1) event.preventDefault(); }}
          onkeydown={(event) => onkey(event, index)}>
          {#if row.unread && !active}<span class="dot" aria-hidden="true"></span>{/if}
          <span class="name ui-label">{title}</span>
        </button>
        <button type="button" class="close" tabindex="-1" data-testid="thread-tab-close"
          aria-label={fill(strings.sidebar.closeThreadTab, { title })} title={fill(strings.sidebar.closeThreadTab, { title })}
          onclick={() => closeTab(tab)}><X size={12} strokeWidth={2.25} /></button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .thread-tabs {
    display: flex;
    align-items: center;
    gap: 2px;
    flex: none;
    min-width: 0;
    padding: 6px 8px;
    border-bottom: 1px solid var(--color-border);
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }
  .thread-tabs::-webkit-scrollbar { display: none; }
  .thread-tabs :global(:focus-visible) { outline-offset: -2px; }

  .tab {
    position: relative;
    display: flex;
    align-items: center;
    flex: 0 1 220px;
    /* Past this the strip scrolls instead: narrower, a tab kept its first three letters and every one read alike. */
    min-width: 136px;
    height: var(--control);
    border-radius: var(--radius-md);
    color: var(--color-muted-foreground);
  }
  .tab:hover { background: var(--color-hover); color: var(--color-foreground); }
  .tab.active { background: var(--color-active); color: var(--color-foreground); }

  .pick {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0 4px 0 10px;
    border: 0;
    border-radius: inherit;
    background: none;
    color: inherit;
    font-size: var(--text-sm);
    font-weight: 500;
    text-align: left;
    cursor: pointer;
  }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tab[data-unread] .name { color: var(--color-foreground); }
  .dot { flex: none; width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-accent); }

  /* The cross shows on the tab on screen and under the pointer; a touch screen, with no pointer to hover, keeps it on every tab. */
  .close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 22px;
    height: 22px;
    margin-right: 4px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--color-muted-foreground);
    visibility: hidden;
  }
  .tab.active .close, .tab:hover .close, .tab:focus-within .close { visibility: visible; }
  .close:hover { background: var(--color-active); color: var(--color-foreground); }

  @media (hover: none), (max-width: 720px) {
    .tab { flex-basis: 168px; height: var(--control-lg); }
    .close { visibility: visible; width: var(--control); height: var(--control); }
  }
</style>
