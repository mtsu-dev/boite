import { tick } from 'svelte';

/** The engine anchors a scrolled list itself, as Chromium does. WebKit does not: there the list is moved by hand. */
export const anchoring = typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('overflow-anchor', 'none');

const frame = () => new Promise<void>(resolve => requestAnimationFrame(() => resolve()));

/**
 * A block at the head of a scrolled list whose height changes on its own, as the sidebar's Mochis category does when a
 * turn ends or starts and a card folds away or comes out (SidebarMochis.svelte). Once the list shows what follows the
 * block, that stays where it is on screen and the block's part above the change moves instead, as WindowList.svelte
 * keeps its rows on screen when one above them changes. A list at its top keeps its offset: there is nothing above to
 * move.
 *
 * The engine's scroll anchoring holds the first element on screen, which is the block's own while it shows, and lets
 * all below the change move. So while what follows shows, the block leaves anchoring to it (`overflow-anchor: none`).
 * An engine without anchoring gets the change put into the scroll position by hand.
 *
 * What the user does in the block opens under the hand, as anchoring on its own content does: `hold`, called before
 * that change is drawn, gives anchoring back to the block until the change and the transitions it starts are laid out.
 */
export class SteadyAfter {
  readonly #scroller: (block: HTMLElement) => HTMLElement | null;
  #block: HTMLElement | null = null;
  #list: HTMLElement | null = null;
  /** The user's changes not laid out yet. */
  #holds = 0;
  #height: number | null = null;

  /** `scroller` finds the list the block heads. */
  constructor(scroller: (block: HTMLElement) => HTMLElement | null) {
    this.#scroller = scroller;
  }

  /** The block's action. */
  track = (block: HTMLElement) => {
    const list = this.#scroller(block);
    if (!list || typeof ResizeObserver === 'undefined') return {};
    this.#block = block;
    this.#list = list;
    const place = () => this.#place();
    // The first report is the block's size as it mounts.
    const sizes = new ResizeObserver((entries) => {
      if (entries.some(entry => entry.target === block)) this.#resized();
      place();
    });
    sizes.observe(block);
    sizes.observe(list);
    list.addEventListener('scroll', place, { passive: true });
    return {
      destroy: () => {
        sizes.disconnect();
        list.removeEventListener('scroll', place);
        block.style.overflowAnchor = '';
        this.#block = this.#list = null;
        this.#height = null;
      }
    };
  };

  /** Before a change the user made in the block is drawn: it opens under the hand. */
  hold(): void {
    if (!this.#block) return;
    this.#holds += 1;
    this.#place();
    void this.#laidOut().finally(() => {
      this.#holds -= 1;
      this.#place();
    });
  }

  /**
   * The change drawn, the transitions it started run out, and their last frame laid out and measured. They are asked
   * for once the change was painted: asked sooner, the page worked out its styles in the middle of the change, which
   * may be a whole conversation arriving.
   */
  async #laidOut(): Promise<void> {
    await tick();
    await frame();
    await frame();
    const transitions = this.#block?.getAnimations?.({ subtree: true }).filter(animation => animation instanceof CSSTransition) ?? [];
    if (!transitions.length) return;
    await Promise.allSettled(transitions.map(animation => animation.finished));
    await frame();
    await frame();
  }

  /** The bottom of the list's visible part, on screen. */
  #bottom(list: HTMLElement): number {
    return list.getBoundingClientRect().top + list.clientTop + list.clientHeight;
  }

  /** Out of anchoring while what follows it shows, unless a change the user made is being laid out. */
  #place(): void {
    const block = this.#block, list = this.#list;
    if (!anchoring || !block || !list) return;
    const out = this.#holds === 0 && block.getBoundingClientRect().bottom < this.#bottom(list);
    if (out !== (block.style.overflowAnchor === 'none')) block.style.overflowAnchor = out ? 'none' : '';
  }

  /** Without anchoring, what follows the block, if it shows, takes the block's change back through the scroll position. */
  #resized(): void {
    const block = this.#block, list = this.#list;
    if (!block || !list) return;
    const box = block.getBoundingClientRect();
    const grew = this.#height === null ? 0 : box.height - this.#height;
    this.#height = box.height;
    if (anchoring || grew === 0 || this.#holds > 0 || list.scrollTop <= 0) return;
    if (box.bottom - grew < this.#bottom(list)) list.scrollTop += grew;
  }
}
