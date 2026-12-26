import { join, resolve } from 'node:path';
import type { BrowserPage } from '../../tests/e2e/lib/cdp.ts';
import type { MoveSample } from './probe.ts';
import { css, walks, type Step, type Walk } from './move-steps.ts';
import { Bench, launch, quantile, serve } from './run.ts';
import { profiled } from './trace.ts';

interface Options {
  bundle?: string;
  against?: string;
  browser?: string;
  runs: number;
  cpu: number;
  rtt: number;
  only?: string;
  json?: string;
  /** Writes a CPU profile and a trace of every step of the first run there. */
  trace?: string;
}
/** `work`, `styles`, `layouts` and `nodes` are what the page's thread did from the gesture to its rest. */
type Sample = MoveSample & { work: number; styles: number; layouts: number; nodes: number };
type Side = 'before' | 'after';

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
/** A pointer rests on what it presses, and a button stays down: what a page reads ahead has that long. */
const HOVER_MS = 100;
const HELD_MS = 60;
/** The moves of a drag and the notches of a wheel, each sent when the page has taken the one before. */
const NOTCHES = 20;
/** How often a key held down comes again. */
const REPEAT_MS = 33;
const MODIFIERS: Record<string, number> = { Alt: 1, Control: 2, Meta: 4, Shift: 8 };
const CODES: Record<string, [code: string, key: number]> = { Escape: ['Escape', 27], Backspace: ['Backspace', 8], ArrowDown: ['ArrowDown', 40], ArrowUp: ['ArrowUp', 38], ',': ['Comma', 188], '/': ['Slash', 191], '@': ['Digit2', 50] };

async function stroke(page: BrowserPage, chord: string): Promise<void> {
  const parts = chord.length === 1 ? [chord] : chord.split('+');
  const key = parts.pop()!;
  const modifiers = parts.reduce((sum, part) => sum + MODIFIERS[part]!, 0);
  const [code, windowsVirtualKeyCode] = CODES[key] ?? [/\d/.test(key) ? `Digit${key}` : `Key${key.toUpperCase()}`, key.toUpperCase().charCodeAt(0)];
  const text = key.length === 1 && !modifiers ? { text: key, unmodifiedText: key } : {};
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, windowsVirtualKeyCode, modifiers, ...text });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code, windowsVirtualKeyCode, modifiers });
}

/** Does the gesture. Resolves with the page's own event that ends it, armed just before. */
async function act(bench: Bench, step: Step, phone: boolean, arm: (type: string) => Promise<void>): Promise<void> {
  const { page } = bench;
  if (step.keys) {
    await arm('keydown');
    // Typed, a key follows the page's answer to the one before; held down, it repeats whatever the page does.
    const held = step.keys.length > 1 && step.keys.every(chord => chord === step.keys![0]);
    const strokes: Promise<void>[] = [];
    for (const chord of step.keys) {
      strokes.push(stroke(page, chord));
      await (held ? Bun.sleep(REPEAT_MS) : strokes.at(-1));
    }
    await Promise.all(strokes);
  } else if (step.run) {
    await arm('bench-run');
    await page.evaluate(`(dispatchEvent(new Event('bench-run')), ${step.run}, undefined)`);
  } else {
    const point = await bench.pointer(css(step.press ?? step.context!), 3000);
    // On a phone the second row can still be under the page the first press leaves.
    const second = step.andPress && !phone ? await bench.pointer(css(step.andPress), 3000) : null;
    if (phone) {
      await arm('pointerup');
      await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...point, id: 1 }] });
      await Bun.sleep(HELD_MS);
      await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      if (step.andPress) await page.evaluate(`document.querySelector(${JSON.stringify(css(step.andPress))}).click()`);
      return;
    }
    await page.send('Input.dispatchMouseEvent', { ...point, type: 'mouseMoved' });
    await Bun.sleep(HOVER_MS);
    if (step.wheel) {
      await arm('wheel');
      for (let notch = 0; notch < NOTCHES; notch++) await page.send('Input.dispatchMouseEvent', { ...point, type: 'mouseWheel', deltaX: 0, deltaY: step.wheel });
      return;
    }
    if (step.drag) {
      await page.send('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button: 'left', buttons: 1, clickCount: 1 });
      await arm('pointermove');
      for (let notch = 1; notch <= NOTCHES; notch++) {
        await page.send('Input.dispatchMouseEvent', { x: point.x + (step.drag * notch) / NOTCHES, y: point.y, type: 'mouseMoved', button: 'left', buttons: 1 });
      }
      await page.send('Input.dispatchMouseEvent', { x: point.x + step.drag, y: point.y, type: 'mouseReleased', button: 'left', clickCount: 1 });
      return;
    }
    const button = step.context ? 'right' : 'left';
    await arm(step.context ? 'contextmenu' : 'pointerup');
    await page.send('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button, clickCount: 1 });
    await Bun.sleep(HELD_MS);
    await page.send('Input.dispatchMouseEvent', { ...point, type: 'mouseReleased', button, clickCount: 1 });
    if (second) await bench.press(second);
  }
}

