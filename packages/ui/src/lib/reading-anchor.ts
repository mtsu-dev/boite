import type { Message } from '@boite/contracts';
import { tick } from 'svelte';
import { rowOnScreen } from './history-gaps';
import type { ReadingPosition } from './store/reading-pages.svelte';
import type { SlotTotals } from './message-window';
import { isSlice } from './row-cost';
import { lastIndexById } from './thread-rows';
import type { TimelineRow } from './timeline-rows';

/**
 * The row at the top of the reader's view and how far its top is from the
 * list's. `message` is the message that row belongs to: a long message is cut
 * in several rows (`timeline-rows.ts`), and a saved position names the message
 * for the store and the core, with the row the offset is measured from.
 */
export interface RowAnchor { id: string; offset: number; message?: string }

/**
 * Where the reader is in a timeline, read from the rows on the page and put
 * back after what moves them: a measured height, a page prepended, a thread
 * opened again where it was left.
 */
export class ReadingAnchor {
  current: RowAnchor | undefined;
  /** A saved place is still being put back: nothing reads a new one until the reader moves. */
  restoring: boolean;
  /**
   * A page landed around the reader, who keeps the row read as it landed, to
   * the fraction of a pixel. The browser snaps every scroll to a whole pixel,
   * its own anchoring too: an anchor read again after each correction took
   * each snap's remainder in, and a landing moved the text 1.23 px on a phone.
   */
  held = false;
  /** Counts the moves of the reader: what waits for a page knows by it that they went on. */
  moves = 0;
  /** The rows on the page by id, kept by the list as it mounts them: an anchor is found without searching every node of the thread. */
  readonly nodes = new Map<string, HTMLElement>();
  #frame = 0;
  #dirty = false;

