import { afterEach, expect, test } from 'vitest';
import { quietWebviewMenu } from './webview-menu';

let stop: (() => void) | undefined;
afterEach(() => { stop?.(); stop = undefined; document.body.innerHTML = ''; window.getSelection()?.removeAllRanges(); });

function rightClick(target: Element, init: MouseEventInit = {}): MouseEvent {
  const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  return event;
}

test('a right click on the app outside its own menus opens no page menu with Back and Reload', () => {
  document.body.innerHTML = '<main><p id="text">An answer</p><button id="b">Go</button></main>';
  stop = quietWebviewMenu(document);
  expect(rightClick(document.getElementById('text')!).defaultPrevented).toBe(true);
  expect(rightClick(document.getElementById('b')!).defaultPrevented).toBe(true);
});

test('a text field and a selection keep the system menu for cut, copy and paste', () => {
  document.body.innerHTML = '<input id="i"><textarea id="t"></textarea><div contenteditable="true" id="c"><span id="s">edit</span></div><p id="p">Pick these words</p>';
  stop = quietWebviewMenu(document);
  for (const id of ['i', 't', 's']) expect(rightClick(document.getElementById(id)!).defaultPrevented).toBe(false);
  const words = document.getElementById('p')!;
  window.getSelection()!.selectAllChildren(words);
  expect(rightClick(words).defaultPrevented).toBe(false);
});

test('the app\'s own menus still open, and once stopped the page menu is back', () => {
  document.body.innerHTML = '<p id="p">row</p>';
  const p = document.getElementById('p')!;
  let opened = 0;
  p.addEventListener('contextmenu', (event) => { event.preventDefault(); opened++; });
  stop = quietWebviewMenu(document);
  expect(rightClick(p).defaultPrevented).toBe(true);
  expect(opened).toBe(1);
  stop();
  stop = undefined;
  document.body.innerHTML = '<p id="q">row</p>';
  expect(rightClick(document.getElementById('q')!).defaultPrevented).toBe(false);
});
