import { glides } from './motion';

/** What moves: a project's card, and a row of any windowed list (WindowList.svelte) inside it or on its own. */
const CARD = 'section[data-project-key]';
const ITEMS = `${CARD}, [data-window-key]`;

type Place = { top: number; card: string | null };

function keyOf(element: HTMLElement): string {
  return element.dataset['projectKey'] !== undefined ? `card:${element.dataset['projectKey']}` : `row:${element.dataset['windowKey']}`;
}

/** The card a row sits in, by key; null for a card or a row outside any card. */
function cardOf(element: HTMLElement): string | null {
  if (element.matches(CARD)) return null;
  const card = element.parentElement?.closest<HTMLElement>(CARD);
  return card ? keyOf(card) : null;
}

function duration(element: HTMLElement): { duration: number; easing: string } {
  const style = getComputedStyle(element);
  const token = style.getPropertyValue('--dur-3').trim();
  return {
    duration: parseFloat(token) * (token.endsWith('ms') ? 1 : 1000) || 0,
    easing: style.getPropertyValue('--ease-out-quint').trim() || 'ease-out'
  };
}

/**
 * Slides a list's cards and rows from where they were to where a reorder put them, across sections: a project that
 * moves up the recent order or to the Inactive fold, a row that changes rank. `measure` reads every place before the
 * DOM changes, `play` after; a row inside a card that moved slides only by its own share, so nothing moves twice.
 * A card or row new to the list fades in; the first draw and reduced motion move nothing.
 *
 * Places are read in the list's content, scroll included, so a scroll between the two reads is no move.
 */
export class ListFlip {
  #before = new Map<string, Place>();
  #running = new Set<Animation>();

  measure(root: HTMLElement | undefined): void {
    this.#before = root && glides() ? this.#places(root) : new Map();
    // Read with any slide still running, so the next one starts where the eye is; then let it go.
    for (const animation of this.#running) animation.cancel();
    this.#running.clear();
  }

  play(root: HTMLElement | undefined): void {
    const before = this.#before;
    this.#before = new Map();
    if (!root || before.size === 0 || !glides()) return;
    const elements = [...root.querySelectorAll<HTMLElement>(ITEMS)];
    if (elements.length === 0 || typeof elements[0]!.animate !== 'function') return;
    const after = this.#places(root, elements);
    const shift = new Map<string, number>();
    for (const [key, place] of after) {
      if (place.card === null && before.has(key)) shift.set(key, before.get(key)!.top - place.top);
    }
    const seen = new Set<string>();
    const moves: { element: HTMLElement; frames: Keyframe[] }[] = [];
    for (const element of elements) {
      const key = keyOf(element);
      if (seen.has(key)) continue;
      seen.add(key);
      const now = after.get(key)!;
      const was = before.get(key);
      if (!was) {
        // New here, unless its card is new too: that card fades for both.
        if (now.card === null || before.has(now.card)) moves.push({ element, frames: [{ opacity: 0 }, { opacity: 1 }] });
        continue;
      }
      const delta = was.top - now.top - (now.card === null ? 0 : shift.get(now.card) ?? 0);
      if (Math.abs(delta) >= 1) moves.push({ element, frames: [{ transform: `translateY(${delta}px)` }, { transform: 'none' }] });
    }
    if (moves.length === 0) return;
    const timing = duration(root);
    if (timing.duration <= 1) return;
    for (const move of moves) this.#run(move.element.animate(move.frames, timing));
  }

  #run(animation: Animation): void {
    this.#running.add(animation);
    animation.onfinish = () => this.#running.delete(animation);
  }

  #places(root: HTMLElement, elements = [...root.querySelectorAll<HTMLElement>(ITEMS)]): Map<string, Place> {
    const origin = root.getBoundingClientRect().top - root.scrollTop;
    const places = new Map<string, Place>();
    for (const element of elements) {
      const key = keyOf(element);
      // A row shown twice (a card's list and Recent's are never drawn together) keeps its first place.
      if (!places.has(key)) places.set(key, { top: element.getBoundingClientRect().top - origin, card: cardOf(element) });
    }
    return places;
  }
}
