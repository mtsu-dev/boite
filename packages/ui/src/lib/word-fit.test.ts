import { expect, test, vi } from 'vitest';
import { lineCount, wordCut, wordFit } from './word-fit';

// One unit per character: widths a test can count.
const measure = (text: string): number => text.length;

test('a title too long for its line ends on a whole word, never inside one', () => {
  const title = 'Add CSV import to the contacts page';
  expect(wordCut(title, 40, 1, measure)).toBe(title);
  // The browser's own cut read "Add CSV import to the contacts p".
  expect(wordCut(title, 32, 1, measure)).toBe('Add CSV import to the contacts\u2026');
  expect(wordCut(title, 12, 1, measure)).toBe('Add CSV\u2026');
  // Punctuation does not hang before the ellipsis.
  expect(wordCut('Fix it, then ship the build', 12, 1, measure)).toBe('Fix it\u2026');
  // A first word wider than the line is left whole for the CSS ellipsis.
  expect(wordCut('Supercalifragilistic word', 8, 1, measure)).toBe('Supercalifragilistic word');
});

test('a word too wide for any line is cut inside, so a row never reads only its agent prefix', () => {
  // Three rows read "Echo..." alike.
  expect(wordCut('Echo: Averylongunbrokenpromptwithoutspaces', 20, 1, measure)).toBe('Echo: Averylongunbr\u2026');
  // 48 emoji are one word: cut between two of them, never inside one.
  const emoji = '\u{1F600}'.repeat(48);
  expect(wordCut(`Echo: ${emoji}`, 20, 1, measure)).toBe(`Echo: ${'\u{1F600}'.repeat(6)}\u2026`);
  // A next word that fits a line alone still moves whole behind the ellipsis.
  expect(wordCut('Echo: payload number eleven', 12, 1, measure)).toBe('Echo\u2026');
});

test('a clamped title fills its lines before the cut', () => {
  const title = 'Rework the onboarding flow so a new user sees the first project';
  expect(lineCount(title, 30, measure)).toBe(3);
  const cut = wordCut(title, 30, 2, measure);
  expect(lineCount(cut, 30, measure)).toBeLessThanOrEqual(2);
  expect(cut).toBe('Rework the onboarding flow so a new user sees the first\u2026');
  // A word longer than a line breaks inside it, the way overflow-wrap does.
  expect(lineCount('a verylongwordthatbreaks', 10, measure)).toBe(4);
});

test('a title of one endless word is cut by measuring a line of it, not the whole word at every step', () => {
  let read = 0;
  const counted = (text: string): number => { read += text.length; return text.length; };
  // A 2,000-character word measured 48 million characters, and a 22,000 one never let the page show.
  for (const word of ['x'.repeat(22_000), `${'-'.repeat(22_000)}x`]) {
    expect(wordCut(`Echo: ${word}`, 20, 1, counted)).toBe(`Echo: ${word.slice(0, 13)}\u2026`);
    expect(wordCut(word, 20, 2, counted)).toBe(word);
  }
  expect(read).toBeLessThan(200_000);
  // The lines of a word broken inside are still all counted.
  expect(lineCount('x'.repeat(1005), 10, measure)).toBe(101);
});

test('wordFit.update writes new text immediately without waiting for an animation frame', () => {
  const node = document.createElement('span');
  document.body.append(node);
  const action = wordFit(node, 'Waiting on 2 subagents');
  try {
    expect(node.textContent).toBe('Waiting on 2 subagents');
    action.update('Waiting on 3 subagents and workflows');
    expect(node.textContent).toBe('Waiting on 3 subagents and workflows');
  } finally {
    action.destroy();
    node.remove();
  }
});

test('a cut one-line label shows one ellipsis: its own steps aside until the text is whole again', async () => {
  let observed: ResizeObserverCallback = () => {};
  vi.stubGlobal('ResizeObserver', class { constructor(callback: ResizeObserverCallback) { observed = callback; } observe() {} unobserve() {} disconnect() {} });
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ font: '', measureText: (text: string) => ({ width: text.length * 10 }) } as unknown as never);
  vi.resetModules();
  const { wordFit: fit } = await import('./word-fit');
  const node = document.createElement('span');
  node.style.whiteSpace = 'nowrap';
  document.body.append(node);
  let room = 120;
  Object.defineProperties(node, { clientWidth: { get: () => room }, scrollWidth: { get: () => 180 } });
  const seen = () => observed([{ target: node, contentRect: { width: room } } as unknown as ResizeObserverEntry], {} as ResizeObserver);
  const label = fit(node, 'Echo: a long title');
  seen();
  expect(node.querySelector('.word-fit-shown')?.textContent).toBe('Echo: a\u2026');
  expect(node.style.textOverflow).toBe('clip');
  room = 200;
  seen();
  expect(node.textContent).toBe('Echo: a long title');
  expect(node.style.textOverflow).toBe('');
  label.destroy();
  node.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
