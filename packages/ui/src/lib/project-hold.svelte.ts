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
   * A change of `shape` (the pins) is the user's own and applies at once.
   */
  order<T>(list: string, live: T[], keyOf: (row: T) => string, shape = ''): T[] {
    const drawn = this.#rows.get(list);
    if (!this.held || drawn?.shape !== shape) {
      this.#rows.set(list, { shape, keys: live.map(keyOf) });
      return live;
    }
    const rows = new Map(live.map(row => [keyOf(row), row] as const));
    const known = new Set(drawn.keys);
    const held: T[] = drawn.keys.flatMap(key => rows.has(key) ? [rows.get(key) as T] : []);
    live.forEach((row, index) => { if (!known.has(keyOf(row))) held.splice(Math.min(index, held.length), 0, row); });
    return held;
  }

  /** The rows a card showed above its quiet fold when last drawn without the hold, or null when not held. */
  #shown = new Map<string, Set<string>>();
  shown(list: string): ReadonlySet<string> | null {
    return this.held ? this.#shown.get(list) ?? null : null;
  }
  /** Records the rows shown above the fold, unless held: the held set is the one `shown` keeps answering. */
  drew(list: string, keys: string[]): void {
    if (!this.held) this.#shown.set(list, new Set(keys));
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
