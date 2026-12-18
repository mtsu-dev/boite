import { tick } from 'svelte';
import { menuRows, moveMenuFocus, type MenuItem } from './menu';

/**
 * How long the pointer rests on a row before its submenu opens, or before
 * another row closes the one open: long enough to cross a row on the way to
 * the submenu without losing it, short enough to read as hover.
 */
export const CASCADE_DELAY = 150;

/** One open submenu: the row that opened it and the rows it shows beside that row. */
export interface CascadeLevel {
  id: string;
  items: MenuItem[];
  row: HTMLElement;
}

/** A row whose rows open beside it on a desktop, rather than in place of the list. */
export function cascades(item: MenuItem | undefined): item is MenuItem & { items: MenuItem[] } {
  return !!item && !!item.submenu && !!item.items && !item.disabled;
}

/** The rows a submenu shows beside its row: its way back belongs to the in-place list a phone swaps in. */
export function cascadeRows(items: MenuItem[]): MenuItem[] {
  const rows = items.filter(item => !item.back);
  while (rows[0]?.separator && !rows[0].label) rows.shift();
  return rows;
}

/** A horizontal extent, as `getBoundingClientRect` gives it. */
export interface Span { left: number; right: number }

/**
 * Where a submenu `width` wide starts: beside `parent`, the panel it hangs
 * from. A first submenu opens right, or left when the window ends first; a
 * deeper one keeps the side its parent opened toward from `behind`, as a
 * native menu does, since its other side is the menu behind. Inside the
 * window whatever it takes, over its parent when no side has room.
 */
export function cascadeLeft(parent: Span, behind: Span | undefined, width: number, viewport: number, gap: number, margin: number): number {
  const right = parent.right + gap;
  const left = parent.left - width - gap;
  const leftward = behind ? parent.left < behind.left : right + width > viewport - margin;
  return Math.max(margin, Math.min(leftward ? left : right, viewport - width - margin));
}

/**
 * The submenus of a desktop menu, opened beside their row on hover, a click,
 * Enter or ArrowRight, as a native menu does. Depth 0 is the menu itself;
 * depth n is the n-th submenu. A phone sheet swaps rows in place instead.
 */
export class MenuCascade {
  levels = $state<CascadeLevel[]>([]);
  #panels: (HTMLElement | null)[] = [];
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly root: () => HTMLElement | null | undefined, private readonly rootItems: () => MenuItem[]) {}

  panelAt(depth: number): HTMLElement | null {
    return depth === 0 ? this.root() ?? null : this.#panels[depth] ?? null;
  }

  /** A submenu's panel, set by `MenuCascade.svelte` as it mounts and cleared as it leaves. */
  setPanel(depth: number, panel: HTMLElement | null): void {
    this.#panels[depth] = panel;
  }

  itemsAt(depth: number): MenuItem[] {
    return depth === 0 ? this.rootItems() : this.levels[depth - 1]?.items ?? [];
  }

  /** Which panel holds the node: 0 for the menu, n for a submenu, -1 for none. */
  depthOf(node: unknown): number {
    if (!(node instanceof Node)) return -1;
    for (let depth = this.levels.length; depth >= 0; depth -= 1) {
      if (this.panelAt(depth)?.contains(node)) return depth;
    }
    return -1;
  }

  /** The pointer rests on a row: after a beat, its submenu opens and any other one closes. */
  over(event: PointerEvent): void {
    if (event.pointerType === 'touch') return;
    this.#clear();
    const row = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-row]') : null;
    if (!row || row.matches(':disabled')) return;
    const depth = this.depthOf(row);
    if (depth < 0) return;
    const item = this.itemsAt(depth).find(entry => entry.id === row.dataset['value']);
    if (!item) return;
    if (this.levels[depth]?.id === item.id) {
      this.close(depth + 1);
      return;
    }
    this.#timer = setTimeout(() => {
      this.#timer = undefined;
      if (cascades(item)) this.open(depth, item, row, false);
      else this.close(depth);
    }, CASCADE_DELAY);
  }

  /** A scroll that carries the row the first submenu hangs from: the menu's own list or what holds its trigger. A timeline following a stream elsewhere does not. */
  scrolls(target: EventTarget | null): boolean {
    const row = this.levels[0]?.row;
    return !!row && target instanceof Node && target.contains(row);
  }

  /** The pointer left a panel: a submenu it was about to open stays shut, one already open stays. */
  leave(): void {
    this.#clear();
  }

  /** Opens the row's submenu beside it, closing any deeper one; `focus` puts the keys on its first row. */
  open(depth: number, item: MenuItem, row: HTMLElement | null = this.#rowOf(depth, item.id), focus = true): void {
    this.#clear();
    if (!cascades(item) || !row) return;
    if (this.levels[depth]?.id !== item.id) this.levels = [...this.levels.slice(0, depth), { id: item.id, items: cascadeRows(item.items), row }];
    else this.close(depth + 1);
    if (focus) void tick().then(() => menuRows(this.panelAt(depth + 1))[0]?.focus({ preventScroll: true }));
  }

  /** Closes every submenu deeper than `depth`: 0 closes them all. */
  close(depth: number): void {
    if (this.levels.length > depth) this.levels = this.levels.slice(0, depth);
  }

  reset(): void {
    this.#clear();
    this.close(0);
  }

  /**
   * The keys a submenu answers: ArrowRight opens one from its row, ArrowLeft
   * and Escape close the last and go back to its row, and the arrows move
   * within the submenu holding the focus. True when the key was taken.
   */
  keydown(event: KeyboardEvent): boolean {
    const active = document.activeElement as HTMLElement | null;
    const depth = this.depthOf(active);
    const item = depth < 0 ? undefined : this.itemsAt(depth).find(entry => entry.id === active?.dataset['value']);
    if (event.key === 'ArrowRight' && cascades(item) && active) {
      event.preventDefault();
      this.open(depth, item, active, true);
      return true;
    }
    if ((event.key === 'Escape' || event.key === 'ArrowLeft') && this.levels.length > 0) {
      event.preventDefault();
      event.stopPropagation();
      // From a submenu holding the keys, its own level; from the menu under one opened by hover, the last.
      const back = Math.max(0, (event.key === 'ArrowLeft' && depth > 0 ? depth : this.levels.length) - 1);
      const row = this.levels[back]?.row;
      this.#clear();
      this.close(back);
      row?.focus({ preventScroll: true });
      return true;
    }
    if (depth <= 0) return false;
    if (event.key === 'Enter' || event.key === ' ') return true;
    // A long submenu scrolls: the row the keys reach comes into view.
    moveMenuFocus(event, menuRows(this.panelAt(depth)), false);
    return true;
  }

  #rowOf(depth: number, id: string): HTMLElement | null {
    return menuRows(this.panelAt(depth)).find(row => row.dataset['value'] === id) ?? null;
  }

  #clear(): void {
    if (this.#timer !== undefined) clearTimeout(this.#timer);
    this.#timer = undefined;
  }
}
