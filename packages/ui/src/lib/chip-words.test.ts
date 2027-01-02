import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { PromptObserver } from '../test/resize-observer';
import { CHIPS_BARE, CHIPS_SNUG, CHIPS_TIGHT, fitChipWords } from './chip-words';

/** A row whose widths jsdom does not lay out: the test says them, words shown or not. */
function row(widths: { row: number; box: number; label: number; labelBox: number; tightRow?: number; snugRow?: number; bareRow?: number; bareSnugRow?: number }): HTMLElement {
  const node = document.createElement('div');
  node.innerHTML = '<div class="picker"><button class="trigger"><span class="label">Echo</span></button></div><div class="effort"><button class="trigger"><span class="ui-label">Effort High</span></button></div>';
  const label = node.querySelector<HTMLElement>('.label')!;
  const tight = () => node.classList.contains(CHIPS_TIGHT);
  const bare = () => node.classList.contains(CHIPS_BARE);
  const snug = () => node.classList.contains(CHIPS_SNUG);
  Object.defineProperty(node, 'scrollWidth', { get: () => bare() ? (snug() ? widths.bareSnugRow : widths.bareRow) ?? widths.row : tight() ? widths.tightRow ?? widths.row : snug() ? widths.snugRow ?? widths.row : widths.row });
  Object.defineProperty(node, 'clientWidth', { configurable: true, get: () => widths.box });
  Object.defineProperty(label, 'scrollWidth', { get: () => widths.label });
  Object.defineProperty(label, 'clientWidth', { get: () => widths.labelBox });
  document.body.append(node);
  return node;
}

beforeEach(() => { vi.stubGlobal('ResizeObserver', PromptObserver); });
afterEach(() => { document.body.innerHTML = ''; vi.unstubAllGlobals(); });

test('the widths wait for the layout that draws the row, and a row made narrower folds in the frame that draws it', () => {
  let laidOut!: () => void;
  vi.stubGlobal('ResizeObserver', class { constructor(heard: () => void) { laidOut = heard; } observe() {} disconnect() {} });
  const widths = { row: 520, box: 600, label: 40, labelBox: 40, tightRow: 300 };
  const node = row(widths);
  const width = vi.spyOn(node, 'clientWidth', 'get');
  const stop = fitChipWords(node);
  expect(width).not.toHaveBeenCalled();
  laidOut();
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(false);
  widths.box = 420;
  laidOut();
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(true);
  stop();
});

test('a narrow row whose words fit keeps them', () => {
  const node = row({ row: 380, box: 420, label: 40, labelBox: 40 });
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(false);
  stop();
});

test('a row the words overflow drops them', () => {
  const node = row({ row: 520, box: 420, label: 40, labelBox: 40, tightRow: 300 });
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(true);
  stop();
});

test('a model name cut short by the words drops them', () => {
  const node = row({ row: 420, box: 420, label: 180, labelBox: 60 });
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(true);
  stop();
});

test('the words come back once the row is wide enough again, measured shown', async () => {
  const widths = { row: 520, box: 420, label: 40, labelBox: 40, tightRow: 300 };
  const node = row(widths);
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(true);
  widths.box = 600;
  // A word changed: the row is read again on the next frame.
  node.querySelector('.ui-label')!.textContent = 'Effort Low';
  await new Promise(resolve => requestAnimationFrame(() => resolve(null)));
  await new Promise(resolve => setTimeout(resolve, 20));
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(false);
  stop();
});

test('a row the whole words overflow keeps the level and the mode when they fit', () => {
  const node = row({ row: 460, box: 420, label: 40, labelBox: 40, snugRow: 400, tightRow: 300 });
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_SNUG)).toBe(true);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(false);
  stop();
});

test('a row even the level overflows drops to the icons alone', () => {
  const node = row({ row: 520, box: 420, label: 40, labelBox: 40, snugRow: 440, tightRow: 300 });
  const stop = fitChipWords(node);
  expect(node.classList.contains(CHIPS_TIGHT)).toBe(true);
  expect(node.classList.contains(CHIPS_SNUG)).toBe(false);
  stop();
});

test('a row its icons still overflow takes the context words away, and gives the level and mode theirs back if they fit', () => {
  const widths = { row: 640, box: 276, label: 40, labelBox: 40, snugRow: 500, tightRow: 337, bareSnugRow: 330, bareRow: 260 };
  const node = row(widths);
  const stop = fitChipWords(node);
  expect([...node.classList]).toEqual([CHIPS_TIGHT, CHIPS_BARE]);
  stop();
  widths.box = 335;
  const wider = row(widths);
  const stopWider = fitChipWords(wider);
  expect([...wider.classList]).toEqual([CHIPS_SNUG, CHIPS_BARE]);
  stopWider();
});
