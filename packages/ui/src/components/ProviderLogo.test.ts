import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import ProviderLogo from './ProviderLogo.svelte';
import type { Client } from '../lib/client';
import { providerLogos } from '../lib/provider-logos';
import { askQuotaLogos } from '../lib/quota-logos.svelte';

/**
 * The rail draws providers and nothing else, so a mark that fails to draw has to
 * fall back to something readable rather than to an empty tile.
 */

let running: Record<string, unknown> | null = null;

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
});

function draw(providerId: string, size = 18): void {
  running = mount(ProviderLogo, { target: document.body, props: { providerId, size } });
  flushSync();
}

function pathsOf(providerId: string) {
  const logo = providerLogos[providerId];
  if (logo?.kind !== 'paths') throw new Error(`${providerId} is not drawn as paths`);
  return logo;
}

test('every agent Boite ships has a mark, and nothing else does', () => {
  expect(Object.keys(providerLogos).sort()).toEqual(['antigravity', 'claude', 'codex', 'dsh', 'grok', 'muse', 'opencode', 'pi', 'vibe']);
});

const DARK = 'data:image/svg+xml;base64,PHN2Zy8+';
const LIGHT = 'data:image/png;base64,iVBORw0KGgo=';

function given(version: string, answer: () => Promise<unknown>): void {
  askQuotaLogos({ call: answer } as unknown as Client, [version]);
  running = mount(ProviderLogo, { target: document.body, props: { providerId: 'claude', name: 'Studio', logo: version } });
  flushSync();
}

test('the logo a gateway gives is drawn as it comes, over the mark of an agent with the same id', async () => {
  given('both', async () => ({ dark: DARK, light: LIGHT }));
  // Nothing until it is here: a mark that another replaces at once is a flash.
  expect(document.querySelector('svg, img, [data-initial]')).toBeNull();
  await vi.waitFor(() => expect([...document.querySelectorAll('img')].map((image) => [image.getAttribute('src'), image.className.includes('dark'), image.className.includes('light')]))
    .toEqual([[DARK, true, false], [LIGHT, false, true]]));
  expect(document.querySelector('svg')).toBeNull();
});

test('a logo that does not come or does not decode leaves the mark or the initial', async () => {
  given('refused', () => Promise.reject(new Error('gone')));
  await vi.waitFor(() => expect(document.querySelector('svg[data-logo=claude]')).not.toBeNull());
  if (running) unmount(running, { outro: false });
  given('elsewhere', async () => ({ dark: 'https://example.com/logo.png' }));
  await vi.waitFor(() => expect(document.querySelector('svg[data-logo=claude]')).not.toBeNull());
  if (running) unmount(running, { outro: false });
  given('undecodable', async () => ({ dark: DARK }));
  await vi.waitFor(() => expect(document.querySelector('img')).not.toBeNull());
  document.querySelector('img')!.dispatchEvent(new Event('error'));
  flushSync();
  expect(document.querySelector('img')).toBeNull();
  expect(document.querySelector('svg[data-logo=claude]')).not.toBeNull();
});

test('the group of a gateway that gives no logo shows the initial of its name', () => {
  running = mount(ProviderLogo, { target: document.body, props: { providerId: 'openrouter', name: 'Studio keys' } });
  flushSync();
  expect(document.querySelector('[data-initial=openrouter]')?.textContent?.trim()).toBe('S');
});

test('a mark in one colour draws its path at the size it was given, in that colour', () => {
  draw('claude', 20);

  const svg = document.querySelector('svg[data-logo=claude]');
  expect(svg).not.toBeNull();
  expect(svg?.getAttribute('width')).toBe('20');
  expect(svg?.getAttribute('viewBox')).toBe('0 0 256 257');
  const path = svg?.querySelector('path');
  expect(path?.getAttribute('d')).toBe(pathsOf('claude').paths[0]?.d);
  expect(path?.getAttribute('fill')).toBe('#d97757');
  expect(document.querySelector('[data-initial]')).toBeNull();
});

test('a mark that follows the theme carries both colours and lets the stylesheet pick', () => {
  draw('opencode');

  const paths = Array.from(document.querySelectorAll('svg[data-logo=opencode] path'));
  expect(paths.map((path) => path.getAttribute('d'))).toEqual(pathsOf('opencode').paths.map((path) => path.d));
  const frame = paths[1] as SVGPathElement;
  expect(frame.classList.contains('themed')).toBe(true);
  expect(frame.getAttribute('fill')).toBeNull();
  expect(frame.style.getPropertyValue('--fill-dark')).toBe('#F1ECEC');
  expect(frame.style.getPropertyValue('--fill-light')).toBe('#211E1E');
});

test('a mark on its own tile draws the tile under the paths', () => {
  draw('pi');

  const svg = document.querySelector('svg[data-logo=pi]');
  expect(svg?.firstElementChild?.tagName.toLowerCase()).toBe('rect');
  expect(svg?.querySelector('rect')?.getAttribute('rx')).toBe('160');
  expect(svg?.querySelector('path')?.getAttribute('fill-rule')).toBe('evenodd');
});

test('a raster mark is an image filling its view box', () => {
  draw('antigravity');

  const image = document.querySelector('svg[data-logo=antigravity] image');
  expect(image?.getAttribute('href')).toMatch(/antigravity.*\.png|^data:image\/png/);
  expect(image?.getAttribute('width')).toBe('128');
  expect(document.querySelector('svg[data-logo=antigravity]')?.getAttribute('viewBox')).toBe('0 0 128 128');
});

test('a provider nobody drew falls back to its initial', () => {
  draw('echo');

  expect(document.querySelector('svg')).toBeNull();
  const initial = document.querySelector('[data-initial=echo]');
  expect(initial?.textContent?.trim()).toBe('E');
});
