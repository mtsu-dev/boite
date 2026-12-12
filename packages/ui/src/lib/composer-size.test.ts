import { expect, test } from 'vitest';
import { addedOnly, growHeight } from './composer-size';

/** A textarea whose layout numbers are given: every height write is recorded, `auto` included. */
function box(scrollHeight: number, clientHeight: number): { box: HTMLTextAreaElement; writes: string[] } {
  const element = document.createElement('textarea');
  element.style.lineHeight = '20px';
  const writes: string[] = [];
  Object.defineProperty(element, 'scrollHeight', { get: () => scrollHeight });
  Object.defineProperty(element, 'clientHeight', { get: () => clientHeight });
  Object.defineProperty(element, 'offsetHeight', { get: () => clientHeight });
  const style = element.style;
  const set = Object.getOwnPropertyDescriptor(CSSStyleDeclaration.prototype, 'height')?.set;
  Object.defineProperty(style, 'height', { configurable: true, get: () => writes.at(-1) ?? '', set: (value: string) => { writes.push(value); set?.call(style, value); } });
  return { box: element, writes };
}

test('a key that only adds text to a box it still fits writes no height, so the page is not laid out again', () => {
  const fits = box(40, 40);
  growHeight(fits.box, 8);
  expect(fits.writes).toEqual([]);
});

test('text that no longer fits grows the box, up to its cap, after which the box scrolls', () => {
  const over = box(60, 40);
  growHeight(over.box, 8);
  expect(over.writes).toEqual(['auto', '60px']);
  const capped = box(400, 176);
  growHeight(capped.box, 8);
  expect(capped.writes).toEqual([]);
});

test('only an edit that added characters and removed none counts as growing', () => {
  expect(addedOnly('the quick', 'the quick b')).toBe(true);
  expect(addedOnly('the quick', 'the q!uick')).toBe(true);
  expect(addedOnly('the quick', 'the quick\n')).toBe(true);
  expect(addedOnly('the quick', 'the quic')).toBe(false);
  expect(addedOnly('the quick', 'the brown fox')).toBe(false);
  expect(addedOnly('the quick', 'the quick')).toBe(false);
  expect(addedOnly('', 'a')).toBe(true);
});
