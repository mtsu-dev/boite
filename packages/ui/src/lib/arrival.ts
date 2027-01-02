import { getContext, setContext } from 'svelte';
import { glides } from './motion';

/**
 * Grows an element that just got taller from the height it had, its content
 * fading in with it, over `--motion-duration`: a decision at the end of the timeline
 * and its content move as one piece, with no frame drawn at the
 * final size before the content is there. Reduced motion shows it at once.
 */
export function growFrom(element: HTMLElement, from: number): void {
  const to = element.getBoundingClientRect().height;
  if (to - from < 1) return;
  move(element, [{ height: `${from}px`, opacity: from > 0 ? 1 : 0, overflow: 'hidden' }, { height: `${to}px`, opacity: 1, overflow: 'hidden' }]);
}

/** One move of an element: `--motion-duration` on `--motion-curve`, nothing under reduced motion. */
export function move(element: HTMLElement, frames: Keyframe[]): void {
  if (!glides() || typeof element.animate !== 'function') return;
  const style = getComputedStyle(element);
  const token = style.getPropertyValue('--motion-duration').trim();
  const duration = parseFloat(token) * (token.endsWith('ms') ? 1 : 1000) || 0;
  if (duration <= 0) return;
  element.animate(frames, { duration, easing: style.getPropertyValue('--motion-curve').trim() || 'ease-out' });
}

const KEY = Symbol('conversation-drawn');

/** `ChatView` says whether the conversation it shows was drawn before what mounts in it now. */
export function provideDrawn(drawn: () => boolean): void {
  setContext(KEY, drawn);
}

/**
 * An attachment for a decision that mounts with its content: it grows in from nothing. One that waited as its
 * conversation opened is part of the first picture: growing, it came last and moved what the reader had begun.
 */
export function arrival(): (element: HTMLElement) => void {
  const drawn = getContext<(() => boolean) | undefined>(KEY);
  return element => { if (drawn?.() ?? true) growFrom(element, 0); };
}

