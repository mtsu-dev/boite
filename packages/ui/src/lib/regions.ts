/*
 * The window's areas for F6 and Shift+F6: each root carries `data-region`,
 * and this list says their order and which element of each takes the keyboard.
 */

import { focusComposer } from './focus';

export const REGIONS = ['sidebar', 'conversation', 'composer', 'panel', 'tour'] as const;
export type Region = (typeof REGIONS)[number];

/** A root on screen: drawn, not folded away, not hidden from the keyboard. */
function shown(root: HTMLElement): boolean {
  return !root.closest('[hidden], [inert], [aria-hidden=true]') && root.checkVisibility?.() !== false;
}

function rootOf(region: Region): HTMLElement | null {
  return [...document.querySelectorAll<HTMLElement>(`[data-region=${region}]`)].find(shown) ?? null;
}

/** Lends a focus to an element that has none, so a script may put the keyboard there. */
export function reachable(element: HTMLElement | null | undefined): HTMLElement | null {
  if (!element) return null;
  if (element.tabIndex < 0 && !element.hasAttribute('tabindex')) element.tabIndex = -1;
  return element;
}

/** The element of a region the keyboard lands on: the open row, the last message, the message box, the active tab. */
function landing(region: Region, root: HTMLElement): HTMLElement | null {
  switch (region) {
    case 'sidebar': {
      return root.querySelector<HTMLElement>('[data-testid=thread-row][aria-current=page]')
        ?? root.querySelector<HTMLElement>('[data-testid=thread-row], [data-testid=project-row]');
    }
    case 'conversation':
      return reachable([...root.querySelectorAll<HTMLElement>('[data-testid=message]')].at(-1) ?? root.querySelector<HTMLElement>('[data-testid=timeline]'));
    case 'composer':
      return root.querySelector<HTMLElement>('[data-testid=composer-input]') ?? root;
    case 'panel':
      return root.querySelector<HTMLElement>('[role=tab][aria-selected=true]') ?? root.querySelector<HTMLElement>('[role=tab], button');
    case 'tour':
      return root.querySelector<HTMLElement>('[data-testid=onboarding-next]') ?? root;
  }
}

/** The region holding the keyboard now, or null when it sits outside every one. */
export function currentRegion(): Region | null {
  const at = document.activeElement?.closest<HTMLElement>('[data-region]')?.dataset.region;
  return (REGIONS as readonly string[]).includes(at ?? '') ? (at as Region) : null;
}

/**
 * Moves the keyboard to the next region on screen (`step` 1) or the previous
 * (-1), round the list. From outside every region, the first or the last.
 */
export function stepRegion(step: 1 | -1): Region | null {
  const present = REGIONS.filter(region => rootOf(region) !== null);
  if (present.length === 0) return null;
  const here = currentRegion();
  const from = here === null ? (step === 1 ? -1 : present.length) : present.indexOf(here);
  for (let index = 1; index <= present.length; index++) {
    const region = present[(from + index * step + present.length * 2) % present.length]!;
    if (region === here && present.length > 1) continue;
    if (focusRegion(region)) return region;
  }
  return null;
}

/** Puts the keyboard in one region, false when it is not on screen or took nothing. */
export function focusRegion(region: Region): boolean {
  if (region === 'composer') return focusComposer({ typing: true });
  const root = rootOf(region);
  const target = root && (landing(region, root) ?? reachable(root));
  if (!target) return false;
  target.focus({ preventScroll: region !== 'conversation' });
  if (region === 'conversation') target.scrollIntoView?.({ block: 'nearest' });
  return document.activeElement === target;
}
