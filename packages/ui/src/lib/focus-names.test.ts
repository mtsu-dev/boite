import { afterEach, expect, test } from 'vitest';
import { focusName, focusNames } from './focus-names';

let stop: (() => void) | null = null;
afterEach(() => { stop?.(); stop = null; document.body.innerHTML = ''; });

function markup(html: string): HTMLElement {
  document.body.innerHTML = html;
  return document.body.firstElementChild as HTMLElement;
}

test('an icon-only button is named by its tooltip, else its accessible name', () => {
  expect(focusName(markup('<button title="Maximize the panel" aria-label="Maximize the panel"><svg><text>x</text></svg></button>'))).toBe('Maximize the panel');
  expect(focusName(markup('<button aria-label="Copy message"><svg></svg></button>'))).toBe('Copy message');
  // Words only a screen reader reads leave the glyph alone on screen.
  expect(focusName(markup('<button aria-label="Close"><span class="visually-hidden">Close</span><svg></svg></button>'))).toBe('Close');
});

test('a button with words of its own, one with no name and a panel tab show no name', () => {
  expect(focusName(markup('<button title="Send the message">Send</button>'))).toBeNull();
  expect(focusName(markup('<button><svg></svg></button>'))).toBeNull();
  const tab = markup('<div role="tab"><button aria-label="Close the tab"><svg></svg></button></div>');
  expect(focusName(tab.querySelector('button'))).toBeNull();
  expect(focusName(markup('<div title="Not a control"></div>'))).toBeNull();
  // A live screen that takes the keys: its picture says what it is, and a bubble would cover it.
  expect(focusName(markup('<button aria-label="Live screen"><canvas></canvas></button>'))).toBeNull();
});

test('keyboard focus shows the name, and focus leaving takes it away', () => {
  const stop = focusNames();
  try {
    const target = markup('<button aria-label="Reload"><svg></svg></button>');
    const matches = target.matches.bind(target);
    target.matches = ((selector: string) => selector === ':focus-visible' || matches(selector)) as typeof target.matches;
    target.focus();
    const shown = document.querySelector('[data-testid=focus-name]');
    expect(shown?.textContent).toBe('Reload');
    expect(shown?.getAttribute('aria-hidden')).toBe('true');
    target.blur();
    expect(document.querySelector('[data-testid=focus-name]')).toBeNull();
  } finally {
    stop();
  }
});

const shown = () => document.querySelector('[data-testid=focus-name]')?.textContent ?? null;
function button(title: string, words = ''): HTMLButtonElement {
  const node = document.createElement('button');
  node.title = title;
  node.textContent = words;
  document.body.append(node);
  return node;
}

test('an icon button reached by Tab shows its name, gone on the next key; a click shows nothing', () => {
  stop = focusNames(document);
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
