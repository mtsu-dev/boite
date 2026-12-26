import { afterEach, expect, test } from 'vitest';
import { keptSelection, renderedOffset } from './kept-selection';
import { writtenText } from './written-text';

let end: (() => void) | undefined;
afterEach(() => { end?.(); end = undefined; document.body.innerHTML = ''; });

/** Selects `from` to `to` of the text of `node`, as a person does. */
function select(node: Node, from: number, to: number): Selection {
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(node, from, node, to);
  document.dispatchEvent(new Event('selectionchange'));
  return selection;
}

test('words that come after a selection leave it as it is, and a code span that closes keeps what is before it', () => {
  const line = document.body.appendChild(document.createElement('span'));
  const written = writtenText(line, ['Look at the `fi']);
  const selection = select(line.firstChild!, 5, 11);
  written.update(['Look at the `file']);
  expect(selection.toString()).toBe('at the');
  written.update(['Look at the ', '`file`', ' and more']);
  expect(selection.toString()).toBe('at the');
  expect(line.innerHTML).toBe('Look at the <code>file</code> and more');
});

test('a selection follows its words into the finished block, and into the row of a long answer that is cut', async () => {
  const list = document.body.appendChild(document.createElement('div'));
  end = keptSelection(list).destroy;
  list.innerHTML = '<div><p>Read **this one** in [the guide](https://a.example/one) now</p></div>';
  const selection = select(list.querySelector('p')!.firstChild!, 7, 32);
  expect(selection.toString()).toBe('this one** in [the guide]');
  list.innerHTML = '<div><p>Read <strong>this one</strong> in <a href="https://a.example/one">the guide</a> now</p></div>';
  await Promise.resolve();
  expect(selection.toString()).toBe('this one in the guide');

  document.dispatchEvent(new Event('selectionchange'));
  list.innerHTML = '<div><p>Another row</p></div><div><p>Before</p><p>Read this one in the guide now</p><p>Next</p></div>';
  await Promise.resolve();
  expect(selection.toString()).toBe('this one in the guide');
});

test('a press keeps its place in a block that is finished before the first word is dragged over, until the button is up', async () => {
  const list = document.body.appendChild(document.createElement('div'));
  end = keptSelection(list).destroy;
  const line = '<p>Read **this one** now</p>', finished = '<p>Read <strong>this one</strong> now</p>';
  list.innerHTML = line;
  list.querySelector('p')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, isPrimary: true, button: 0 }));
  const selection = select(list.querySelector('p')!.firstChild!, 7, 7);
  list.innerHTML = finished;
  await Promise.resolve();
  expect([selection.anchorNode?.textContent, selection.anchorOffset, selection.isCollapsed]).toEqual(['Read ', 5, true]);
  selection.extend(list.querySelector('strong')!.firstChild!, 4);
  expect(selection.toString()).toBe('this');

  list.innerHTML = line;
  select(list.querySelector('p')!.firstChild!, 7, 7);
  document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, isPrimary: true }));
  list.innerHTML = finished;
  await Promise.resolve();
  expect(list.querySelector('p')!.contains(selection.anchorNode)).toBe(false);
});

test('a selection across two paragraphs stays when the answer that ends leaves as one row and comes back as several', async () => {
  const list = document.body.appendChild(document.createElement('div'));
  end = keptSelection(list).destroy;
  list.innerHTML = '<article><div><p>One</p></div><div><p>Two and three</p></div><div><p>Four and five</p></div></article>';
  const [, two, four] = [...list.querySelectorAll('p')].map(line => line.firstChild!);
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(two!, 4, four!, 8);
  document.dispatchEvent(new Event('selectionchange'));
  list.innerHTML = '<article><div><p>One</p></div><div><p>Two and three</p></div></article><article><small>10:42</small><div><p>Four and five</p></div></article>';
  await Promise.resolve();
  expect(selection.toString()).toBe('and three10:42Four and');
});

test('a selection in the output of a command stays when its end draws it in pieces', async () => {
  const list = document.body.appendChild(document.createElement('div'));
  end = keptSelection(list).destroy;
  list.innerHTML = '<pre><span>one\ntwo\nthree\n</span></pre>';
  const selection = select(list.querySelector('span')!.firstChild!, 1, 9);
  const output = list.querySelector('pre')!, pieces = document.createElement('template');
  pieces.innerHTML = '<span>one\ntwo\n</span><span>three\n</span>';
  output.replaceChildren(pieces.content);
  await Promise.resolve();
  expect(selection.toString()).toBe('ne\ntwo\nt');
});

test('other words are no place for a selection', () => {
  expect(renderedOffset('one two', 'one three', 7)).toBeNull();
  expect(renderedOffset('- one\n- two', 'one\ntwo', 8)).toBe(4);
  expect(renderedOffset('| a | b |', 'ab', 7)).toBe(2);
});
