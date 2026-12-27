/**
 * What a page that stays in sight costs the PC while the person does something else: a window beside a game or an
 * editor, with nothing at work and while an answer streams. Each build of the interface has a core and a browser of its
 * own; they are measured in turns, so both stand under the same load. In headless Chrome with no graphics card, whose
 * work the processor does then.
 *
 *   bun bench/page-aside.ts <boite> <built interface> [<another>] [--seconds 5] [--runs 5] [--shots <folder>]
 */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { pairingUrlOf } from '../tests/e2e/lib/core.ts';
import { costs, processes, woke, type Cost, type Known } from './lib/at-rest.ts';
import { startRustCore, type RustCore } from './lib/rust-core.ts';

const { values: options, positionals: [binary, ...uis] } = parseArgs({
  allowPositionals: true, options: { seconds: { type: 'string', default: '5' }, runs: { type: 'string', default: '5' }, shots: { type: 'string' } },
});
assert(binary && uis.length > 0, 'give the path of boite and the folder of a built interface');
const [SECONDS, RUNS] = [Number(options.seconds), Number(options.runs)];
const root = mkdtempSync(join(tmpdir(), 'boite-aside-'));

interface Side { of: string; core: RustCore; page: BrowserPage; stream: () => Promise<void> }
const sides: Side[] = [];

async function begin(ui: string, of: string): Promise<void> {
  const dir = join(root, of);
  mkdirSync(join(dir, 'work'), { recursive: true });
  mkdirSync(join(dir, 'data'));
  const core = await startRustCore(resolve(binary!), join(dir, 'data'), { HOME: dir, USERPROFILE: dir, BOITE_UI_DIR: resolve(ui) });
  const client = await core.connect();
  const call = client.call as unknown as (method: string, params: unknown) => Promise<any>;
  const project = await call('projects.add', { path: join(dir, 'work') });
  const account = (await call('accounts.list', {})).find((one: any) => one.providerId === 'echo');
  const { id: threadId } = await call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default' });
  await call('turns.start', { threadId, prompt: 'hello' });
  const page = await BrowserPage.launch({ url: pairingUrlOf(core), windowSize: { width: 1440, height: 900 } });
  sides.push({ of, core, page, stream: async () => {
    // Word after word, forty a second, as a quick model writes: four paragraphs a second, for longer than all the windows.
    const paragraphs = 4 * (60 + 2 * uis.length * RUNS * (SECONDS + 1));
    await call('turns.start', { threadId, prompt: `/slow 25\n${'Streaming bench paragraph with enough words to wrap across the column.\n\n'.repeat(paragraphs)}` });
    await page.waitFor(`document.querySelectorAll('.prose.live .paragraph').length >= 2`, 60_000);
  } });
  await page.waitFor(`document.querySelector('[data-testid=thread-row]')`, 60_000);
  await page.evaluate(`document.querySelector('[data-testid=thread-row]').click()`);
  await page.waitFor(`document.querySelector('[data-testid=message]')`);
  // Headless Chrome moves no focus between its windows: the page is told that it has it.
  await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
}

/** Tells the page what a switch to another program tells it. */
async function focus(page: BrowserPage, yes: boolean): Promise<void> {
  await page.evaluate(yes
    ? `(() => { delete document.hasFocus; window.dispatchEvent(new Event('focus')); window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Shift' })); })()`
    : `(() => { document.hasFocus = () => false; window.dispatchEvent(new Event('blur')); })()`);
  await page.waitFor(`document.documentElement.hasAttribute('data-at-rest') === ${!yes}`);
}

/** What is measured is an answer that is seen: it goes on, and the end of it stays in view. */
const isAtEnd = `document.querySelector('.prose.live') !== null && (() => { const box = document.querySelector('[data-testid=timeline]'); return box.scrollHeight - box.scrollTop - box.clientHeight < 120; })()`;

const kind = ({ command }: Known): string => /--type=([\w-]+)/.exec(command)?.[1] ?? 'browser';
const median = (values: number[]): number => values.toSorted((a, b) => a - b)[values.length >> 1]!;
const both = (values: number[], digits = 0): string => `${median(values).toFixed(digits)} [${Math.max(...values).toFixed(digits)}]`;

async function measure(work: string, focused: boolean): Promise<void> {
  const all = await processes();
  const families = sides.map(({ page }) => {
    const family = new Map<number, string>();
    for (let next = all.filter((one) => one.pid === page.pid); next.length > 0; next = all.filter((one) => next.some((above) => above.pid === one.parent) && !family.has(one.pid))) next.forEach((one) => family.set(one.pid, kind(one)));
    return family;
  });
  const runs = sides.map(() => ({ page: [] as number[], all: [] as number[], wakes: [] as number[] }));
  for (const { page } of sides) await focus(page, focused);
  await Bun.sleep(1_000);
  for (let run = 0; run < RUNS; run++) {
    for (const [index] of sides.entries()) {
      const family = families[index]!;
      const [before, at] = [await costs([...family.keys()]), performance.now()];
      await Bun.sleep(SECONDS * 1000);
      const [after, seconds] = [await costs([...family.keys()]), (performance.now() - at) / 1000];
      const sum = { page: 0, all: 0, wakes: 0 };
      for (const [pid, role] of family) {
        const [a, b]: (Cost | undefined)[] = [before.get(pid), after.get(pid)];
        if (!a || !b) continue;
        sum.all += b.cpuMs - a.cpuMs;
        if (role === 'renderer') { sum.page += b.cpuMs - a.cpuMs; sum.wakes += woke(a, b); }
      }
      for (const key of ['page', 'all', 'wakes'] as const) runs[index]![key].push(sum[key] / seconds);
    }
  }
  for (const [index, { of, page }] of sides.entries()) {
    if (work === 'streaming') assert(await page.evaluate(isAtEnd), `${of}: the answer ended or went out of view`);
    const { page: own, all: every, wakes } = runs[index]!;
    console.log(`| ${work} | ${focused ? 'in front' : 'beside'} | ${of} | ${both(own)} | ${both(every)} | ${both(wakes)} |`);
    if (options.shots) await page.screenshot(join(options.shots, `${work}-${focused ? 'front' : 'beside'}-${of}.png`));
  }
}

try {
  for (const [index, ui] of uis.entries()) await begin(ui, String.fromCharCode(65 + index));
  console.log(`${process.platform}, ${RUNS} windows of ${SECONDS} s in turns, a second, median [worst]`);
  console.log('| Work | The window is | Of | Page CPU ms | Whole browser CPU ms | Page wakes |\n|---|---|---|---:|---:|---:|');
  for (const focused of [true, false]) await measure('nothing', focused);
  for (const { stream } of sides) await stream();
  for (const focused of [true, false]) await measure('streaming', focused);
} finally {
  for (const { page, core } of sides) { await page.close(); await core.stop(); }
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
process.exit(0);
