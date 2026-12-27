import type { ProjectSection } from './project-thread-view.svelte';
import { projectKey, type ProjectEntry } from './project-view.svelte';

type Sections = Record<ProjectSection, ProjectEntry[]>;
const SECTIONS: readonly ProjectSection[] = ['working', 'open', 'paused', 'idle'];

/**
 * Keeps the Projects view's cards where they are drawn while the mouse is over the list. A turn ending, a new
 * conversation or the last one archived moves a project to another section or up the recent order; under the pointer
 * that move takes away the project the user was reaching for. The list settles once the pointer leaves it.
 *
 * Only the cards' places are held: each card still draws its live rows, a project removed or archived leaves at once,
 * and one new to the list joins the end of its section. A change of the list's `shape` (the order, a grouping, the
 * machine filter, a project moved by hand) is the user's own and applies at once. A touch holds nothing: a phone has
 * no pointer resting on the list, only a finger that scrolls or taps.
 */
export class ProjectHold {
  /** The mouse or pen is over the list or a menu (`follow`). */
  held = $state(false);
  /** The sections as last drawn without the hold, by project key. Not state: `apply` reads it inside a derivation. */
  #drawn: { shape: string; keys: Record<ProjectSection, string[]> } | null = null;

  apply(live: Sections, shape: string): Sections {
    if (!this.held || this.#drawn?.shape !== shape) {
      this.#drawn = { shape, keys: Object.fromEntries(SECTIONS.map(section => [section, live[section].map(projectKey)])) as Record<ProjectSection, string[]> };
      return live;
    }
    const entries = new Map(SECTIONS.flatMap(section => live[section].map(entry => [projectKey(entry), entry] as const)));
    const placed = new Set<string>();
    const held = Object.fromEntries(SECTIONS.map(section => [section, this.#drawn!.keys[section].flatMap(key => {
      const entry = entries.get(key);
      if (!entry) return [];
      placed.add(key);
      return [entry];
    })])) as Sections;
    for (const section of SECTIONS) for (const entry of live[section]) if (!placed.has(projectKey(entry))) held[section].push(entry);
    return held;
  }

  /** Each list of rows as last drawn without the hold, by list name. */
  #rows = new Map<string, { shape: string; keys: string[] }>();

  /**
   * A card's rows in the order last drawn, while held: a click that reads or opens a conversation changes its rank,
   * and the row stays put until the pointer leaves. A row that left the list goes; a new one takes its live index.
   * A change of `shape` (the pins) is the user's own and applies at once. `last` sends new rows to the end, in the
   * order they came, where they push none of the others, and one that comes back is new (Activity).
   */
  order<T>(list: string, live: T[], keyOf: (row: T) => string, shape = '', last = false): T[] {
    const drawn = this.#rows.get(list);
    if (!this.held || drawn?.shape !== shape) {
      this.#rows.set(list, { shape, keys: live.map(keyOf) });
      return live;
    }
    const rows = new Map(live.map(row => [keyOf(row), row] as const));
    const known = new Set(drawn.keys);
    if (last) drawn.keys = [...drawn.keys.filter(key => rows.has(key)), ...[...rows.keys()].filter(key => !known.has(key))];
    if (last) return drawn.keys.map(key => rows.get(key) as T);
    const held: T[] = drawn.keys.flatMap(key => rows.has(key) ? [rows.get(key) as T] : []);
    live.forEach((row, index) => { if (!known.has(keyOf(row))) held.splice(Math.min(index, held.length), 0, row); });
    return held;
  }

  /** Which of a card's lists (working, the rest) each row was last drawn in without the hold, by list name. */
  #groups = new Map<string, { shape: string; lists: Record<string, ReadonlySet<string>> }>();

  /**
   * A card's lists, each row in the one it was drawn in while held: a turn that ends or starts moves a row between the
   * working rows and the others, and that move waits for the pointer to leave too. A row new to the card goes where it
   * lives; a change of `shape` (the pins, the working grouping) applies at once.
   */
  groups<K extends string, T>(list: string, rows: readonly T[], live: Record<K, T[]>, keyOf: (row: T) => string, shape = ''): Record<K, T[]> {
    const drawn = this.#groups.get(list);
    const names = Object.keys(live) as K[];
    if (!this.held || drawn?.shape !== shape) {
      this.#groups.set(list, { shape, lists: Object.fromEntries(names.map(name => [name, new Set(live[name].map(keyOf))])) });
      return live;
    }
    const known = new Set(names.flatMap(name => [...drawn.lists[name] ?? []]));
    return Object.fromEntries(names.map(name => {
      const was = drawn.lists[name] ?? new Set<string>();
      const now = new Set(live[name].map(keyOf));
      return [name, rows.filter(row => known.has(keyOf(row)) ? was.has(keyOf(row)) : now.has(keyOf(row)))];
    })) as Record<K, T[]>;
  }

  /** The rows a card showed above its quiet fold and all the rows it had, as last drawn without the hold. */
  #folds = new Map<string, { shown: ReadonlySet<string>; known: ReadonlySet<string> }>();

  /**
   * A card's quiet fold as `live` folds it, or, while held, exactly the rows drawn above it then: a quiet row that
   * starts working, or one read by a click, stays where it is, and the fold neither opens nor grows. A row new to the
   * card shows.
   */
  fold<T>(list: string, rows: readonly T[], keyOf: (row: T) => string, live: () => { shown: T[]; folded: T[] }): { shown: T[]; folded: T[] } {
    const drawn = this.#folds.get(list);
    if (!this.held || !drawn) {
      const fold = live();
      this.#folds.set(list, { shown: new Set(fold.shown.map(keyOf)), known: new Set(rows.map(keyOf)) });
      return fold;
    }
    const shown: T[] = [], folded: T[] = [];
    for (const row of rows) (drawn.shown.has(keyOf(row)) || !drawn.known.has(keyOf(row)) ? shown : folded).push(row);
    return { shown, folded };
  }

  /**
   * Holds while the mouse is over `list` or over a menu, opened from a card or its rows to archive, finish or start a
   * conversation and drawn outside the list. Leaving the window or its focus lets go. Returns the cleanup.
   */
  follow(list: HTMLElement): () => void {
    const move = (event: PointerEvent) => {
      if (event.pointerType === 'touch') return;
      const target = event.target instanceof Element ? event.target : null;
      this.held = target !== null && (list.contains(target) || target.closest(MENUS) !== null);
    };
    const leave = () => { this.held = false; };
    const root = list.ownerDocument.documentElement;
    const view = list.ownerDocument.defaultView;
    list.ownerDocument.addEventListener('pointermove', move, { passive: true });
    root.addEventListener('pointerleave', leave);
    view?.addEventListener('blur', leave);
    return () => {
      list.ownerDocument.removeEventListener('pointermove', move);
      root.removeEventListener('pointerleave', leave);
      view?.removeEventListener('blur', leave);
      leave();
    };
  }
}

const MENUS = '[data-testid=context-menu], [role=menu]';
