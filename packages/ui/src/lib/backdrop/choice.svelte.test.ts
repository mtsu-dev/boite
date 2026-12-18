import { afterEach, expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { BACKDROP_STORAGE_KEY, backdrop, readBackdrop } from './choice.svelte';
import { setExperiment } from '../experiments';

afterEach(() => {
  setExperiment('draft-backdrop', false);
  window.localStorage.clear();
  backdrop.load();
});

test('nothing shows until the experiment is on, then a device that picked nothing gets the draw', () => {
  expect(backdrop.choice).toBe('random');
  expect(backdrop.shown).toBe('off');
  setExperiment('draft-backdrop', true);
  flushSync();
  expect(backdrop.shown).toBe('random');
});

test('a picked scene is stored and read back; the default leaves no key', () => {
  setExperiment('draft-backdrop', true);
  backdrop.set('lake');
  expect(window.localStorage.getItem(BACKDROP_STORAGE_KEY)).toBe('lake');
  expect(readBackdrop()).toBe('lake');
  expect(backdrop.shown).toBe('lake');

  backdrop.set('off');
  expect(window.localStorage.getItem(BACKDROP_STORAGE_KEY)).toBe('off');
  expect(backdrop.shown).toBe('off');

  backdrop.set('random');
  expect(window.localStorage.getItem(BACKDROP_STORAGE_KEY)).toBeNull();
});

test('a scene picked in another window is followed with no screen mounted', () => {
  window.localStorage.setItem(BACKDROP_STORAGE_KEY, 'lake');
  window.dispatchEvent(new StorageEvent('storage', { key: BACKDROP_STORAGE_KEY }));
  expect(backdrop.choice).toBe('lake');
  // Storage cleared as a whole names no key.
  window.localStorage.clear();
  window.dispatchEvent(new StorageEvent('storage', { key: null }));
  expect(backdrop.choice).toBe('random');
});

test.each(['tunnel', 'glyphs', 'relief', 'crates', 'plasma'])('retired or unknown scene %s falls back to the draw', (id) => {
  window.localStorage.setItem(BACKDROP_STORAGE_KEY, id);
  backdrop.load();
  expect(backdrop.choice).toBe('random');
});
