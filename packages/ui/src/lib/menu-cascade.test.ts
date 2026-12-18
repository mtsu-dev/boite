import { expect, test } from 'vitest';
import { cascadeLeft } from './menu-cascade.svelte';

const GAP = 2;
const MARGIN = 6;
const at = (left: number, width: number) => ({ left, right: left + width });
const overlaps = (a: { left: number; right: number }, b: { left: number; right: number }) => a.left < b.right && b.left < a.right;

test('a first submenu opens right of its menu, and left of it when the window ends first', () => {
  expect(cascadeLeft(at(100, 300), undefined, 200, 1280, GAP, MARGIN)).toBe(402);
  expect(cascadeLeft(at(900, 300), undefined, 200, 1280, GAP, MARGIN)).toBe(698);
});

test('a submenu hanging from a panel that opened left opens left again, never over the menu behind that panel', () => {
  // The header menu sits at the right edge; its group panel flipped left of it.
  const menu = at(1000, 270);
  const group = at(1000 - GAP - 240, 240);
  const list = cascadeLeft(group, menu, 220, 1280, GAP, MARGIN);
  expect(list).toBe(group.left - 220 - GAP);
  expect(overlaps(at(list, 220), menu)).toBe(false);
  // A deeper one hanging right keeps right too, even with room on the left.
  expect(cascadeLeft(at(400, 200), at(100, 298), 200, 1280, GAP, MARGIN)).toBe(602);
});

test('with no room on its side a submenu stays in the window, over its parent rather than the menu behind it', () => {
  const menu = at(342, 270);
  const group = at(100, 240);
  const list = cascadeLeft(group, menu, 220, 1280, GAP, MARGIN);
  expect(list).toBe(MARGIN);
  expect(overlaps(at(list, 220), menu)).toBe(false);
  expect(cascadeLeft(at(40, 300), undefined, 320, 400, GAP, MARGIN)).toBe(MARGIN);
});
