import { afterEach, expect, test } from 'vitest';
import { showFocusNames } from './focus-names';

let stop: (() => void) | null = null;
afterEach(() => { stop?.(); stop = null; document.body.replaceChildren(); });

const shown = () => document.querySelector('[data-testid=focus-name]')?.textContent ?? null;
function button(title: string, words = ''): HTMLButtonElement {
  const node = document.createElement('button');
  node.title = title;
  node.textContent = words;
  document.body.append(node);
  return node;
}

test('an icon button reached by Tab shows its name, gone on the next key; a click shows nothing', () => {
  stop = showFocusNames(document);
  const send = button('Send');
  const ring = button('Context: 85% left');
  const worded = button('Undo', 'Undo');
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab' }));
  send.focus();
  expect(shown()).toBe('Send');
  ring.focus();
  expect(shown()).toBe('Context: 85% left');
  worded.focus();
  expect(shown()).toBeNull();
  ring.focus();
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
  expect(shown()).toBeNull();
  send.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  send.focus();
  expect(shown()).toBeNull();
});
