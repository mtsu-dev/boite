import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import type { Message } from '@boite/contracts';
import { flushSync, mount, unmount } from 'svelte';
import MessageOutline from './MessageOutline.svelte';

const COUNT = 10, STEP = 8;
/** The page the marks are in the middle of. */
const page = { height: 0 };
/** What hears of sizes. Svelte keeps the one it makes for all of its life. */
const observers = new Set<Sizes>();
class Sizes {
  targets = new Set<Element>();
  constructor(private change: ResizeObserverCallback) { observers.add(this); }
  observe(target: Element) { this.targets.add(target); }
  unobserve(target: Element) { this.targets.delete(target); }
  disconnect() { this.targets.clear(); }
  tell() { this.change([...this.targets].map(target => ({ target }) as ResizeObserverEntry), this); }
}
let outline: ReturnType<typeof mount>;
const jump = vi.fn();
const part = (name: string) => document.querySelector<HTMLElement>(`[data-testid=${name}]`);
const said = () => part('message-preview')?.querySelector('p')?.textContent ?? null;
/** Where a prompt has its mark now. */
const mark = (prompt: number) => page.height / 2 + (prompt - (COUNT - 1) / 2) * STEP;

function resize(height: number) {
  page.height = height;
  observers.forEach(observer => observer.tell());
  flushSync();
}

function pointer(type: string, prompt: number, buttons = 0) {
  part('outline-strip')!.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: 10, clientY: mark(prompt), buttons }));
  flushSync();
}

beforeEach(() => {
  page.height = 600;
  jump.mockReset();
  // As the column is laid out: a step from one prompt to the next, less where the page is low.
  const tall = () => Math.max(0, Math.min((COUNT - 1) * STEP, page.height - 120));
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(tall);
  vi.spyOn(HTMLElement.prototype, 'offsetParent', 'get').mockImplementation(() => document.body);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => new DOMRect(4, (page.height - tall()) / 2, 28, tall()));
  vi.spyOn(HTMLElement.prototype, 'setPointerCapture').mockImplementation(() => {});
  vi.stubGlobal('ResizeObserver', Sizes);
  const messages = Array.from({ length: COUNT }, (_, index): Message => ({
    id: `m-${index}`, turnId: `t-${index}`, threadId: 'thread', role: 'user', parts: [{ type: 'text', text: `Prompt ${index}` }], state: 'complete', createdAt: index,
  }));
  outline = mount(MessageOutline, { target: document.body, props: { messages, active: 'm-0', jump, hasOlder: false, loading: false, loadOlder: () => {} } });
  flushSync();
});
afterEach(async () => {
  await unmount(outline);
  vi.restoreAllMocks();
});

test('the marks that move with the page say the prompt that is under the pointer then', () => {
  pointer('pointermove', 7);
  expect(said()).toBe('Prompt 7');
  const at = mark(7);
  resize(560);
  // The column went up by 20 px and kept its size: the pointer is over a later prompt.
  expect(at - mark(9)).toBeGreaterThan(0);
  expect(said()).toBe('Prompt 9');
});

test('a prompt that was chosen is no longer said over the page', () => {
  const strip = part('outline-strip')!;
  strip.focus();
  strip.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  flushSync();
  expect(said()).toBe('Prompt 1');
  strip.click();
  flushSync();
  expect(jump).toHaveBeenCalledExactlyOnceWith('m-1');
  expect(said()).toBeNull();
  // Neither once the pointer that chose it is gone.
  strip.focus();
  pointer('pointerdown', 4, 1);
  pointer('pointerup', 4);
  expect(jump).toHaveBeenLastCalledWith('m-4');
  expect(said()).toBe('Prompt 4');
  pointer('pointerleave', 4);
  expect(said()).toBeNull();
});

test('nothing is said once the page is too low for the marks', () => {
  pointer('pointermove', 5);
  expect(said()).toBe('Prompt 5');
  resize(140);
  expect(part('outline-strip')).toBeNull();
  expect(said()).toBeNull();
  resize(600);
  expect(part('outline-strip')).not.toBeNull();
  expect(said()).toBeNull();
});