async function take(bench: Bench, step: Step, phone: boolean): Promise<Sample> {
  const { page } = bench;
  const before = await bench.metrics();
  await act(bench, step, phone, type => page.evaluate<void>(`__latency.armMove(${JSON.stringify(type)}, () => (${step.ready}), () => ${step.picture ?? "''"})`));
  const sample = await page.evaluate<MoveSample>('__latency.move()', 15_000);
  const after = await bench.metrics();
  const spent = (name: string) => after[name]! - before[name]!;
  // The menu's own leave, the idle pass: what follows a move is not the next one's.
  await Bun.sleep(300);
  return { ...sample, work: 1000 * spent('TaskDuration'), styles: spent('RecalcStyleCount'), layouts: spent('LayoutCount'), nodes: spent('Nodes') };
}

async function go(page: BrowserPage, origin: string, walk: Walk, options: Options, trace: string | undefined, keep: (step: string, sample: Sample) => void, fail: (step: string, error: string) => void): Promise<void> {
  const bench = new Bench(page, origin, undefined);
  await page.send('Emulation.setCPUThrottlingRate', { rate: 1 });
  await page.send('Storage.clearDataForOrigin', { origin, storageTypes: 'local_storage,indexeddb' });
  await page.navigate(`${origin}/?fake=1&open=recent&rtt=${options.rtt}&${walk.params}`);
  await page.waitFor(`__bench.store.booted && document.querySelector('[data-testid=timeline]')`, 30_000);
  await Bun.sleep(1500);
  await page.send('Emulation.setCPUThrottlingRate', { rate: options.cpu });
  let missed = 0;
  for (const [index, step] of walk.steps.entries()) {
    try {
      const sample = await profiled(page, trace, `${index}-${step.name.replace(/\W+/g, '-')}`, () => take(bench, step, walk.phone === true));
      if (!step.setup) keep(step.name, sample);
      missed = 0;
    } catch (error) {
      fail(step.name, (error instanceof Error ? error.message : String(error)).split('\n', 1)[0]!);
      // Two in a row: the page is not where the rest of the walk begins.
      if (++missed === 2) return;
    }
  }
}

const COLUMNS = ['first', 'view', 'whole', 'held', 'loading', 'work'] as const;
const cell = (values: number[]) => `${quantile(values, 0.5)!.toFixed(0)} (${quantile(values, 1)!.toFixed(0)})`;

