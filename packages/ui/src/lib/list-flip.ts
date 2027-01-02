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
 * A slide caught by another change goes on from where the eye is, in the time it had left: started over each time, a
 * list that changes faster than a slide lasts would hold every row where it came in, one over the other.
 *
 * Places are read in the list's content, scroll included, so a scroll between the two reads is no move.
 */
export class ListFlip {
  #before = new Map<string, Place>();
  #running = new Map<Animation, { key: string; until: number }>();
  /** When the slide each row was caught in ends. */
  #until = new Map<string, number>();

  measure(root: HTMLElement | undefined): void {
    const now = performance.now();
    this.#until.clear();
    // A page too busy to draw never starts a slide, whose time is over all the same: the row is where it belongs.
    for (const [animation, { key, until }] of this.#running) {
      if (until <= now) animation.cancel();
      else this.#until.set(key, until);
    }
    this.#before = root && glides() ? this.#places(root) : new Map();
    // Read with any slide still running, so the next one starts where the eye is; then let it go.
    for (const animation of this.#running.keys()) animation.cancel();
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
    const moves: { key: string; element: HTMLElement; frames: Keyframe[] }[] = [];
    for (const element of elements) {
      const key = keyOf(element);
      if (seen.has(key)) continue;
      seen.add(key);
      const now = after.get(key)!;
      const was = before.get(key);
      if (!was) {
        // New here, unless its card is new too: that card fades for both.
        if (now.card === null || before.has(now.card)) moves.push({ key, element, frames: [{ opacity: 0 }, { opacity: 1 }] });
        continue;
      }
      const delta = was.top - now.top - (now.card === null ? 0 : shift.get(now.card) ?? 0);
      if (Math.abs(delta) >= 1) moves.push({ key, element, frames: [{ transform: `translateY(${delta}px)` }, { transform: 'none' }] });
    }
    if (moves.length === 0) return;
    const timing = duration(root);
    if (timing.duration <= 1) return;
    const now = performance.now();
    for (const { key, element, frames } of moves) {
      const until = this.#until.get(key) ?? now + timing.duration;
      if (until - now > 1) this.#run(element.animate(frames, { ...timing, duration: until - now }), key, until);
    }
  }

  #run(animation: Animation, key: string, until: number): void {
    // From now, not from the first frame the browser finds time to draw: a busy list would cancel each slide before it began.
    animation.startTime = document.timeline?.currentTime ?? null;
    this.#running.set(animation, { key, until });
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
