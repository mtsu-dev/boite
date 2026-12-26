import { join } from 'node:path';
import { freePort, type BrowserPage } from '../../tests/e2e/lib/cdp.ts';
import type { FrameSample } from './probe.ts';
import { Bench, launch } from './run.ts';
import { profiled } from './trace.ts';
import { COMPOSER, runSides, SCREENS, strike, tap, type Columns, type Screen, type SideOptions } from './sides.ts';

/** Times in ms, shares in ms of a core for each second. */
interface Sample {
  /** Frames of 60 a second that never came while the page was only read, for each second. */
  lost: number;
  /** Longest wait between two frames, and longest task of the page's thread (0 when none reached 50 ms). */
  gap: number;
  held: number;
  page: number;
  drawing: number;
  /** Every key, to the frame that shows it. */
  keys: number[];
  /** Longest wait between two frames as the person scrolls up. */
  up: number;
  /** How far what the person scrolled up to moved by itself, on the way or once there, in pixels. */
  drift: number;
  /** How far below the view the end was at worst once they came back, in pixels. */
  behind: number;
}

/** Each kind of `work-fixture.ts`, alone and where it matters with fifteen other agents at work. */
const CASES = ['answer', 'answer+15', 'answer-fast', 'answer-fast+15', 'answer-new', 'code', 'table', 'output', 'tools', 'pictures'];
const WATCH_MS = 2500, KEYS = 'while the agent writes this'.split('');
const TIMELINE = `document.querySelector('[data-testid=timeline]')`;

/** CPU seconds of the browser's processes of one type since each started. */
class Processes {
  private constructor(private readonly socket: WebSocket) {}
  static async of(port: number): Promise<Processes> {
    const { webSocketDebuggerUrl } = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json() as { webSocketDebuggerUrl: string };
    const socket = new WebSocket(webSocketDebuggerUrl);
    await new Promise((open, no) => { socket.onopen = open; socket.onerror = no; });
    return new Processes(socket);
  }
  async spent(): Promise<Record<string, number>> {
    const answer = new Promise<MessageEvent>(resolve => { this.socket.onmessage = resolve; });
    this.socket.send(JSON.stringify({ id: 1, method: 'SystemInfo.getProcessInfo' }));
    const { result } = JSON.parse(String((await answer).data)) as { result: { processInfo: Array<{ type: string; cpuTime: number }> } };
    const sums: Record<string, number> = {};
    for (const { type, cpuTime } of result.processInfo) sums[type] = (sums[type] ?? 0) + cpuTime;
    return sums;
  }
  close(): void { this.socket.close(); }
}

/** How far up the person goes, one stroke of their finger, and what the browser keeps of a stroke before it scrolls. */
const UP_PX = 900, STROKE_PX = 300, SLOP_PX = 20;

async function watch(bench: Bench, processes: Processes): Promise<Pick<Sample, 'lost' | 'gap' | 'held' | 'page' | 'drawing'>> {
  const before = await bench.metrics(), had = await processes.spent();
  const { gaps, longTasks } = await bench.page.evaluate<FrameSample>(`__latency.frames(${WATCH_MS}, 'work')`, 30_000);
  const after = await bench.metrics(), has = await processes.spent();
  const seconds = after.Timestamp! - before.Timestamp!, ms = gaps.reduce((sum, gap) => sum + gap, 0);
  return {
    lost: Math.max(0, Math.round(ms * 60 / 1000) - gaps.length) / (ms / 1000), gap: Math.max(...gaps), held: Math.max(0, ...longTasks.map(task => task.duration)),
    page: 1000 * (after.TaskDuration! - before.TaskDuration!) / seconds, drawing: 1000 * (has['GPU']! - had['GPU']!) / seconds,
  };
}