function table(rows: Map<string, Record<Side, Sample[]>>, sides: Side[]): void {
  const middle = (samples: Sample[], key: typeof COLUMNS[number]) => quantile(samples.map(sample => sample[key]), 0.5) ?? 0;
  const sorted = [...rows].sort(([, a], [, b]) => middle(b[sides[0]!], 'view') - middle(a[sides[0]!], 'view') || middle(b[sides[0]!], 'whole') - middle(a[sides[0]!], 'whole'));
  console.log(`| move | ${COLUMNS.join(' | ')} | shift | asked |`);
  console.log(`| --- |${' ---: |'.repeat(COLUMNS.length + 1)} --- |`);
  for (const [name, kept] of sorted) {
    const each = (show: (samples: Sample[]) => string) => sides.map(side => kept[side].length ? show(kept[side]) : 'none').join(' > ');
    const asked = (samples: Sample[]) => {
      const calls = samples.at(-1)!.asked.filter(call => call[1] > -500);
      return `${calls.length}${calls.length ? `: ${[...new Set(calls.map(call => call[0]))].join(', ')}` : ''}`;
    };
    console.log(`| ${name} | ${COLUMNS.map(key => each(samples => cell(samples.map(sample => sample[key])))).join(' | ')} | ${each(samples => quantile(samples.map(sample => sample.shift), 0.5)!.toFixed(3))} | ${each(asked)} |`);
  }
}

/** What moved by itself in the last run of the newest build, for every shift a person can see. */
function shifts(rows: Map<string, Record<Side, Sample[]>>): void {
  const seen = [...rows].flatMap(([name, { after }]) => (after.at(-1)?.shifts ?? []).filter(([, value]) => value >= 0.005).map(([at, value, moved]) => `- ${name}, ${value.toFixed(3)} at ${at.toFixed(0)} ms: ${moved.join('; ')}`));
  if (seen.length) console.log(`\nMoved by itself:\n${seen.join('\n')}`);
}

export async function runMoves(options: Options): Promise<void> {
  if (!options.bundle) throw new Error('--moves needs --bundle <dir>: build one with --build <dir>');
  const filters = options.only?.split(',');
  const chosen = Object.entries(walks).filter(([name]) => !filters || filters.includes(name));
  if (!chosen.length) throw new Error('No such walk. There are: ' + Object.keys(walks).join(', '));
  const sides: Side[] = options.against ? ['before', 'after'] : ['after'];
  const servers = { before: options.against ? serve(resolve(options.against)) : undefined, after: serve(resolve(options.bundle)) };
  const rows = new Map<string, Record<Side, Sample[]>>();
  const errors: string[] = [];
  let page: BrowserPage | undefined;
  try {
    for (let run = 1; run <= options.runs; run++) {
      for (const [name, walk] of chosen) {
        for (const side of run % 2 ? sides : sides.toReversed()) {
          const origin = servers[side]!.url.origin;
          page = await launch(origin, walk.phone ? PHONE : DESKTOP, options.browser, walk.phone);
          // Read ahead as a person's own page does: off by default under a driven browser.
          await page.send('Page.addScriptToEvaluateOnNewDocument', { source: 'window.__BOITE_PRESS_PRELOAD_TEST__ = window.__BOITE_IDLE_PRELOAD_TEST__ = true;' });
          const say = (step: string, error: string) => {
            errors.push(`${side} ${name}: ${step}: ${error}`);
            console.error(errors.at(-1));
          };
          try {
            await go(page, origin, walk, options, options.trace && run === 1 ? join(options.trace, side, name) : undefined, (step, sample) => {
              const row = rows.get(`${name}: ${step}`) ?? { before: [], after: [] };
              row[side].push(sample);
              rows.set(`${name}: ${step}`, row);
            }, say);
          } catch (error) { say('start', String(error).split('\n', 1)[0]!); }
          for (const error of page.errors()) say('page', error);
          await page.close();
          page = undefined;
          console.error(`[${run}/${options.runs}] ${name} ${side}`);
        }
      }
    }
  } finally {
    await page?.close();
    for (const server of Object.values(servers)) void server?.stop(true);
  }
  console.log(`\nCPU ${options.cpu}x slower, ${options.rtt} ms to the core and back, ${options.runs} runs, ms: median (worst)${options.against ? ', before > after' : ''}\n`);
  table(rows, sides);
  shifts(rows);
  if (options.json) await Bun.write(options.json, JSON.stringify(Object.fromEntries(rows), null, 1));
  if (errors.length) {
    console.log(`\n${errors.length} errors:\n${[...new Set(errors)].join('\n')}`);
    process.exitCode = 1;
  }
}
