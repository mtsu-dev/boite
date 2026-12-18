import { afterEach, expect, test, vi } from 'vitest';
import { startBackdrop } from './engine';

function fakeGl() {
  const drawArrays = vi.fn();
  const gl = {
    VERTEX_SHADER: 1,
    FRAGMENT_SHADER: 2,
    COMPILE_STATUS: 3,
    LINK_STATUS: 4,
    ARRAY_BUFFER: 5,
    DYNAMIC_DRAW: 6,
    TRIANGLES: 7,
    FLOAT: 8,
    TEXTURE0: 9,
    TEXTURE_2D: 10,
    TEXTURE_MIN_FILTER: 11,
    TEXTURE_MAG_FILTER: 12,
    TEXTURE_WRAP_S: 13,
    TEXTURE_WRAP_T: 14,
    NEAREST: 15,
    CLAMP_TO_EDGE: 16,
    RGBA: 17,
    UNSIGNED_BYTE: 18,
    BLEND: 19,
    ONE: 20,
    ONE_MINUS_SRC_ALPHA: 21,
    COLOR_BUFFER_BIT: 22,
    createShader: () => ({}),
    shaderSource: () => {},
    compileShader: () => {},
    getShaderParameter: () => true,
    deleteShader: () => {},
    createProgram: () => ({}),
    attachShader: () => {},
    linkProgram: () => {},
    getProgramParameter: () => true,
    useProgram: () => {},
    deleteProgram: () => {},
    getUniformLocation: () => ({}),
    uniform1i: () => {},
    uniform1f: () => {},
    uniform2i: () => {},
    uniform2f: () => {},
    uniform3f: () => {},
    uniform3fv: () => {},
    uniform4f: () => {},
    uniform4fv: () => {},
    createVertexArray: () => ({}),
    bindVertexArray: () => {},
    deleteVertexArray: () => {},
    createBuffer: () => ({}),
    bindBuffer: () => {},
    bufferData: () => {},
    deleteBuffer: () => {},
    enableVertexAttribArray: () => {},
    vertexAttribPointer: () => {},
    createTexture: () => ({}),
    activeTexture: () => {},
    bindTexture: () => {},
    texParameteri: () => {},
    texImage2D: () => {},
    deleteTexture: () => {},
    enable: () => {},
    blendFunc: () => {},
    clearColor: () => {},
    viewport: () => {},
    clear: () => {},
    drawArrays,
    isContextLost: () => false,
    getExtension: () => ({ loseContext: () => {} }),
  };
  return { gl, drawArrays };
}

function makeCanvas(gl: unknown) {
  const canvas = document.createElement('canvas');
  Object.defineProperty(canvas, 'clientWidth', { value: 800, configurable: true });
  Object.defineProperty(canvas, 'clientHeight', { value: 600, configurable: true });
  const getBoundingClientRect = vi.fn(() => ({ left: 100, top: 50, right: 900, bottom: 650, width: 800, height: 600, x: 100, y: 50, toJSON: () => ({}) } as DOMRect));
  canvas.getBoundingClientRect = getBoundingClientRect;
  vi.spyOn(canvas, 'getContext').mockImplementation((type: string) => (type === 'webgl2' ? (gl as never) : null));
  document.body.append(canvas);
  return { canvas, getBoundingClientRect };
}

