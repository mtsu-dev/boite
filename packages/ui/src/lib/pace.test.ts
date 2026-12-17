import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { PACE_REST_MS, PACE_WINDOW_MS, slowPace, watchPace } from './pace';

/**
 * The page stills itself on a computer that cannot keep up, and only there:
 * frames are fed by hand, since jsdom draws none.
 */
let frames = new Map<number, FrameRequestCallback>();
let now = 0;
let stop: (() => void) | null = null;

/** Runs the next frame `gap` ms later; false once nothing waits for one. */
function frame(gap: number): boolean {
  const next = [...frames.entries()][0];
  if (!next) return false;
  frames.delete(next[0]);
  now += gap;
  next[1](now);
  return true;
}
/** Feeds frames `gap` ms apart until the measure ends. */
function play(gap: number): number {
  let count = 0;
  while (frame(gap)) count += 1;
  return count;
}
const animate = () => document.dispatchEvent(new Event('animationstart'));
const stamp = () => document.documentElement.dataset['motion'];

beforeEach(() => {
  frames = new Map();
  now = 1000;
  let id = 0;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => { id += 1; frames.set(id, callback); return id; });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((handle) => { frames.delete(handle); });
  vi.spyOn(performance, 'now').mockImplementation(() => now);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
});
afterEach(() => {
  stop?.();
  stop = null;
  delete document.documentElement.dataset['motion'];
  document.documentElement.removeAttribute('data-at-rest');
  vi.restoreAllMocks();
});

test('a measure is slow when its median frame exceeds 50 ms, and an incomplete window says nothing', () => {
  expect(slowPace(Array<number>(120).fill(16.7))).toBe(false);
  expect(slowPace(Array<number>(60).fill(33.4))).toBe(false);
  expect(slowPace(Array<number>(20).fill(100))).toBe(true);
  // One long task in a smooth second is not a slow computer.
  expect(slowPace([...Array<number>(66).fill(16.7), 900])).toBe(false);
  expect(slowPace([400, 400, 400, 400])).toBe(false);
});

test('an even sample uses both middle frames and keeps motion at exactly 20 frames a second', () => {
  const alternating = (pairs: number, high: number) => Array.from({ length: pairs }, () => [20, high]).flat();
  expect(slowPace(alternating(25, 60))).toBe(false);
  expect(slowPace(alternating(20, 80))).toBe(false);
  expect(slowPace(alternating(20, 82))).toBe(true);
});

test('nothing is timed until an animation starts', () => {
  stop = watchPace();
  expect(frames.size).toBe(0);
  animate();
  expect(frames.size).toBe(1);
});

test('two slow measures in a row still the page, and the watch ends there', () => {
  stop = watchPace();
  animate();
  // The first slow measure asks for a second one by itself.
  expect(play(100)).toBeGreaterThan(2 * PACE_WINDOW_MS / 100);
  expect(stamp()).toBe('reduced');
  animate();
  expect(frames.size).toBe(0);
});

test.each([500, 1000])('two full measures still a visible page even at %i ms per frame', (gap) => {
  stop = watchPace();
  animate();
  for (let elapsed = 0; elapsed <= PACE_WINDOW_MS; elapsed += gap) frame(gap);
  expect(stamp()).toBeUndefined();
  expect(frames.size).toBe(1);
  play(gap);
  expect(stamp()).toBe('reduced');
});

test('a computer that keeps up is left alone, and is not timed again for a while', () => {
  stop = watchPace();
  animate();
  play(16.7);
  expect(stamp()).toBeUndefined();
  animate();
  expect(frames.size).toBe(0);
  now += PACE_REST_MS;
  animate();
  expect(frames.size).toBe(1);
});

test('one slow measure followed by a smooth one is a busy moment, not a slow computer', () => {
  stop = watchPace();
  animate();
  const firstEnd = now + PACE_WINDOW_MS + 100;
  while (now < firstEnd && frame(100));
  // The confirming measure is already waiting, and runs smooth: the count starts over.
  expect(frames.size).toBe(1);
  play(16.7);
  expect(stamp()).toBeUndefined();
  now += PACE_REST_MS;
  animate();
  const thirdEnd = now + PACE_WINDOW_MS + 100;
  while (now < thirdEnd && frame(100));
  expect(frames.size).toBe(1);
  play(16.7);
  expect(stamp()).toBeUndefined();
});

test('a hidden page, a window at rest or a stall throws the measure away', () => {
  stop = watchPace();
  const hidden = vi.spyOn(document, 'hidden', 'get');
  hidden.mockReturnValue(true);
  animate();
  expect(frames.size).toBe(0);
  hidden.mockReturnValue(false);

  document.documentElement.toggleAttribute('data-at-rest', true);
  animate();
  expect(frames.size).toBe(0);
  document.documentElement.removeAttribute('data-at-rest');

  // Slow frames, then the window goes to rest midway: no verdict, no further frame.
  animate();
  frame(100); frame(100); frame(100);
  document.documentElement.toggleAttribute('data-at-rest', true);
  frame(100);
  expect(frames.size).toBe(0);
  document.documentElement.removeAttribute('data-at-rest');

  // A throttled page delivers a frame a second or less: never read as slow.
  for (let round = 0; round < 4; round += 1) {
    animate();
    frame(100); frame(1500);
    expect(frames.size).toBe(0);
  }
  expect(stamp()).toBeUndefined();
});

test('a stall between the first and confirming measures breaks the slow streak', () => {
  stop = watchPace();
  animate();
  for (let elapsed = 0; elapsed <= PACE_WINDOW_MS; elapsed += 100) frame(100);
  frame(1001);
  expect(frames.size).toBe(0);
  expect(stamp()).toBeUndefined();
});

test('a driven browser is never judged, and stopping ends a running measure', () => {
  Object.defineProperty(navigator, 'webdriver', { value: true, configurable: true });
  try {
    stop = watchPace();
    animate();
    expect(frames.size).toBe(0);
  } finally {
    Object.defineProperty(navigator, 'webdriver', { value: false, configurable: true });
  }
  stop = watchPace();
  animate();
  expect(frames.size).toBe(1);
  stop();
  expect(frames.size).toBe(0);
  animate();
  expect(frames.size).toBe(0);
});
