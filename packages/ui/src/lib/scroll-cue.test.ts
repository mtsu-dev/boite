import { expect, test, vi } from 'vitest';
import { moreBelow } from './scroll-cue';
import { stripOverflows } from './strip-overflow';
import { PromptObserver } from '../test/resize-observer';

/** A scroller of `client` px showing `scrollTop`, over `content` px. */
function scroller(client: number, content: number): HTMLElement {
  const node = document.createElement('div');
  Object.defineProperty(node, 'clientHeight', { get: () => client });
  Object.defineProperty(node, 'scrollHeight', { get: () => content });
  document.body.append(node);
  return node;
}

test('a scroller says it holds more below its fold until it is scrolled to its end', () => {
  vi.stubGlobal('ResizeObserver', PromptObserver);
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

test('the chevrons come when the tabs overflow and go once the tabs fit without them', () => {
  // 480 px of tabs in 470 px: overflow, the chevrons (2 x 26 px and gaps, 56 px) appear.
  expect(stripOverflows(480, 470, 56, false)).toBe(true);
  // The panel grows by 30 px: 444 px beside the chevrons, 500 px without them.
  // The tabs fit in 500, so the chevrons go; the narrowed box alone said 36 px of overflow.
  expect(stripOverflows(480, 444, 56, true)).toBe(false);
  // Still too wide once the chevrons are gone: they stay.
  expect(stripOverflows(520, 444, 56, true)).toBe(true);
  // A pixel of rounding is no overflow.
  expect(stripOverflows(471, 470, 56, false)).toBe(false);
});
