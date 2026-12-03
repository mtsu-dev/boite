import { expect, test } from 'vitest';
import { flushSync } from 'svelte';
import { placeStartupList } from './mobile-chrome.svelte';

type Boot = { phone: boolean; primary: boolean; booted: boolean; painted: boolean; navigated: boolean };

/** The phone's list placement as App drives it: how many times it showed the list, after `steps` changed the boot. */
function placements(steps: ((boot: Boot) => void)[], skip = false): number {
  const boot = $state<Boot>({ phone: true, primary: true, booted: false, painted: false, navigated: false });
  let shown = 0;
  const stop = $effect.root(() => {
    const skipped = placeStartupList(() => boot, () => { shown++; });
    if (skip) skipped();
  });
  flushSync();
  for (const step of steps) { step(boot); flushSync(); }
  stop();
  return shown;
}

test('the cached list is placed once on the phone the window opened on, while it boots, and never over a later move', () => {
  // The primary paints its copy on a phone while it boots: the list shows, once.
  expect(placements([b => { b.painted = true; }, b => { b.painted = false; }, b => { b.painted = true; }])).toBe(1);
  // A notification tapped first keeps its thread.
  expect(placements([b => { b.painted = true; }], true)).toBe(0);
  // A copy that paints only once the boot is over, or once the user went somewhere, leaves the screen alone.
  expect(placements([b => { b.booted = true; }, b => { b.painted = true; }])).toBe(0);
  expect(placements([b => { b.navigated = true; }, b => { b.painted = true; }])).toBe(0);
  // A secondary machine picked from its copy is not the window's boot.
  expect(placements([b => { b.primary = false; b.painted = true; }])).toBe(0);
  // Painted while the window was wide, then narrowed: the list was placed by no one, and is not now.
  expect(placements([b => { b.phone = false; b.painted = true; }, b => { b.phone = true; }])).toBe(0);
});
