/**
 * Tables of `bench/server-browser.ts` results (its `--json` files): one file
 * gives its numbers, two give the first against the second (`before → after`).
 *
 *   bun bench/lib/server-browser-report.ts <before.jsonl> [after.jsonl]
 */
import { readFileSync } from 'node:fs';

type Row = Record<string, any>;
const [first, second] = process.argv.slice(2);
if (!first) { console.error('usage: bun bench/lib/server-browser-report.ts <before.jsonl> [after.jsonl]'); process.exit(2); }
const load = (file: string): Row[] => readFileSync(file, 'utf8').split('\n').filter(Boolean).map(line => JSON.parse(line) as Row);
const before = load(first), after = second ? load(second) : null;
const key = (row: Row) => row.shapes ? `shapes:${row.who}:${row.shapes}` : row.relay ? `relay:${row.relay}` : row.idle ? 'idle' : `${row.size}:${row.dpr}:${row.page}`;
const index = (rows: Row[]) => new Map(rows.map(row => [key(row), row]));
const was = index(before), now = after ? index(after) : null;
const get = (row: Row | undefined, path: string): number | undefined => {
  let value: any = row;
  for (const part of path.split('.')) value = value?.[part];
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
};
const cell = (k: string, path: string, unit = '') => {
  const a = get(was.get(k), path), b = now ? get(now.get(k), path) : undefined;
  const show = (v: number | undefined) => v === undefined ? '–' : `${Math.round(v * 10) / 10}${unit}`;
  return now ? `${show(a)} → ${show(b)}` : show(a);
};
const table = (title: string, rows: string[], columns: [string, string, string?][]) => {
  const keys = rows.filter(k => columns.some(([, path]) => get(was.get(k), path) !== undefined || (now && get(now.get(k), path) !== undefined)));
  if (keys.length === 0) return;
  console.log(`\n### ${title}\n`);
  console.log(`| | ${columns.map(([name]) => name).join(' | ')} |`);
  console.log(`|---|${columns.map(() => '---:').join('|')}|`);
  for (const k of keys) console.log(`| ${k.replaceAll(':', ' ')} | ${columns.map(([, path, unit]) => cell(k, path, unit)).join(' | ')} |`);
};

const views = [...new Set([...before, ...(after ?? [])].filter(row => row.page && row.size).map(key))];
const of = (page: string) => views.filter(k => k.endsWith(`:${page}`));
table('Gestures to picture (ms, median / p90)', views, [
  ['click', 'click.median'], ['click p90', 'click.p90'], ['key', 'key.median'], ['key p90', 'key.p90'],
  ['burst last key', 'burst.median'], ['wheel', 'wheel.median'], ['wheel p90', 'wheel.p90'],
]);
table('Where a click\'s time goes (ms, medians)', views, [
  ['ui', 'click.steps.ui'], ['to page', 'click.steps.toPage'], ['draw', 'click.steps.draw'], ['chrome', 'click.steps.chrome'],
  ['core', 'click.steps.core'], ['decode', 'click.steps.decode'], ['paint', 'click.steps.paint'],
]);
table('Scrolling (continuous wheel or finger)', [...of('text'), ...of('wide'), ...of('scripts')], [
  ['pictures/s', 'scroll.paintsPerS'], ['new/s', 'scroll.freshPerS'], ['half-size share', 'scroll.smallShare'], ['age ms', 'scroll.ageMedian'],
  ['KiB/s', 'scroll.kibPerS'], ['sharp again ms', 'settle.at'], ['Chromium %', 'scroll.chromeCpu'], ['viewer %', 'scroll.viewerCpu'],
]);
table('Motion (animation, video, busy page)', [...of('anim'), ...of('video'), ...of('scripts')], [
  ['page fps', 'motion.pageFps'], ['pictures/s', 'motion.paintsPerS'], ['new/s', 'motion.freshPerS'], ['age ms', 'motion.ageMedian'], ['age p90', 'motion.ageP90'],
  ['KiB/s', 'motion.kibPerS'], ['KiB/picture', 'motion.kibPerPicture'], ['width', 'motion.width'], ['Chromium %', 'motion.chromeCpu'], ['core %', 'motion.coreCpu'], ['viewer %', 'motion.viewerCpu'],
  ['page read p90', 'motion.pageReadP90'],
]);
table('Drag on the pad', of('form'), [
  ['pictures/s', 'drag.paintsPerS'], ['new/s', 'drag.freshPerS'], ['age ms', 'drag.ageMedian'], ['age p90', 'drag.ageP90'], ['Chromium %', 'drag.chromeCpu'],
]);
table('At rest (page shown, nobody moves)', views, [
  ['pictures/s', 'rest.paintsPerS'], ['Chromium %', 'rest.chromeCpu'], ['Chromium MiB', 'rest.chromeMiB'], ['core %', 'rest.coreCpu'], ['core MiB', 'rest.coreMiB'],
]);
table('Nobody watching', ['idle'], [
  ['awake Chromium %', 'idle.awake.chromeCpu'], ['asleep Chromium %', 'idle.asleep.chromeCpu'], ['awake MiB', 'idle.awake.chromeMiB'], ['asleep MiB', 'idle.asleep.chromeMiB'],
  ['core % awake', 'idle.awake.coreCpu'], ['core % asleep', 'idle.asleep.coreCpu'],
]);
table('Through the group relay (scripted viewer, animated page)', ['relay:direct', 'relay:relay'], [
  ['pictures/s', 'picturesPerS'], ['KiB/s', 'kibPerS'], ['input trip ms', 'inputTripMedian'], ['p90', 'inputTripP90'],
]);
const shapes = [...new Set([...before, ...(after ?? [])].filter(row => row.shapes).map(key))];
table('Shapes (geometry page)', shapes, [
  ['pictures', 'paints'], ['distorted', 'distorted'], ['worst shown %', 'worstShown'], ['worst sent %', 'worstPicture'], ['box vs canvas %', 'stretch'],
]);
