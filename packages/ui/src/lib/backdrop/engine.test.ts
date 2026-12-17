import { afterEach, expect, test, vi } from 'vitest';
import { startBackdrop } from './engine';
import type { Draw, Input } from './drawing';

function makeCanvas() {
  const canvas = document.createElement('canvas');
  Object.defineProperty(canvas, 'clientWidth', { value: 800, configurable: true });
  Object.defineProperty(canvas, 'clientHeight', { value: 600, configurable: true });
  const getBoundingClientRect = vi.fn(() => ({ left: 100, top: 50, right: 900, bottom: 650, width: 800, height: 600, x: 100, y: 50, toJSON: () => ({}) } as DOMRect));
  canvas.getBoundingClientRect = getBoundingClientRect;
  const context = { save() {}, restore() {}, fillRect() {}, scale() {}, translate() {} };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
  Object.defineProperty(canvas, 'getContext', { value: (kind: string) => kind === '2d' ? context : null });
  document.body.append(canvas);
  return { canvas, context, getBoundingClientRect };
}

afterEach(() => {
  document.documentElement.removeAttribute('data-at-rest');
  document.documentElement.removeAttribute('data-motion');
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

test('the backdrop pauses its Canvas 2D loop at rest and while hidden, skips restyle on data-at-rest, and caches its rect for pointermove', async () => {
  const draw = vi.fn<Draw>();
  const { getBoundingClientRect } = makeCanvas();
  let hidden = false;
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
  const computedStyle = vi.spyOn(window, 'getComputedStyle');
  const pending = new Map<number, FrameRequestCallback>();
  let nextId = 1;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
    const id = nextId++;
    pending.set(id, cb);
    return id;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => { pending.delete(id); });

  const ready = vi.fn();
  const running = startBackdrop(document.querySelector('canvas')!, () => draw, { ready });
  expect(running).not.toBeNull();
  expect(pending.size).toBe(1);

  // One frame runs and announces ready; pointermove reuses the cached rect without layout reads.
  const rectReadsBeforeMove = getBoundingClientRect.mock.calls.length;
  for (let i = 0; i < 10; i++) {
    window.dispatchEvent(new PointerEvent('pointermove', { clientX: 200 + i * 10, clientY: 150 }));
  }
  expect(getBoundingClientRect.mock.calls.length).toBe(rectReadsBeforeMove);

  const [firstId, firstCb] = [...pending.entries()][0]!;
  pending.delete(firstId);
  firstCb(16);
  expect(ready).toHaveBeenCalledTimes(1);
  expect(draw).toHaveBeenCalledTimes(1);
  expect(pending.size).toBe(1);

  // Entering data-at-rest cancels the loop without redrawing or reading computed styles again.
  const styleReadsBeforeRest = computedStyle.mock.calls.length;
  document.documentElement.setAttribute('data-at-rest', '');
  await Promise.resolve();
  expect(pending.size).toBe(0);
  expect(draw).toHaveBeenCalledTimes(1);
  expect(computedStyle.mock.calls.length).toBe(styleReadsBeforeRest);

  // Leaving data-at-rest resumes the loop without restyle.
  document.documentElement.removeAttribute('data-at-rest');
  await Promise.resolve();
  expect(pending.size).toBe(1);
  expect(computedStyle.mock.calls.length).toBe(styleReadsBeforeRest);

  // Hiding the document cancels the loop; returning resumes it.
  hidden = true;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(pending.size).toBe(0);
  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(pending.size).toBe(1);

  running!.stop();
  expect(pending.size).toBe(0);
});

test('resizing a visible animated canvas repaints it before the next frame without advancing time', () => {
  const { canvas, getBoundingClientRect } = makeCanvas();
  const draw = vi.fn<Draw>();
  const raf = vi.spyOn(window, 'requestAnimationFrame').mockReturnValue(1);
  const running = startBackdrop(canvas, () => draw)!;
  try {
    raf.mock.calls[0]![0](16);
    raf.mock.calls[1]![0](60);
    const rect = getBoundingClientRect();
    getBoundingClientRect.mockReturnValue({ ...rect, width: 720 });
    running.settle();
    expect(draw).toHaveBeenCalledTimes(3);
    expect(draw.mock.calls[2]![1]).toBe(draw.mock.calls[1]![1]);
    running.settle();
    expect(draw).toHaveBeenCalledTimes(3);
    expect(raf).toHaveBeenCalledTimes(3);

    running.cover(true);
    getBoundingClientRect.mockReturnValue(rect);
    running.settle();
    expect(draw).toHaveBeenCalledTimes(3);
  } finally {
    running.stop();
  }
});

test('a page that reduces motion before the first frame shows a still scene and resumes when the flag clears', async () => {
  const { canvas } = makeCanvas();
  const draw = vi.fn<Draw>();
  const raf = vi.spyOn(window, 'requestAnimationFrame').mockReturnValue(1);
  const cancel = vi.spyOn(window, 'cancelAnimationFrame');
  const running = startBackdrop(canvas, () => draw)!;
  try {
    expect(raf).toHaveBeenCalledTimes(1);
    document.documentElement.dataset['motion'] = 'reduced';
    await Promise.resolve();
    expect(cancel).toHaveBeenCalledWith(1);
    expect(draw).toHaveBeenCalledTimes(1);
    expect(raf).toHaveBeenCalledTimes(1);

    delete document.documentElement.dataset['motion'];
    await Promise.resolve();
    expect(raf).toHaveBeenCalledTimes(2);
    raf.mock.calls[1]![0](16);
    expect(draw).toHaveBeenCalledTimes(2);
  } finally {
    running.stop();
  }
});

test('a backdrop mounted while already at rest draws one still frame to become ready and schedules no animation loop', () => {
  document.documentElement.setAttribute('data-at-rest', '');
  const draw = vi.fn<Draw>();
  makeCanvas();
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const raf = vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 1);
  const ready = vi.fn();

  const running = startBackdrop(document.querySelector('canvas')!, () => draw, { ready });
  expect(running).not.toBeNull();
  expect(draw).toHaveBeenCalledTimes(1);
  expect(ready).toHaveBeenCalledTimes(1);
  expect(raf).not.toHaveBeenCalled();

  running!.stop();
});

