import { afterEach, expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import InfoTip from './InfoTip.svelte';

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

function mountTip(): HTMLButtonElement {
  const target = document.createElement('label');
  const input = document.createElement('input');
  input.type = 'checkbox';
  document.body.append(target);
  running = mount(InfoTip, { target, props: { topic: 'Notifications', text: 'A toast when a thread finishes.' } });
  target.append(input);
  flushSync();
  return document.querySelector<HTMLButtonElement>('[data-testid=info-tip]')!;
}

/** jsdom has no PointerEvent constructor; the component only reads `pointerType`. */
function pointer(node: Element, type: string, pointerType: string): void {
  const event = new Event(type, { bubbles: type === 'pointerdown' });
  Object.defineProperty(event, 'pointerType', { value: pointerType });
  node.dispatchEvent(event);
  flushSync();
}

const bubble = () => document.querySelector('[data-testid=info-tip-text]');

test('names what it explains and shows nothing until asked', () => {
  const button = mountTip();
  expect(button.getAttribute('aria-label')).toBe('About Notifications');
  expect(button.getAttribute('aria-expanded')).toBe('false');
  expect(bubble()).toBeNull();
});

test('a mouse shows it on hover and hides it on leave', () => {
  const button = mountTip();
  pointer(button, 'pointerenter', 'mouse');
  expect(bubble()?.textContent).toBe('A toast when a thread finishes.');
  expect(bubble()?.getAttribute('role')).toBe('tooltip');
  expect(button.getAttribute('aria-describedby')).toBe(bubble()?.id);
  pointer(button, 'pointerleave', 'mouse');
  expect(button.getAttribute('aria-expanded')).toBe('false');
});

test('a tap pins it open without flipping the switch in its label, a press elsewhere closes it', () => {
  const button = mountTip();
  const input = document.querySelector<HTMLInputElement>('input')!;
  pointer(button, 'pointerenter', 'touch');
  expect(bubble()).toBeNull();
  button.click();
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('true');
  expect(input.checked).toBe(false);
  // A pinned tip survives the pointer leaving.
  pointer(button, 'pointerleave', 'mouse');
  expect(button.getAttribute('aria-expanded')).toBe('true');
  pointer(document.body, 'pointerdown', 'touch');
  expect(button.getAttribute('aria-expanded')).toBe('false');
});

test('Escape closes it and gives the focus back to the button', () => {
  const button = mountTip();
  button.click();
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('true');
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('false');
  expect(document.activeElement).toBe(button);
  // A second click opens it again.
  button.click();
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('true');
});

test("a settings card's title tip says what its rows' tips say, so one \"i\" serves the section", () => {
  const card = document.createElement('section');
  card.className = 'card';
  const settings = document.createElement('div');
  settings.className = 'settings';
  settings.append(card);
  document.body.append(settings);
  const title = document.createElement('h2');
  const row = document.createElement('label');
  card.append(title, row);
  const rowTip = mount(InfoTip, { target: row, props: { topic: 'Notifications', text: 'A toast when a thread finishes.' } });
  running = mount(InfoTip, { target: title, props: { topic: 'Conversations', text: '', testid: 'section-info' } });
  flushSync();
  const section = document.querySelector<HTMLButtonElement>('[data-testid=section-info]')!;
  expect(section.hasAttribute('data-gather')).toBe(true);
  expect(section.hidden).toBe(false);
  // The row's own "i" carries what it says, for app.css to hide and the title's to read.
  expect(row.querySelector('.info-tip')?.getAttribute('data-tip-text')).toBe('A toast when a thread finishes.');
  pointer(section, 'pointerenter', 'mouse');
  expect(document.querySelector('[data-testid=section-info-text]')?.textContent).toBe('Notifications A toast when a thread finishes.');
  unmount(rowTip);
});

test('one tip at a time: another one opening puts the first away', () => {
  const first = document.createElement('div');
  const second = document.createElement('div');
  document.body.append(first, second);
  const tips = [
    mount(InfoTip, { target: first, props: { topic: 'Group', text: 'Your machines.', testid: 'group-tip' } }),
    mount(InfoTip, { target: second, props: { topic: 'Policy', text: 'Managed.', testid: 'policy-tip' } })
  ];
  try {
    flushSync();
    const group = document.querySelector<HTMLButtonElement>('[data-testid=group-tip]')!;
    const policy = document.querySelector<HTMLButtonElement>('[data-testid=policy-tip]')!;
    group.click();
    flushSync();
    expect(group.getAttribute('aria-expanded')).toBe('true');
    pointer(policy, 'pointerenter', 'mouse');
    expect(policy.getAttribute('aria-expanded')).toBe('true');
    expect(group.getAttribute('aria-expanded')).toBe('false');
  } finally {
    for (const tip of tips) unmount(tip, { outro: false });
  }
});

test('a pinned tip puts itself away when the keyboard moves elsewhere, so its Escape no longer takes the keyboard back', () => {
  const button = mountTip();
  button.focus();
  button.click();
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('true');
  // A field drawn over the page, as the command palette's, takes the keyboard.
  const field = document.body.appendChild(document.createElement('input'));
  field.focus();
  flushSync();
  expect(button.getAttribute('aria-expanded')).toBe('false');
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  flushSync();
  expect(document.activeElement).toBe(field);
});

test('on a phone a mouse over the "i" opens no sheet, and a click pins it open past the pointer leaving', () => {
  const before = window.matchMedia;
  window.matchMedia = ((media: string) => ({ media, matches: media.includes('max-width: 720px'), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
  try {
    const button = mountTip();
    pointer(button, 'pointerenter', 'mouse');
    expect(bubble()).toBeNull();
    button.click();
    flushSync();
    expect(bubble()?.textContent).toBe('A toast when a thread finishes.');
    // The scrim now lies under the pointer: leaving the "i" for it keeps the sheet.
    pointer(button, 'pointerleave', 'mouse');
    expect(button.getAttribute('aria-expanded')).toBe('true');
  } finally {
    window.matchMedia = before;
  }
});

test('Tab onto the "i" opens nothing; Enter, as a click, opens its text', () => {
  const button = mountTip();
  // A keyboard focus reaches the button as focus-visible does in a browser.
  const matches = button.matches.bind(button);
  button.matches = ((selector: string) => selector === ':focus-visible' || matches(selector)) as typeof button.matches;
  button.focus();
  button.dispatchEvent(new FocusEvent('focus'));
  flushSync();
  expect(bubble()).toBeNull();
  expect(button.getAttribute('aria-expanded')).toBe('false');
  // A browser turns Enter on a button into its click.
  button.click();
  flushSync();
  expect(bubble()?.textContent).toContain('A toast when a thread finishes.');
});
