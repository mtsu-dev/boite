import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import type { AgentScreenInput } from '@boite/contracts';
import { screenHand } from './screen-hand';
import { screenKey } from './screen-keys';

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });
const at = (x: number, y = 0) => ({ x, y });

test('keys and buttons leave at once and in order, moves one per frame, and what is down goes up', async () => {
  const sent: AgentScreenInput[] = [];
  const hand = screenHand(async (inputs) => { sent.push(...inputs); }, () => {});
  hand.point(at(1), 0); hand.point(at(2), 0);
  expect(sent).toEqual([]);
  await vi.advanceTimersByTimeAsync(20);
  expect(sent.splice(0)).toEqual([{ kind: 'move', x: 2, y: 0 }]);

  // The key repeats nothing, and a move that waits goes before what comes after it.
  hand.point(at(3), 0); hand.key('w', true); hand.key('w', true); hand.key('Shift_L', true);
  // The right button while the left one is held, then the left one up: a browser says both as moves.
  hand.point(at(4), 1); hand.point(at(5), 3); hand.point(at(6), 2);
  expect(hand.pressed).toBe(true);
  expect(sent.splice(0)).toEqual([
    { kind: 'move', x: 3, y: 0 }, { kind: 'key', key: 'w', down: true }, { kind: 'key', key: 'Shift_L', down: true },
    { kind: 'button', button: 1, down: true, x: 4, y: 0 }, { kind: 'button', button: 3, down: true, x: 5, y: 0 },
  ]);
  await vi.advanceTimersByTimeAsync(20);
  expect(sent.splice(0)).toEqual([{ kind: 'button', button: 1, down: false, x: 6, y: 0 }]);
  hand.lift(); hand.lift();
  await vi.advanceTimersByTimeAsync(20);
  expect(sent.splice(0)).toEqual([{ kind: 'key', key: 'w', down: false }, { kind: 'key', key: 'Shift_L', down: false }, { kind: 'button', button: 3, down: false, x: 6, y: 0 }]);
  expect(hand.pressed).toBe(false);
  // A key that goes up without having been down says nothing.
  hand.key('w', false); hand.stop(); hand.key('a', true);
  await vi.advanceTimersByTimeAsync(20);
  expect(sent).toEqual([]);
});

test('a text leaves in parts, without what no keyboard writes in one', () => {
  const sent: AgentScreenInput[] = [];
  const hand = screenHand(async (inputs) => { sent.push(...inputs); }, () => {});
  hand.text('\t'); hand.text(`a\tb\n${'é'.repeat(300)}`);
  expect(sent).toEqual([{ kind: 'text', text: `ab${'é'.repeat(248)}` }, { kind: 'text', text: 'é'.repeat(52) }]);
});

test('a slow link keeps every key and only the latest move, and the wheel adds up to whole notches', async () => {
  const calls: AgentScreenInput[][] = [], answers: (() => void)[] = [];
  const hand = screenHand((inputs) => { calls.push(inputs); return new Promise<void>((resolve) => answers.push(resolve)); }, () => {});
  for (const key of ['a', 'b', 'c', 'd', 'e']) hand.key(key, true);
  expect(calls.map((inputs) => inputs.length)).toEqual([1, 1, 1, 1]);
  for (let x = 1; x <= 50; x++) hand.point(at(x), 0);
  hand.key('e', false);
  await vi.advanceTimersByTimeAsync(100);
  expect(calls).toHaveLength(4);
  answers.splice(0).forEach((answer) => answer());
  await vi.advanceTimersByTimeAsync(0);
  expect(calls.slice(4)).toEqual([[{ kind: 'key', key: 'e', down: true }, { kind: 'move', x: 50, y: 0 }, { kind: 'key', key: 'e', down: false }]]);
  answers.splice(0).forEach((answer) => answer());
  await vi.advanceTimersByTimeAsync(0);

  const scrolled = () => calls.slice(5).flat();
  for (let i = 0; i < 3; i++) { hand.scroll(at(9), 0, 0.4); await vi.advanceTimersByTimeAsync(50); answers.splice(0).forEach((answer) => answer()); }
  expect(scrolled()).toEqual([{ kind: 'scroll', x: 9, y: 0, dx: 0, dy: 1 }]);
  hand.scroll(at(9), 0, -90); await vi.advanceTimersByTimeAsync(50);
  expect(scrolled().at(-1)).toEqual({ kind: 'scroll', x: 9, y: 0, dx: 0, dy: -16 });
});

test('a key goes by its place on the keyboard, and the locks stay here', () => {
  expect(['KeyW', 'KeyQ', 'Digit1', 'Numpad5', 'F11', 'ArrowUp', 'ShiftLeft', 'ControlLeft', 'Space', 'Quote'].map(screenKey))
    .toEqual(['w', 'q', '1', 'KP_5', 'F11', 'Up', 'Shift_L', 'Control_L', 'space', 'apostrophe']);
  expect(['CapsLock', 'NumLock', 'AudioVolumeUp', '', 'F25'].map(screenKey)).toEqual([null, null, null, null, null]);
});
