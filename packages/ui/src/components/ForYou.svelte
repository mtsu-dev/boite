<script lang="ts">
  import { BellDot, MessageCircleQuestionMark, ShieldQuestion, SlidersHorizontal } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { count } from '../lib/format';
  import { workspace, type Machine } from '../lib/workspace.svelte';
  import { agentDirectory } from '../lib/agent-directory.svelte';
  import { contextMenu } from '../lib/context-menu.svelte';
  import type { MenuItem } from '../lib/menu';
  import { forYou, type ForYouItem, type ForYouKind } from '../lib/for-you';

  /**
   * "For you", the line above the mochis at the head of the desktop's sidebar:
   * how many requests wait on you across every mochi and every machine
   * (questions, permissions, cards asking to apply a change; `lib/for-you.ts`).
   * A click lists them, each with who asks and what; one opens its mochi's
   * conversation, or its thread when no mochi runs it.
   */
  let { store }: { store: Store } = $props();

  const labels = $derived(strings.sidebar.mochis);
  const machines = $derived(workspace.machinesOr(store));
  const items = $derived(forYou(machines));
  const total = $derived(items.length);
  const GLYPHS: Record<ForYouKind, MenuItem['glyph']> = { question: MessageCircleQuestionMark, permission: ShieldQuestion, card: SlidersHorizontal };
  let button = $state<HTMLButtonElement>();

  /** Who asks: the mochi whose conversation it is, else the thread's title, else what kind of request it is. */
  function whoOf(item: ForYouItem<Machine>): string {
    const owner = item.machine.store;
    return agentDirectory(owner).agentOfThread(item.threadId)?.name
      ?? owner.threads.find(thread => thread.id === item.threadId)?.title
      ?? labels.kind[item.kind];
  }
  function show(anchor: HTMLElement) {
    const rect = anchor.getBoundingClientRect();
    const rows: MenuItem[] = items.length
      ? items.map(item => ({ id: item.key, label: whoOf(item), hint: item.text, glyph: GLYPHS[item.kind], testid: 'for-you-item' }))
      : [{ id: 'none', label: labels.forYouEmpty, disabled: true }];
    contextMenu.show({ x: rect.left, y: rect.bottom + 4 }, rows, key => open(items.find(item => item.key === key)), anchor);
  }
  function open(item: ForYouItem<Machine> | undefined) {
    if (!item) return;
    const owner = item.machine.store;
    const agent = agentDirectory(owner).agentOfThread(item.threadId);
    if (agent) workspace.showAgents(owner, agent.id);
    else void workspace.select(owner, item.threadId);
  }
</script>

<button type="button" class="for-you" bind:this={button} aria-haspopup="menu" aria-expanded={contextMenu.current !== null && contextMenu.anchor === button}
  aria-label={total ? fill(labels.forYouWaiting, { count: count(total) }) : labels.forYou} data-testid="for-you" onclick={(event) => show(event.currentTarget)}>
  <BellDot size={16} strokeWidth={1.75} aria-hidden="true" />
  <span class="ui-label">{labels.forYou}</span>
  {#if total}<span class="count" data-testid="for-you-count">{total > 99 ? '99+' : count(total)}</span>{/if}
</button>

<style>
  .for-you {
    display: flex;
    align-items: center;
    justify-content: flex-start;
    gap: 8px;
    width: 100%;
    height: 32px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-md);
    background: none;
    box-shadow: none;
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    font-weight: 500;
  }
  .for-you:hover, .for-you[aria-expanded='true'] { background: var(--color-hover); color: var(--color-foreground); }
  .count {
    margin-left: auto;
    min-width: 18px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    background: var(--color-live);
    color: var(--color-background);
    font-size: var(--text-xs);
    font-weight: 600;
    line-height: 18px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
</style>