async function type(bench: Bench, phone: boolean): Promise<number[]> {
  const { page } = bench;
  await tap(bench, phone, '[data-testid=composer-input]');
  await page.waitFor(`document.activeElement === ${COMPOSER}`, 5000);
  await page.evaluate('__latency.inputMs.length = 0');
  await strike(page, KEYS);
  await page.evaluate('__latency.afterPaint()');
  const { value, keys } = await page.evaluate<{ value: string; keys: number[] }>(`({ value: ${COMPOSER}.value, keys: __latency.inputMs })`);
  if (value !== KEYS.join('') || keys.length !== KEYS.length) throw new Error(`Typed ${JSON.stringify(value)}, ${keys.length} keys seen`);
  return keys;
}

/** Scrolls up, reads there, and comes back: by the button when the answer grows faster than they go down. */
async function scroll(bench: Bench, phone: boolean): Promise<Pick<Sample, 'up' | 'drift' | 'behind'>> {
  const { page } = bench;
  const point = await page.evaluate<{ x: number; y: number }>(`(() => { const box = ${TIMELINE}.getBoundingClientRect(); return { x: box.left + box.width / 2, y: box.top + box.height / 2 }; })()`);
  const go = async (yDistance: number) => {
    if (!phone) { await page.send('Input.synthesizeScrollGesture', { ...point, yDistance, speed: 3000, gestureSourceType: 'mouse', preventFling: true }, 20_000); return; }
    // A finger, in strokes that stay over the list, each held still a moment before it lifts so nothing is flung.
    for (let left = Math.abs(yDistance); left > 0; left -= STROKE_PX) {
      const way = Math.sign(yDistance) * Math.min(left, STROKE_PX), from = point.y - way / 2;
      const touch = (type: string, y?: number) => page.send('Input.dispatchTouchEvent', { type, touchPoints: y === undefined ? [] : [{ x: point.x, y, id: 1 }] });
      await touch('touchStart', from);
      for (let step = 1; step <= 10; step++) { await touch('touchMove', from + way * step / 10); await Bun.sleep(16); }
      await Bun.sleep(120);
      await touch('touchEnd');
    }
  };
  // What is drawn in the middle of the view, or just under it when that falls between two rows.
  const middle = `[0, 12, 24, 36, 48].flatMap(under => document.elementsFromPoint(${point.x}, ${point.y} + under)).find(one => one.closest('[data-mid]'))`;
  // Its row goes down with the finger, by as much but for what the browser takes to see a drag. Read as the finger or the wheel
  // begins: until then the list follows an answer that comes at 35 lines a second.
  await page.evaluate(`addEventListener('${phone ? 'touchstart' : 'wheel'}', () => { globalThis.__from = (globalThis.__read = ${middle}.closest('[data-mid]')).getBoundingClientRect().top; }, { once: true, capture: true })`);
  await page.evaluate(`void (globalThis.__rising = __latency.frames(${WATCH_MS}, 'up'))`);
  await go(UP_PX);
  const up = Math.max(...(await page.evaluate<FrameSample>('__rising', 30_000)).gaps);
  // Then the line in the middle of the view is what the person reads.
  const drift = await page.evaluate<number>(`(async () => {
    const off = Math.abs(__read.getBoundingClientRect().top - __from - ${UP_PX}), slack = ${phone ? SLOP_PX * UP_PX / STROKE_PX : 2};
    const read = ${middle};
    const from = read.getBoundingClientRect().top, end = performance.now() + 1200;
    let far = !__read.isConnected ? Infinity : off > slack ? off : 0;
    while (performance.now() < end) {
      await __latency.afterPaint();
      far = Math.max(far, read.isConnected ? Math.abs(read.getBoundingClientRect().top - from) : Infinity);
    }
    return Number.isFinite(far) ? far : -1;
  })()`, 20_000);
  await go(-2000);
  await Bun.sleep(300);
  if (await page.evaluate<boolean>(`${TIMELINE}.classList.contains('below')`)) {
    await tap(bench, phone, '[data-testid=jump-to-latest]');
    await Bun.sleep(600);
  }
  const behind = await page.evaluate<number>(`(async () => {
    const view = ${TIMELINE}, end = performance.now() + 800;
    let far = 0;
    while (performance.now() < end) {
      await __latency.afterPaint();
      far = Math.max(far, view.scrollHeight - view.scrollTop - view.clientHeight);
    }
    return far;
  })()`, 20_000);
  return { up, drift, behind };
}

