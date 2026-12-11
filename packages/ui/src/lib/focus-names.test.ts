import { afterEach, expect, test } from 'vitest';
import { focusName, focusNames } from './focus-names';

afterEach(() => { document.body.innerHTML = ''; });

function button(html: string): HTMLElement {
  document.body.innerHTML = html;
  return document.body.firstElementChild as HTMLElement;
}

test('an icon-only button is named by its tooltip, else its accessible name', () => {
  expect(focusName(button('<button title="Maximize the panel" aria-label="Maximize the panel"><svg><text>x</text></svg></button>'))).toBe('Maximize the panel');
  expect(focusName(button('<button aria-label="Copy message"><svg></svg></button>'))).toBe('Copy message');
  // Words only a screen reader reads leave the glyph alone on screen.
  expect(focusName(button('<button aria-label="Close"><span class="visually-hidden">Close</span><svg></svg></button>'))).toBe('Close');
});

test('a button with words of its own, one with no name and a panel tab show no name', () => {
  expect(focusName(button('<button title="Send the message">Send</button>'))).toBeNull();
  expect(focusName(button('<button><svg></svg></button>'))).toBeNull();
  const tab = button('<div role="tab"><button aria-label="Close the tab"><svg></svg></button></div>');
  expect(focusName(tab.querySelector('button'))).toBeNull();
  expect(focusName(button('<div title="Not a control"></div>'))).toBeNull();
});

test('keyboard focus shows the name, and focus leaving takes it away', () => {
  const stop = focusNames();
  try {
    const target = button('<button aria-label="Reload"><svg></svg></button>');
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
