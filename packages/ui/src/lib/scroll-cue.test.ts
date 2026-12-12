import { expect, test } from 'vitest';
import { moreBelow } from './scroll-cue';

/** A scroller of `client` px showing `scrollTop`, over `content` px. */
function scroller(client: number, content: number): HTMLElement {
  const node = document.createElement('div');
  Object.defineProperty(node, 'clientHeight', { get: () => client });
  Object.defineProperty(node, 'scrollHeight', { get: () => content });
  document.body.append(node);
  return node;
}

test('a scroller says it holds more below its fold until it is scrolled to its end', () => {
  const node = scroller(300, 900);
  const stop = moreBelow(node);
  expect(node.hasAttribute('data-more-below')).toBe(true);
  node.scrollTop = 600;
  node.dispatchEvent(new Event('scroll'));
  expect(node.hasAttribute('data-more-below')).toBe(false);
  node.scrollTop = 100;
  node.dispatchEvent(new Event('scroll'));
  expect(node.hasAttribute('data-more-below')).toBe(true);
  stop();
  expect(node.hasAttribute('data-more-below')).toBe(false);
  // What fits shows no cue.
  const short = scroller(300, 300);
  moreBelow(short);
  expect(short.hasAttribute('data-more-below')).toBe(false);
  node.remove(); short.remove();
});
