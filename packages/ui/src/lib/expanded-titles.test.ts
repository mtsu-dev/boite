import { afterEach, expect, test } from 'vitest';
import { holdExpandedTitles } from './expanded-titles';

let stop: (() => void) | null = null;
afterEach(() => { stop?.(); stop = null; document.body.replaceChildren(); });
const settle = () => new Promise(resolve => setTimeout(resolve, 0));

test('an open trigger lends its title to its name and takes it back when it closes', async () => {
  document.body.innerHTML = '<button id="ring" title="Context: 78% left" aria-expanded="false"><svg></svg></button><button id="chip" title="Provider and model" aria-label="Echo" aria-expanded="false">Echo</button>';
  stop = holdExpandedTitles(document);
  const ring = document.getElementById('ring')!;
  const chip = document.getElementById('chip')!;
  ring.setAttribute('aria-expanded', 'true');
  chip.setAttribute('aria-expanded', 'true');
  await settle();
  // No native tooltip over the popover, and the ring keeps its name for a screen reader.
  expect(ring.hasAttribute('title')).toBe(false);
  expect(ring.getAttribute('aria-label')).toBe('Context: 78% left');
  expect(chip.hasAttribute('title')).toBe(false);
  expect(chip.getAttribute('aria-label')).toBe('Echo');
  // A title written while open is the one given back.
  ring.setAttribute('title', 'Context: 70% left');
  await settle();
  expect(ring.hasAttribute('title')).toBe(false);
  ring.setAttribute('aria-expanded', 'false');
  chip.removeAttribute('aria-expanded');
  await settle();
  expect(ring.getAttribute('title')).toBe('Context: 70% left');
  expect(ring.hasAttribute('aria-label')).toBe(false);
  expect(chip.getAttribute('title')).toBe('Provider and model');
  expect(chip.getAttribute('aria-label')).toBe('Echo');
});

test('a trigger already open when it starts is held too', () => {
  document.body.innerHTML = '<button id="open" title="Effort" aria-expanded="true"></button>';
  stop = holdExpandedTitles(document);
  expect(document.getElementById('open')!.hasAttribute('title')).toBe(false);
});

test('a press holds the title until the pointer leaves, for a trigger that opens a dialog', () => {
  document.body.innerHTML = '<button id="gear" title="Settings of B.O.T.S"><svg></svg></button><a id="link" title="Open the repository">github.com/owner/repo</a>';
  stop = holdExpandedTitles(document);
  const gear = document.getElementById('gear')!;
  const link = document.getElementById('link')!;
  gear.querySelector('svg')!.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(gear.hasAttribute('title')).toBe(false);
  expect(gear.getAttribute('aria-label')).toBe('Settings of B.O.T.S');
  gear.dispatchEvent(new Event('pointerleave'));
  expect(gear.getAttribute('title')).toBe('Settings of B.O.T.S');
  expect(gear.hasAttribute('aria-label')).toBe(false);
  // Words of its own name the link: its title is not made its name.
  link.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(link.hasAttribute('title')).toBe(false);
  expect(link.hasAttribute('aria-label')).toBe(false);
});

test('a toggle pressed twice under the pointer drops the words of each state it had', () => {
  document.body.innerHTML = '<button id="pause" title="Pause" aria-label="Pause"><svg></svg></button>';
  stop = holdExpandedTitles(document);
  const button = document.getElementById('pause')!;
  button.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(button.hasAttribute('title')).toBe(false);
  // The loop is paused: the button now resumes and says so.
  button.setAttribute('title', 'Resume');
  button.setAttribute('aria-label', 'Resume');
  button.dispatchEvent(new Event('pointerdown', { bubbles: true }));
  expect(button.hasAttribute('title')).toBe(false);
  button.setAttribute('title', 'Pause');
  button.setAttribute('aria-label', 'Pause');
  button.dispatchEvent(new Event('pointerleave'));
  expect(button.getAttribute('title')).toBe('Pause');
  expect(button.getAttribute('aria-label')).toBe('Pause');
});
