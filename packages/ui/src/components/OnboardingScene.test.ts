import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import OnboardingScene from './OnboardingScene.svelte';

/**
 * A tour scene plays like a GIF while seen: its last frame rests, then it
 * plays again. Nobody looking (a hidden page, a window at rest) holds the loop;
 * A page stilled by its own stamp shows the last frame and runs no timer at all.
 */

const REST_MS = 2400;
let running: Record<string, unknown> | null = null;
let visibility: DocumentVisibilityState = 'visible';

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
});

afterEach(() => {
  if (running) unmount(running, { outro: false });
  running = null;
  document.body.innerHTML = '';
  document.documentElement.removeAttribute('data-at-rest');
  document.documentElement.removeAttribute('data-motion');
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const stage = () => document.querySelector<HTMLElement>('[data-testid=onboarding-animation]')!;
const figure = () => document.querySelector<HTMLElement>('[data-testid=onboarding-scene]')!;

/** The scene's last animation ends: jsdom runs none, so the stage says none is left. */
function finish() {
  const node = stage();
  Object.assign(node, { getAnimations: () => [] });
  node.dispatchEvent(new Event('animationend', { bubbles: true }));
  flushSync();
}

/** A stamp on `<html>` reaches the scene through a MutationObserver, a microtask later. */
async function stamp(name: string, value: string | null) {
  if (value === null) document.documentElement.removeAttribute(name);
  else document.documentElement.setAttribute(name, value);
  await Promise.resolve();
  flushSync();
}

function rest(ms: number) {
  vi.advanceTimersByTime(ms);
  flushSync();
}

test('a seen scene rests on its last frame, then plays again', () => {
  running = mount(OnboardingScene, { target: document.body, props: { scene: 'welcome' } });
  flushSync();
  const first = stage();
  finish();
  rest(REST_MS - 1);
  expect(stage()).toBe(first);
  rest(1);
  expect(stage()).not.toBe(first);
});

test('the loop waits while the window is at rest and resumes once it is used again', async () => {
  running = mount(OnboardingScene, { target: document.body, props: { scene: 'welcome' } });
  flushSync();
  const first = stage();
  finish();
  await stamp('data-at-rest', '');
  expect(figure().classList.contains('held')).toBe(true);
  rest(REST_MS * 5);
  expect(stage()).toBe(first);
  expect(vi.getTimerCount()).toBe(0);

  await stamp('data-at-rest', null);
  expect(figure().classList.contains('held')).toBe(false);
  rest(REST_MS);
  expect(stage()).not.toBe(first);
});

test('the loop waits while the page is hidden and resumes when it is shown', () => {
  running = mount(OnboardingScene, { target: document.body, props: { scene: 'reach' } });
  flushSync();
  const first = stage();
  finish();
  visibility = 'hidden';
  document.dispatchEvent(new Event('visibilitychange'));
  flushSync();
  rest(REST_MS * 5);
  expect(stage()).toBe(first);

  visibility = 'visible';
  document.dispatchEvent(new Event('visibilitychange'));
  flushSync();
  rest(REST_MS);
  expect(stage()).not.toBe(first);
});

test('a stilled page shows the last frame, offers no pause or replay and runs no timer, even in a chained demo', async () => {
  document.documentElement.dataset['motion'] = 'reduced';
  const onend = vi.fn();
  const chapters = [{ id: 'agents', label: 'Switch' }, { id: 'voice', label: 'Dictate' }, { id: 'panel', label: 'Review' }] as const;
  running = mount(OnboardingScene, { target: document.body, props: { scene: 'agents', chapters, onend } });
  flushSync();
  expect(figure().classList.contains('still')).toBe(true);
  expect(figure().classList.contains('playing')).toBe(false);
  expect(document.querySelector('[data-testid=onboarding-animation-pause]')).toBeNull();
  expect(document.querySelector('[data-testid=onboarding-animation-replay]')).toBeNull();
  // The parts stay buttons: the reader still moves between them.
  expect(document.querySelectorAll('.chapter')).toHaveLength(3);
  const first = stage();
  finish();
  // Svelte's event delegation queues a zero-delay task of its own; the scene adds none.
  rest(0);
  expect(vi.getTimerCount()).toBe(0);
  rest(REST_MS * 10);
  expect(stage()).toBe(first);
  expect(onend).not.toHaveBeenCalled();

  // The stamp gone, the demo moves on again.
  await stamp('data-motion', null);
  expect(figure().classList.contains('still')).toBe(false);
  rest(REST_MS);
  expect(onend).toHaveBeenCalledTimes(1);
});
