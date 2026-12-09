import { afterEach, expect, test } from 'vitest';
import { holdExpandedTitles } from './expanded-titles';

let stop: (() => void) | null = null;
afterEach(() => { stop?.(); stop = null; document.body.replaceChildren(); });
const settle = () => new Promise(resolve => setTimeout(resolve, 0));

test('an open trigger lends its title to its name and takes it back when it closes', async () => {
  document.body.innerHTML = '<button id="ring" title="Context: 78% left" aria-expanded="false"></button><button id="chip" title="Provider and model" aria-label="Echo" aria-expanded="false">Echo</button>';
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
