import { afterEach, beforeEach, expect, test } from 'vitest';
import { startKeptFocus } from './kept-focus';

let stop: () => void;
let button: HTMLButtonElement, other: HTMLButtonElement;
let seen: boolean;

/** The observer answers in a microtask; a browser then drops the focus of what is disabled, which jsdom does not. */
async function works(during: () => void = () => {}): Promise<void> {
  button.disabled = true;
  await Promise.resolve();
  button.dispatchEvent(new FocusEvent('focusout', { bubbles: true }));
  Object.defineProperty(document, 'activeElement', { configurable: true, get: () => document.body });
  during();
  button.disabled = false;
  await Promise.resolve();
}

beforeEach(() => {
  document.body.innerHTML = '<button>Add a device</button><button>Close</button>';
  [button, other] = document.querySelectorAll('button') as unknown as [HTMLButtonElement, HTMLButtonElement];
  // jsdom shows no focus.
  seen = true;
  const matches = button.matches.bind(button);
  button.matches = ((selector: string) => selector === ':focus-visible' ? seen : matches(selector)) as typeof button.matches;
  stop = startKeptFocus();
  button.focus();
});
afterEach(() => { stop(); Reflect.deleteProperty(document, 'activeElement'); });

/** How often the button was focused again. */
async function returned(during?: () => void): Promise<number> {
  let count = 0;
  button.focus = () => { count += 1; };
  await works(during);
  return count;
}

test('a button that worked has its focus back', async () => {
  expect(await returned()).toBe(1);
});

test('a person who went elsewhere while it worked keeps their place', async () => {
  expect(await returned(() => { Reflect.deleteProperty(document, 'activeElement'); other.focus(); })).toBe(0);
});

test('a press anywhere while it worked is a person who went elsewhere', async () => {
  expect(await returned(() => { document.body.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true })); })).toBe(0);
});

test('a focus nobody saw, the pointer\'s, is not brought back', async () => {
  seen = false;
  expect(await returned()).toBe(0);
});
