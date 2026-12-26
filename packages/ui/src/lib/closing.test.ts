import { expect, test, vi } from 'vitest';
import { tick } from 'svelte';
import { Closing } from './closing.svelte';

/** A node in the middle of an exit of 160 ms, as the browser tells of it. */
function leaving(): HTMLElement {
  const node = document.createElement('div');
  node.getAnimations = () => [{ effect: { getComputedTiming: () => ({ endTime: 160 }) } } as unknown as Animation];
  return node;
}

test('an exit whose node is covered before its end leaves with no event, and one opened again stays', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout'] });
  try {
    const popover = new Closing();
    popover.attach(leaving());
    popover.show(); popover.hide();
    await tick();
    expect(popover.closing).toBe(true);
    await vi.runAllTimersAsync();
    expect(popover.shown).toBe(false);
    popover.show(); popover.hide();
    await tick();
    popover.show();
    await vi.runAllTimersAsync();
    expect(popover.open).toBe(true);
  } finally { vi.useRealTimers(); }
});

test('what leaves with its conversation plays no exit', () => {
  const panel = new Closing();
  panel.attach(leaving());
  panel.show(); panel.drop();
  expect(panel.shown).toBe(false);
});
