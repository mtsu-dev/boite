<script lang="ts">
  import { dangerLast, type MenuItem } from '../lib/menu';
  import { cascades, type CascadeLevel, type MenuCascade } from '../lib/menu-cascade.svelte';
  import MenuRows from './MenuRows.svelte';

  let { cascade, pick, atPointer = false, onkeydown }: {
    cascade: MenuCascade;
    /** A row with nothing under it: the menu's own pick, which closes it. */
    pick: (item: MenuItem) => void;
    atPointer?: boolean;
    onkeydown?: (event: KeyboardEvent) => void;
  } = $props();

  /** Pixels between a panel and the submenu beside it, and between a submenu and the window's edge. */
  const GAP = 2;
  const MARGIN = 6;

  function choose(depth: number, item: MenuItem) {
    if (cascades(item)) cascade.open(depth, item);
    else pick(item);
  }

  /**
   * Beside the panel it came from, its first row level with the row that
   * opened it; on the other side when the window has no room on the right,
   * and inside the window whatever its height. Placed before its first frame.
   */
  function place(node: HTMLElement, { level, depth }: { level: CascadeLevel; depth: number }) {
    cascade.setPanel(depth, node);
    if (node.showPopover && !node.matches(':popover-open')) node.showPopover();
    level.row.setAttribute('aria-expanded', 'true');
    const parent = cascade.panelAt(depth - 1)?.getBoundingClientRect();
    const row = level.row.getBoundingClientRect();
    const style = getComputedStyle(node);
    const inset = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.borderTopWidth) || 0);
    const width = node.offsetWidth;
    const height = node.offsetHeight;
    let left = (parent?.right ?? row.right) + GAP;
    if (left + width > window.innerWidth - MARGIN) left = Math.max(MARGIN, (parent?.left ?? row.left) - width - GAP);
    const top = Math.max(MARGIN, Math.min(row.top - inset, window.innerHeight - height - MARGIN));
    node.style.left = `${left}px`;
    node.style.top = `${top}px`;
    return {
      destroy() {
        level.row.removeAttribute('aria-expanded');
        if (cascade.panelAt(depth) === node) cascade.setPanel(depth, null);
      }
    };
  }
</script>

<!-- A submenu is placed once, beside its row: whatever moves that row closes it rather than leave it behind. -->
<svelte:window
  onresize={() => cascade.reset()}
  onscrollcapture={(event) => { if (cascade.scrolls(event.target)) cascade.reset(); }}
/>

{#each cascade.levels as level, index (`${index}:${level.id}`)}
  <div
    class="cascade"
    role="menu"
    popover="manual"
    tabindex="-1"
    data-testid="menu-cascade"
    data-depth={index + 1}
    use:place={{ level, depth: index + 1 }}
    onpointerover={(event) => cascade.over(event)}
    onpointerleave={() => cascade.leave()}
    {onkeydown}
    oncontextmenu={(event) => event.preventDefault()}
  >
    <MenuRows ordered={dangerLast(level.items)} pick={(item) => choose(index + 1, item)} {atPointer} />
  </div>
{/each}

<style>
  .cascade {
    position: fixed;
    margin: 0;
    inset: auto;
    z-index: 71;
    min-width: 200px;
    max-width: min(320px, calc(100vw - 12px));
    max-height: calc(100dvh - 12px);
    overflow-x: hidden;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--overlay-pad);
    background: var(--overlay-surface);
    color: var(--color-foreground);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
    font-size: var(--text-base);
    font-weight: 400;
    display: flex;
    flex-direction: column;
    gap: 1px;
    animation: pop var(--motion-duration) var(--motion-curve);
    transform-origin: top left;
    outline: none;
  }
</style>