afterEach(() => {
  document.documentElement.removeAttribute('data-at-rest');
  document.documentElement.removeAttribute('data-motion');
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

test('the backdrop pauses its WebGL loop at rest and while hidden, skips restyle on data-at-rest, and caches its rect for pointermove', async () => {
  const { gl, drawArrays } = fakeGl();
  const { getBoundingClientRect } = makeCanvas(gl);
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
  const running = startBackdrop(document.querySelector('canvas')!, 'tunnel', { ready });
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
  expect(drawArrays).toHaveBeenCalledTimes(1);
  expect(pending.size).toBe(1);

  // Entering data-at-rest cancels the loop without redrawing or reading computed styles again.
  const styleReadsBeforeRest = computedStyle.mock.calls.length;
  document.documentElement.setAttribute('data-at-rest', '');
  await Promise.resolve();
  expect(pending.size).toBe(0);
  expect(drawArrays).toHaveBeenCalledTimes(1);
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

test('a backdrop mounted while already at rest draws one still frame to become ready and schedules no animation loop', () => {
  document.documentElement.setAttribute('data-at-rest', '');
  const { gl, drawArrays } = fakeGl();
  makeCanvas(gl);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const raf = vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 1);
  const ready = vi.fn();

  const running = startBackdrop(document.querySelector('canvas')!, 'tunnel', { ready });
  expect(running).not.toBeNull();
  expect(drawArrays).toHaveBeenCalledTimes(1);
  expect(ready).toHaveBeenCalledTimes(1);
  expect(raf).not.toHaveBeenCalled();

  running!.stop();
});

test('a backdrop whose WebGL context restores or resizes while hidden redraws once when returning visible at rest', async () => {
  const { gl, drawArrays } = fakeGl();
  const { canvas } = makeCanvas(gl);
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

  const running = startBackdrop(canvas, 'tunnel', {});
  expect(running).not.toBeNull();
  const [firstId, firstCb] = [...pending.entries()][0]!;
  pending.delete(firstId);
  firstCb(16);
  expect(drawArrays).toHaveBeenCalledTimes(1);

  // Hide and enter rest; a context restore while hidden must wait until visible, then draw once.
  hidden = true;
  document.dispatchEvent(new Event('visibilitychange'));
  document.documentElement.setAttribute('data-at-rest', '');
  await Promise.resolve();
  canvas.dispatchEvent(new Event('webglcontextlost'));
  canvas.dispatchEvent(new Event('webglcontextrestored'));
  expect(drawArrays).toHaveBeenCalledTimes(1);
  expect(pending.size).toBe(0);

  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(drawArrays).toHaveBeenCalledTimes(2);
  expect(pending.size).toBe(0);

  // A settle/resize while hidden marks the framebuffer dirty again and redraws once on return.
  hidden = true;
  document.dispatchEvent(new Event('visibilitychange'));
  running!.settle();
  expect(drawArrays).toHaveBeenCalledTimes(2);
  hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  expect(drawArrays).toHaveBeenCalledTimes(3);
  expect(pending.size).toBe(0);

  running!.stop();
});

test('a backdrop nobody stirs eases to a stop and holds its last frame, and a key or the mouse sets it going again', () => {
  const { gl, drawArrays } = fakeGl();
  const clear = vi.spyOn(gl, 'clear');
  makeCanvas(gl);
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

  // Relief draws one screen quad per frame, keeping thousands of simulated frames cheap.
  const running = startBackdrop(document.querySelector('canvas')!, 'relief', {});
  // Typing keeps it going: only a quiet page lets it stop.
  play(20);
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
  expect(play(20)).toBeGreaterThanOrEqual(20);
  const ran = play(120);
  expect(ran).toBeGreaterThan(10);
  expect(ran).toBeLessThan(60);
  expect(pending.size).toBe(0);
  const drawn = drawArrays.mock.calls.length;
  expect(drawn).toBeGreaterThan(0);
  expect(clear.mock.invocationCallOrder.at(-1)).toBeLessThan(drawArrays.mock.invocationCallOrder.at(-1)!);

  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
  expect(pending.size).toBe(1);
  play(1);
  expect(drawArrays.mock.calls.length).toBeGreaterThan(drawn);
  play(120);
  expect(pending.size).toBe(0);
  const beforeMove = drawArrays.mock.calls.length;
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 300, clientY: 200 }));
  expect(pending.size).toBe(1);
  play(1);
  expect(drawArrays.mock.calls.length).toBeGreaterThan(beforeMove);

  running!.stop();
});

test('a page stilled by its own stamp holds a running backdrop on one frame, and plays it again once the stamp goes', async () => {
  const { gl, drawArrays } = fakeGl();
  makeCanvas(gl);
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  const pending = new Map<number, FrameRequestCallback>();
  let nextId = 1;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => { const id = nextId++; pending.set(id, cb); return id; });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => { pending.delete(id); });
  const running = startBackdrop(document.querySelector('canvas')!, 'tunnel', { ready: () => {} });
  expect(pending.size).toBe(1);

  document.documentElement.dataset['motion'] = 'reduced';
  await Promise.resolve();
  expect(pending.size).toBe(0);
  const still = drawArrays.mock.calls.length;
  expect(still).toBeGreaterThan(0);

  delete document.documentElement.dataset['motion'];
  await Promise.resolve();
  expect(pending.size).toBe(1);
  running!.stop();
});
