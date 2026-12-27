import { join, resolve } from 'node:path';
import type { BrowserPage } from '../../tests/e2e/lib/cdp.ts';
import { quantile, serve, type Bench } from './run.ts';

export interface SideOptions {
  bundle?: string;
  against?: string;
  browser?: string;
  runs: number;
  cpu: number;
  only?: string;
  json?: string;
  /** Writes a CPU profile, a timeline and a capture of every case of the first run there. */
  trace?: string;
}
type Side = 'before' | 'after';
export type Screen = keyof typeof SCREENS;
export type Columns<Sample> = Array<[string, (sample: Sample) => number[]]>;

export const SCREENS = { desktop: { width: 1440, height: 900 }, phone: { width: 390, height: 844 } };
export const COMPOSER = `document.querySelector('[data-testid=composer-input]')`;
const KEY_MS = 50;

export async function tap(bench: Bench, phone: boolean, selector: string): Promise<void> {
  const point = await bench.pointer(selector);
  if (!phone) return bench.press(point);
  await bench.page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...point, id: 1 }] });
  await bench.page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
}

/** Keys at the pace of a fast typist, whatever the page does meanwhile. */
export async function strike(page: BrowserPage, keys: readonly string[]): Promise<void> {
  const sent: Promise<unknown>[] = [];
  for (const key of keys) {
    const code = key === ' ' ? 'Space' : `Key${key.toUpperCase()}`;
    sent.push(page.send('Input.dispatchKeyEvent', { type: 'keyDown', key, code, text: key, unmodifiedText: key }), page.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code }));
    await Bun.sleep(KEY_MS);
  }
  await Promise.all(sent);
}

/** Every case on both screens, the two bundles turn by turn, then one table: the worst of column `worst` first. */
export async function runSides<Sample>(title: string, cases: readonly string[], options: SideOptions,
  take: (origin: string, screen: Screen, name: string, options: SideOptions, trace: string | undefined) => Promise<Sample>, columns: Columns<Sample>, worst: number): Promise<void> {
  if (!options.bundle) throw new Error('This needs --bundle <dir>: build one with --build <dir>');
  const filters = options.only?.split(',');
  const chosen = (['desktop', 'phone'] as const).flatMap(screen => cases.map(name => [screen, name] as const))
    .filter(([screen, name]) => !filters || filters.some(filter => [screen, name, `${screen}/${name}`].includes(filter)));
  if (!chosen.length) throw new Error('No such case. There are: ' + cases.join(', '));
  const sides: Side[] = options.against ? ['before', 'after'] : ['after'];
  const servers = { before: options.against ? serve(resolve(options.against)) : undefined, after: serve(resolve(options.bundle)) };
  const rows = new Map<string, Record<Side, Sample[]>>(), errors: string[] = [];
  try {
    for (let run = 1; run <= options.runs; run++) for (const [screen, name] of chosen) for (const side of run % 2 ? sides : sides.toReversed()) {
      const label = `${screen}/${name}`, row = rows.get(label) ?? { before: [], after: [] };
      rows.set(label, row);
      try {
        row[side].push(await take(servers[side]!.url.origin, screen, name, options, options.trace && run === 1 ? join(options.trace, side) : undefined));
        console.error(`[${run}/${options.runs}] ${label} ${side}`);
      } catch (error) {
        errors.push(`${side} ${label}: ${String(error).split('\n', 1)[0]}`);
        console.error(errors.at(-1));
      }
    }
  } finally {
    for (const server of Object.values(servers)) void server?.stop(true);
  }
  const all = (samples: Sample[], of: (sample: Sample) => number[], p: number) => quantile(samples.flatMap(of), p) ?? 0;
  const cell = (samples: Sample[], of: (sample: Sample) => number[]) => samples.length ? `${all(samples, of, 0.5).toFixed(0)} (${all(samples, of, 1).toFixed(0)})` : 'none';
  const last = columns[worst]![1];
  console.log(`\nCPU ${options.cpu}x slower, ${options.runs} runs: median (worst)${options.against ? ', before > after' : ''}\n`);
  console.log(`| ${title} | ${columns.map(([name]) => name).join(' | ')} |\n| --- |${' ---: |'.repeat(columns.length)}`);
  for (const [label, row] of [...rows].sort(([, a], [, b]) => all(b[sides[0]!], last, 1) - all(a[sides[0]!], last, 1))) {
    console.log(`| ${label} | ${columns.map(([, of]) => sides.map(side => cell(row[side], of)).join(' > ')).join(' | ')} |`);
  }
  if (options.json) await Bun.write(options.json, JSON.stringify(Object.fromEntries(rows)));
  if (errors.length) {
    console.log(`\n${errors.length} errors:\n${[...new Set(errors)].join('\n')}`);
    process.exitCode = 1;
  }
}