test('a backdrop whose Canvas 2D context restores or resizes while hidden redraws once when returning visible at rest', async () => {
  const draw = vi.fn<Draw>();
  const { canvas } = makeCanvas();
  let hidden = false;
  vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden);
  const pending = new Map<number, FrameRequestCallback>();
  let nextId = 1;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
    const id = nextId++;
    pending.set(id, cb);
    return id;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => { pending.delete(id); });

  const running = startBackdrop(canvas, () => draw, {});
  expect(running).not.toBeNull();
  const [firstId, firstCb] = [...pending.entries()][0]!;
  pending.delete(firstId);
  firstCb(16);
  expect(draw).toHaveBeenCalledTimes(1);

  // Hide and enter rest; a context restore while hidden must wait until visible, then draw once.
  hidden = true;
  document.dispatchEvent(new Event('visibilitychange'));
  document.documentElement.setAttribute('data-at-rest', '');
  await Promise.resolve();
  canvas.dispatchEvent(new Event('contextlost'));
  canvas.dispatchEvent(new Event('contextrestored'));
  expect(draw).toHaveBeenCalledTimes(1);
  expect(pending.size).toBe(0);

  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(draw).toHaveBeenCalledTimes(2);
  expect(pending.size).toBe(0);

  // A settle/resize while hidden marks the framebuffer dirty again and redraws once on return.
  hidden = true;
  document.dispatchEvent(new Event('visibilitychange'));
  running!.settle();
  expect(draw).toHaveBeenCalledTimes(2);
  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(draw).toHaveBeenCalledTimes(3);
  expect(pending.size).toBe(0);

  running!.stop();
});

test('a backdrop nobody stirs eases to a stop and holds its last frame, and a key or the mouse sets it going again', () => {
  const draw = vi.fn<Draw>();
  const { canvas, context } = makeCanvas();
  const fill = vi.spyOn(context, 'fillRect');
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const pending = new Map<number, FrameRequestCallback>();
  let nextId = 1;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
    const id = nextId++;
    pending.set(id, cb);
    return id;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => { pending.delete(id); });
  let now = 0;
  /** Runs frames at 60 a second while the loop asks for them, up to `seconds`; answers the seconds it ran. */
  const play = (seconds: number) => {
    const from = now;
    while (pending.size && now - from < seconds * 1000) {
      const [id, cb] = [...pending.entries()][0]!;
      pending.delete(id);
      now += 1000 / 60;
      cb(now);
    }
    return (now - from) / 1000;
  };

  const running = startBackdrop(canvas, () => draw, {});
  // Typing keeps it going: only a quiet page lets it stop.
  play(20);
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
  expect(play(20)).toBeGreaterThanOrEqual(20);
  const ran = play(120);
  expect(ran).toBeGreaterThan(10);
  expect(ran).toBeLessThan(60);
  expect(pending.size).toBe(0);
  const drawn = draw.mock.calls.length;
  expect(drawn).toBeGreaterThan(0);
  expect(fill.mock.invocationCallOrder.at(-1)).toBeLessThan(draw.mock.invocationCallOrder.at(-1)!);

  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
  expect(pending.size).toBe(1);
  play(1);
  expect(draw.mock.calls.length).toBeGreaterThan(drawn);
  play(120);
  expect(pending.size).toBe(0);
  const beforeMove = draw.mock.calls.length;
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 300, clientY: 200 }));
  expect(pending.size).toBe(1);
  play(1);
  expect(draw.mock.calls.length).toBeGreaterThan(beforeMove);

  running!.stop();
});

test('a scene receives local coordinates and live taps, skips controls and stops reacting under reduced motion', async () => {
  const { canvas, getBoundingClientRect } = makeCanvas();
  const button = document.createElement('button');
  document.body.append(button);
  let frame: FrameRequestCallback | undefined;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((next) => {
    frame = next;
    return 1;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => { frame = undefined; });
  let input: Input;
  const running = startBackdrop(canvas, () => (_ctx, _time, state) => { input = state; });
  frame!(16);
  const reads = getBoundingClientRect.mock.calls.length;
  const tap = (x: number) => new PointerEvent('pointerdown', { clientX: x, clientY: 350, pointerType: 'touch', bubbles: true });
  for (let i = 0; i < 10; i++) document.body.dispatchEvent(tap(500 + i));
  button.dispatchEvent(tap(500));
  frame!(60);
  expect(input!.taps).toHaveLength(10);
  expect(input!.taps[0]).toMatchObject({ x: 585, y: 397 });
  expect(getBoundingClientRect.mock.calls.length).toBe(reads);
  document.documentElement.setAttribute('data-motion', 'reduced');
  await Promise.resolve();
  document.body.dispatchEvent(tap(500));
  expect(frame).toBeUndefined();
  expect(input!.taps).toHaveLength(10);
  document.documentElement.removeAttribute('data-motion');
  await Promise.resolve();
  for (let i = 1; i <= 100; i++) frame!(60 + i * 50);
  expect(input!.taps).toHaveLength(0);
  running!.stop();
});