async function take(origin: string, screen: Screen, name: string, options: SideOptions, trace: string | undefined): Promise<Sample> {
  const [kind, others = '0'] = name.split('+'), phone = screen === 'phone', port = await freePort();
  const page: BrowserPage = await launch(origin, SCREENS[screen], options.browser, phone, port);
  let processes: Processes | undefined;
  try {
    const bench = new Bench(page, origin, undefined);
    processes = await Processes.of(port);
    await page.navigate(`${origin}/?fake=1&work=${kind}&working=${others}`);
    await page.waitFor(`globalThis.__bench?.store.booted && globalThis.__work`, 30_000);
    if (phone) await bench.press(await bench.pointer('[data-testid=mobile-thread-t-work]'));
    else await page.evaluate(`void __bench.store.open('t-work')`);
    await page.waitFor(`__bench.store.openThread?.id === 't-work' && document.querySelector('[data-testid=timeline] [data-mid^=m-work-answer]')?.checkVisibility()`, 6000);
    await Bun.sleep(1200);
    if (kind === 'output') {
      const cards = `[...document.querySelectorAll('[data-testid=timeline] [data-testid=tool-card] button[aria-expanded=false], [data-testid=timeline] [data-testid=tool-group] button[aria-expanded=false]')]`;
      for (let at = 0; at < 2; at++) { await page.evaluate(`${cards}.at(-1)?.click()`); await Bun.sleep(400); }
    }
    await page.send('Emulation.setCPUThrottlingRate', { rate: options.cpu });
    return await profiled(page, trace, `${screen}-${name}`, async () => {
      await page.evaluate('__work.start()');
      await Bun.sleep(400);
      const watched = await watch(bench, processes!), keys = await type(bench, phone);
      // With a trace, where the view stood at each frame: time, top, height of the list, whether the way back showed, and its rows.
      if (trace) await page.evaluate(`void (globalThis.__walk = [], function walk() {
        const view = ${TIMELINE}, rows = [...view.querySelectorAll('[data-mid]')].map(row => [row.dataset.mid, Math.round(row.getBoundingClientRect().top), Math.round(row.offsetHeight)]);
        __walk.push([Math.round(performance.now()), Math.round(view.scrollTop), view.scrollHeight, view.classList.contains('below'), rows]);
        requestAnimationFrame(walk);
      }())`);
      const scrolled = await scroll(bench, phone);
      if (trace) await Bun.write(join(trace, `${screen}-${name}.walk.json`), JSON.stringify(await page.evaluate('__walk')));
      const beats = await page.evaluate<number>('__work.beats()'), wrong = page.errors();
      if (!beats) throw new Error('The agent wrote nothing');
      if (wrong.length) throw new Error(wrong[0]);
      return { ...watched, keys, ...scrolled };
    });
  } finally {
    processes?.close();
    if (trace) await page.screenshot(join(trace, `${screen}-${name}.png`)).catch(() => undefined);
    await page.close();
  }
}

const COLUMNS: Columns<Sample> = [
  ['frames lost /s', sample => [sample.lost]], ['longest wait', sample => [sample.gap]], ['longest task', sample => [sample.held]],
  ['page ms/s', sample => [sample.page]], ['drawing ms/s', sample => [sample.drawing]], ['key', sample => sample.keys],
  ['scroll up wait', sample => [sample.up]], ['drift px', sample => [sample.drift]], ['behind px', sample => [sample.behind]],
];

export async function runWork(options: SideOptions): Promise<void> {
  await runSides('while it writes', CASES, options, take, COLUMNS, 5);
}