  get pending(): boolean { return this.#frame !== 0; }

  constructor(saved: ReadingPosition | undefined) {
    this.current = saved?.anchor ? { id: saved.anchor.row ?? saved.anchor.id, offset: saved.anchor.offset, message: saved.anchor.id } : undefined;
    this.restoring = Boolean(saved?.anchor && !saved.pinned);
  }

  /** Restore the saved heights and locate the reader within the current rows. */
  restore(saved: ReadingPosition | undefined, slots: SlotTotals<TimelineRow>, rows: TimelineRow[], order: string, revision: string | undefined): number {
    if (!saved) return 0;
    if (saved.slots && (saved.rows?.deref() === rows || revision && saved.revision === revision)) {
      slots.restore(saved.slots, rows, order);
    }
    const anchor = this.current;
    if (saved.pinned || !anchor) return saved.top;
    const at = rows.findIndex(row => row.id === anchor.id);
    return at < 0 ? saved.top : Math.max(0, (slots.totals(rows, order)[at] ?? 0) - anchor.offset);
  }

  /** Reads the anchor: the first row of `column`, whose children the rows are, that reaches the viewport. */
  remember(viewport: HTMLElement | undefined, column: HTMLElement | undefined, estimate?: HTMLElement): void {
    this.cancelPending();
    if (!viewport?.isConnected || !viewport.clientHeight || this.restoring || this.held || !column) return;
    const top = viewport.getBoundingClientRect().top;
    const start = estimate?.parentElement === column ? estimate : column.firstElementChild;
    for (let node = start; node; node = node.nextElementSibling) {
      const visible = visibleRow(node, top);
      if (!visible) continue;
      this.current = visible;
      // The slot uses estimated heights. Check back in case it put the first
      // visible row before the candidate. Spacers and gap rows cannot anchor.
      for (let previous = node.previousElementSibling; previous; previous = previous.previousElementSibling) {
        if (!(previous instanceof HTMLElement) || !previous.dataset['mid']) continue;
        const earlier = visibleRow(previous, top);
        if (!earlier) break;
        this.current = earlier;
      }
      return;
    }
  }

  /** Wait until scrolling pauses for an animation frame before reading layout. */
  schedule(remember: () => void): void {
    this.#dirty = true;
    if (this.#frame) return;
    const step = () => {
      if (this.#dirty) { this.#dirty = false; this.#frame = requestAnimationFrame(step); return; }
      this.#frame = 0;
      remember();
    };
    this.#frame = requestAnimationFrame(step);
  }

  cancelPending(): void {
    if (this.#frame) cancelAnimationFrame(this.#frame);
    this.#frame = 0;
    this.#dirty = false;
  }

  /** Remember the row and its offset for a cancelled Find, even if a jump unmounts the row. */
  bookmark(viewport: HTMLElement | undefined, topOf: (id: string) => number | undefined) {
    const row = viewport && rowOnScreen(viewport);
    const top = viewport?.scrollTop ?? 0;
    const message = row ? this.nodes.get(row.id)?.dataset['message'] ?? row.id : undefined;
    const restore = (view: HTMLElement): number => {
      const start = row && topOf(row.id);
      if (row && start != null) {
        this.hold({ ...row, message: message! });
        const drift = this.drift(view, row);
        view.scrollTop = drift === null ? start - row.offset : view.scrollTop + drift;
      } else {
        this.current = undefined;
        view.scrollTop = top;
      }
      return view.scrollTop;
    };
    return { message, restore };
  }

  /**
   * Takes the reader back to a bookmark with `land`, and again once `held` says their message had to be read again. It
   * then stands among rows never measured: it is kept in view while they take their height, unless the reader went on.
   */
  comingBack(land: () => void, held: (reading?: Promise<void>) => Promise<boolean>): (reading?: Promise<void>) => void {
    return (reading) => {
      land();
      const moved = this.moves;
      void held(reading).then(async readAgain => {
        if (!readAgain) return;
        await tick();
        if (this.moves !== moved) return;
        land();
        this.restoring = true;
      });
    };
  }

  /** Whether an answer of turn `turnId` is on screen. */
  shows(viewport: HTMLElement | undefined, turnId: string): boolean {
    if (!viewport) return false;
    const view = viewport.getBoundingClientRect();
    return [...this.nodes.values()].some(node => {
      if (node.dataset['turn'] !== turnId || node.dataset['role'] !== 'assistant') return false;
      const box = node.getBoundingClientRect();
      return box.bottom > view.top && box.top < view.bottom;
    });
  }

  /** Keeps `anchor` until the reader moves it (`release`). */
  hold(anchor: RowAnchor): void {
    this.current = anchor;
    this.held = true;
  }

  /** A scroll that took the held row more than 2 px away, or off the page, is the reader's: the anchor is read again. */
  release(viewport: HTMLElement): void {
    if (!this.held) return;
    const drift = this.current ? this.drift(viewport, this.current) : null;
    if (drift === null || Math.abs(drift) > 2) this.held = false;
  }

  /** How far `anchor`'s row sits from where it was read, null when it is not on the page. */
  drift(viewport: HTMLElement, anchor: RowAnchor): number | null {
    const node = this.nodes.get(anchor.id);
    if (!node?.isConnected) return null;
    return node.getBoundingClientRect().top - viewport.getBoundingClientRect().top - anchor.offset;
  }

  /**
   * What a reading position keeps: the message, which the store asks the core the page around, and the row that was on
   * top. A letter or a card stands in the `timeline` and is none of the core's `messages`: the nearest one above it is
   * named, or below it when it comes first.
   */
  saved(timeline: readonly Message[], messages: readonly Message[]): ReadingPosition['anchor'] {
    const anchor = this.current;
    if (!anchor) return undefined;
    const known = (id: string) => lastIndexById(messages, id) >= 0;
    let message: string | undefined = anchor.message ?? anchor.id;
    if (!known(message)) {
      const at = lastIndexById(timeline, message);
      if (at < 0) return undefined;
      message = (timeline.slice(0, at).findLast(row => known(row.id)) ?? timeline.slice(at + 1).find(row => known(row.id)))?.id;
      if (message === undefined) return undefined;
    }
    return { id: message, offset: anchor.offset, ...(message !== anchor.id ? { row: anchor.id } : {}) };
  }
}

/**
 * The rows the window brings in, weighed in the frame that draws them. Weighed
 * a frame later, an estimate off by screens had already thrown a reader who
 * left the bottom of a long answer elsewhere in it. A slice skipped off screen
 * stands for its estimate, exactly.
 */
export class EnteringRows {
  #ids: string[] = [];

  constructor(private readonly heights: ReadonlyMap<string, number>, private readonly nodes: ReadonlyMap<string, HTMLElement>) {}

  /** Before the page draws `rows`: whether one of them was never measured. */
  before(rows: readonly TimelineRow[]): boolean {
    this.#ids = rows.filter(row => !row.gap && !isSlice(row) && !this.heights.has(row.id)).map(row => row.id);
    return this.#ids.length > 0;
  }

  /** Once drawn: their boxes, as the list's observer reports them. */
  boxes(): ResizeObserverEntry[] {
    const boxes = this.#ids.flatMap(id => {
      const target = this.nodes.get(id), blockSize = target?.getBoundingClientRect().height;
      return blockSize ? [{ target, borderBoxSize: [{ blockSize }] } as unknown as ResizeObserverEntry] : [];
    });
    this.#ids = [];
    return boxes;
  }
}

function visibleRow(node: Element, top: number): RowAnchor | undefined {
  if (!(node instanceof HTMLElement)) return undefined;
  const id = node.dataset['mid'];
  if (!id) return undefined;
  const box = node.getBoundingClientRect();
  if (box.bottom > top) return { id, offset: box.top - top, message: node.dataset['message'] ?? id };
  return undefined;
}
