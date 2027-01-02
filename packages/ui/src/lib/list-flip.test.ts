import { afterEach, expect, test, vi } from 'vitest';
import { ListFlip } from './list-flip';

/*
 * jsdom lays nothing out: each element reports the top the test gives it and records the slides it is asked for.
 * The catch: a row inside a card that moved slides only by its own share, never twice.
 */

afterEach(() => { document.body.innerHTML = ''; });

function list(): { root: HTMLElement; tops: Map<Element, number>; slides: Map<Element, Keyframe[][]> } {
  document.body.innerHTML = `<div id="root" style="--dur-3: 200ms">
    <section data-project-key="a"><div data-window-key="a1"></div><div data-window-key="a2"></div></section>
    <section data-project-key="b"><div data-window-key="b1"></div></section>
  </div>`;
  const root = document.getElementById('root')!;
  const tops = new Map<Element, number>([[root, 0]]);
  const slides = new Map<Element, Keyframe[][]>();
  const rect = function (this: Element) { return { top: tops.get(this) ?? 0 } as DOMRect; };
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(rect);
  Element.prototype.animate = function (this: Element, frames: Keyframe[]) {
    slides.set(this, [...slides.get(this) ?? [], frames]);
    return { cancel() {}, onfinish: null } as unknown as Animation;
  };
  return { root, tops, slides };
}
const at = (selector: string) => document.querySelector(selector)!;

test('cards and rows slide from where they were; a row moving with its card adds nothing', () => {
  const { root, tops, slides } = list();
  const place = (a: number, b: number, a1: number, a2: number) => {
    tops.set(at('[data-project-key=a]'), a); tops.set(at('[data-project-key=b]'), b);
    tops.set(at('[data-window-key=a1]'), a1); tops.set(at('[data-window-key=a2]'), a2); tops.set(at('[data-window-key=b1]'), b + 20);
  };
  const flip = new ListFlip();
  // The first draw has nothing to slide from.
  flip.measure(root);
  flip.play(root);
  place(0, 100, 20, 50);
  flip.measure(root);
  // Card b moves above a, and a's two rows swap inside it.
  root.append(at('[data-project-key=a]'));
  place(60, 0, 110, 80);
  flip.play(root);
  expect(slides.get(at('[data-project-key=a]'))?.[0]?.[0]).toEqual({ transform: 'translateY(-60px)' });
  expect(slides.get(at('[data-project-key=b]'))?.[0]?.[0]).toEqual({ transform: 'translateY(100px)' });
  // Row a1 went from 20 to 110, its card from 0 to 60: its own share is 20 - 110 + 60 = -30.
  expect(slides.get(at('[data-window-key=a1]'))?.[0]?.[0]).toEqual({ transform: 'translateY(-30px)' });
  expect(slides.get(at('[data-window-key=a2]'))?.[0]?.[0]).toEqual({ transform: 'translateY(30px)' });
  // b1 moved with its card only.
  expect(slides.has(at('[data-window-key=b1]'))).toBe(false);
});

test('a row new to the list fades in; reduced motion moves nothing', () => {
  const { root, tops, slides } = list();
  const flip = new ListFlip();
  flip.measure(root);
  flip.play(root);
  flip.measure(root);
  const row = document.createElement('div');
  row.dataset['windowKey'] = 'b2';
  at('[data-project-key=b]').append(row);
  tops.set(row, 40);
  flip.play(root);
  expect(slides.get(row)?.[0]).toEqual([{ opacity: 0 }, { opacity: 1 }]);

  document.documentElement.dataset['motion'] = 'reduced';
  slides.clear();
  flip.measure(root);
  tops.set(row, 90);
  flip.play(root);
  expect(slides.size).toBe(0);
  delete document.documentElement.dataset['motion'];
});

test('a list that changes faster than a slide lasts still brings its rows home', () => {
  const { root } = list();
  const clock = vi.spyOn(performance, 'now').mockReturnValue(0);
  const durations: number[] = [];
  const row = at('[data-window-key=a1]');
  // The browser, as a busy page leaves it: a slide asked for holds its first frame until it is cancelled.
  let held = 0;
  Element.prototype.animate = function (this: Element, frames: Keyframe[], timing: KeyframeAnimationOptions) {
    if (this !== row) return { cancel() {}, onfinish: null } as unknown as Animation;
    durations.push(timing.duration as number);
    held = parseFloat(String(frames[0]!.transform).slice('translateY('.length));
    return { cancel() { held = 0; }, onfinish: null } as unknown as Animation;
  };
  let home = 0;
  Object.defineProperty(row, 'getBoundingClientRect', { value: () => ({ top: home + held }) });
  const flip = new ListFlip();
  // A row comes in above it every 90 ms.
  const seen: number[] = [];
  for (let step = 0; step < 5; step++) {
    clock.mockReturnValue(step * 90);
    flip.measure(root);
    home += 30;
    flip.play(root);
    seen.push(home + held);
  }
  // Caught twice, it keeps the 200 ms it began with; then it stands one change behind, never where it first was.
  expect(durations).toEqual([200, 110, 20, 200, 110]);
  expect(seen).toEqual([0, 0, 0, 90, 90]);
  clock.mockRestore();
});
