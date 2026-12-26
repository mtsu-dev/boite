/**
 * How long the desktop app takes to be usable: from spawning the shell
 * executable to the core answering, to the page's first paint, and to the UI
 * holding its data (`performance.mark('boite:ready')` in the store). The shell
 * runs hidden on a fresh data directory, and the page is read over the WebView2
 * debugging port, so nothing reaches the screen.
 *
 *   bun run bench/startup.ts [--runs 7] [--exe path/to/boite-shell.exe] [--core-command "bun path/to/main.js"]
 *
 * `--core-command` is handed to the shell as `BOITE_CORE_COMMAND`, to time a
 * core other than the sidecar beside the executable. The shell splits it on
 * whitespace, so neither path in it may hold a space.
 *
 * The first run of a fresh WebView2 profile pays for creating the profile, so
 * every run here is that cold case. Medians are what to quote.
 *
 *   bun run bench/startup.ts --again [--runs 7] [--resident | --crash] [--against path/to/another/boite-shell.exe] [--json out.json]
 *
 * is the launch of every other day: the folder holds the long conversation of
 * `tests/e2e/lib/long-thread.ts`, a first launch opened it, and each run opens
 * the app again on that folder and profile, up to a key typed in the
 * conversation's field. With `--resident` the core of the launch before still
 * runs, as it does for whoever closed the window; without, the shell starts one.
 * With `--crash` the app stays open, words typed in the field, and its core is
 * killed at each run instead: how long until everything is whole again.
 * With `--against` each run is done on that other app, its core beside it, then
 * on this one.
 * What the page drew before the bench reached it comes from the browser's own
 * record of its paints, and reads "by" its first look otherwise.
 */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { BrowserPage, freePort } from '../tests/e2e/lib/cdp.ts';
import { freshDataDir, killProcessTree, removeDirectory } from '../tests/e2e/lib/core.ts';
import { startCoreWithLongThread } from '../tests/e2e/lib/long-thread.ts';
import { WATCH, type Cut } from './lib/cut-probe.ts';
import { holds, KEY, PROBE, type Marks } from './lib/restore-probe.ts';

function flag(name: string, fallback: string): string {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? fallback : (process.argv[at + 1] ?? fallback);
}

const ROOT = join(import.meta.dir, '..');
const EXE = flag('exe', process.env.BOITE_E2E_SHELL_EXE ?? join(ROOT, 'apps', 'shell', 'src-tauri', 'target', 'release', 'boite-shell.exe'));
const RUNS = Number(flag('runs', '7'));
const CORE_COMMAND = flag('core-command', '');
if (process.argv.at(-1) === '--core-command' || CORE_COMMAND.startsWith('--')) throw new Error('--core-command needs a value: the command that starts the core');

interface Run {
  coreMs: number;
  paintMs: number;
  readyMs: number;
}

function environment(dataDir: string, port: number): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [key, value] of Object.entries(process.env)) if (value !== undefined) env[key] = value;
  delete env.BOITE_CORE_COMMAND;
  if (CORE_COMMAND !== '') env.BOITE_CORE_COMMAND = CORE_COMMAND;
  env.BOITE_SHELL_HIDDEN = '1';
  env.BOITE_CORE_RESIDENT = '0';
  env.BOITE_DATA_DIR = dataDir;
  env.BOITE_TELEMETRY_URL = '';
  env.BOITE_ECHO = '1';
  env.BOITE_HOST_AGENTS = '0';
  env.BOITE_SHELL_DEBUG_PORT = String(port);
  env.WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = `--remote-debugging-port=${port} --remote-allow-origins=* --mute-audio --use-angle=d3d11`;
  return env;
}

async function once(): Promise<Run> {
  const dataDir = freshDataDir();
  const port = await freePort();
  const env = environment(dataDir, port);
  const spawnedAt = Date.now();
  const started = performance.now();
  const proc = Bun.spawn({ cmd: [EXE], env, stdout: 'ignore', stderr: 'ignore', windowsHide: true });
  let corePid = 0;
  let page: BrowserPage | undefined;
  try {
    let coreMs = 0;
    const corePath = join(dataDir, 'core.json');
    const deadline = Date.now() + 30_000;
    while (coreMs === 0) {
      try {
        const file = JSON.parse(await Bun.file(corePath).text()) as { port: number; pid: number };
        const response = await fetch(`http://127.0.0.1:${file.port}/health`, { signal: AbortSignal.timeout(500) });
        if (response.ok) {
          coreMs = performance.now() - started;
          corePid = file.pid;
        }
      } catch {
        /* not there yet */
      }
      if (Date.now() > deadline) throw new Error('the shell never produced a healthy core');
      if (coreMs === 0) await Bun.sleep(4);
    }

    page = await BrowserPage.attach(port);
    // The store's own mark when the build has one; on an older build, the first
    // run card, which only a loaded store on an empty data directory draws.
    const probe = `new Promise((resolve) => {
      const answer = (ready) => resolve({
        paint: performance.timeOrigin + (performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? 0),
        ready
      });
      const look = () => {
        const mark = performance.getEntriesByName('boite:ready')[0];
        if (mark) { answer(performance.timeOrigin + mark.startTime); return true; }
        if (document.querySelector('[data-testid="first-run"]')) { answer(performance.timeOrigin + performance.now()); return true; }
        return false;
      };
      if (look()) return;
      const observer = new MutationObserver(() => { if (look()) observer.disconnect(); });
      observer.observe(document.documentElement, { childList: true, subtree: true });
    })`;
    // The shell swaps its waiting page for the core's once the core answers: a
    // probe caught by that navigation is asked again on the page that replaced it.
    let timing: { paint: number; ready: number } | undefined;
    while (timing === undefined) {
      try {
        // The probe's own limit is the CDP call's 20 s: the run's deadline ends it sooner, and `finally` then closes what was started.
        let timer: ReturnType<typeof setTimeout> | undefined;
        const expired = new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new Error('the UI never reported ready before the deadline')), Math.max(0, deadline - Date.now()));
        });
        timing = await Promise.race([page.evaluate<{ paint: number; ready: number }>(probe), expired]).finally(() => clearTimeout(timer));
      } catch (error) {
        if (!String(error).includes('context') || Date.now() > deadline) throw error;
        await Bun.sleep(10);
      }
    }
    return { coreMs, paintMs: timing.paint - spawnedAt, readyMs: timing.ready - spawnedAt };
  } finally {
    await page?.close().catch(() => undefined);
    killProcessTree(proc.pid);
    if (corePid !== 0) killProcessTree(corePid);
    await Bun.sleep(300);
    await removeDirectory(dataDir);
  }
}

function median(values: number[]): number {
  const sorted = [...values].sort((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? (sorted[middle] as number) : ((sorted[middle - 1] as number) + (sorted[middle] as number)) / 2;
}

if (!existsSync(EXE)) throw new Error(`${EXE} is missing: bun run --cwd apps/shell tauri build --no-bundle, then bun run stage:core`);

/** What the shell wrote in its log since `from`, in ms after it: its steps, its core. */
function steps(dataDir: string, from: number): string[] {
  const log = join(dataDir, 'logs', 'shell.0.ndjson');
  const lines = existsSync(log) ? readFileSync(log, 'utf8').split('\n').filter((line) => line.endsWith('}')) : [];
  return lines.map((line) => JSON.parse(line) as { at: string | number; event: string; msg?: string; message?: string }).map((line) => ({ ...line, ms: new Date(line.at).getTime() - from }))
    .filter((line) => line.ms >= 0).map((line) => `${String(line.ms).padStart(6)} ${line.event} ${line.msg ?? line.message ?? ''}`);
}

/** The browser's record of what it drew, kept from before the bench reached the page. */
const DRAWN = `new Promise((resolve) => {
  const seen = { paints: [], shifts: [], long: [] };
  const name = (node) => node?.closest?.('[data-testid]')?.dataset.testid ?? node?.nodeName ?? null;
  const watch = (type, take) => { const observer = new PerformanceObserver((list) => { for (const entry of list.getEntries()) take(entry); }); observer.observe({ type, buffered: true }); return observer; };
  const watchers = [
    watch('largest-contentful-paint', (entry) => seen.paints.push({ at: Math.round(entry.startTime), size: entry.size, in: name(entry.element), text: entry.element?.textContent?.trim().slice(0, 60) ?? null })),
    watch('layout-shift', (entry) => seen.shifts.push({ at: Math.round(entry.startTime), value: entry.value, of: entry.sources.map((source) => name(source.node)) })),
    watch('longtask', (entry) => seen.long.push({ at: Math.round(entry.startTime), ms: Math.round(entry.duration) })),
  ];
  setTimeout(() => {
    for (const one of watchers) one.disconnect();
    resolve({ ...seen, marks: performance.getEntriesByType('mark').filter((mark) => mark.name.startsWith('boite')).map((mark) => ({ name: mark.name, at: Math.round(mark.startTime) })),
      scripts: performance.getEntriesByType('resource').filter((entry) => /[.]js/.test(entry.name)).map((entry) => ({ name: entry.name.split('/').at(-1), at: Math.round(entry.startTime), till: Math.round(entry.responseEnd), bytes: entry.decodedBodySize })) });
  }, 100);
})`;
interface Drawn { paints: { at: number; size: number; in: string | null; text: string | null }[]; shifts: { at: number; value: number; of: string[] }[]; long: { at: number; ms: number }[]; marks: { name: string; at: number }[]; scripts: { name: string; at: number; till: number; bytes: number }[] }

/** Every figure in ms from the spawn of the shell. */
interface Again { page: number; core: number; looked: number; paint: number | null; transcript: number | null; composer: number | null; focus: number | null; typed: number | null; ready: number | null; send: number | null; kept: boolean; drawn: Drawn; steps: string[] }
interface Opened { page: BrowserPage; port: number; spawnedAt: number; coreMs: number; close(): Promise<void> }

async function openShell(exe: string, dataDir: string, resident: boolean): Promise<Opened> {
  const port = await freePort();
  const env = { ...environment(dataDir, port), BOITE_CORE_RESIDENT: resident ? '1' : '0' };
  const spawnedAt = Date.now();
  const proc = Bun.spawn({ cmd: [exe], env, stdout: 'ignore', stderr: 'ignore', windowsHide: true });
  let corePid = 0;
  const answered = (async () => {
    for (const deadline = Date.now() + 60_000; Date.now() < deadline; await Bun.sleep(4)) {
      try {
        const file = JSON.parse(await Bun.file(join(dataDir, 'core.json')).text()) as { port: number; pid: number };
        if ((await fetch(`http://127.0.0.1:${file.port}/health`, { signal: AbortSignal.timeout(500) })).ok) { corePid = file.pid; return Date.now() - spawnedAt; }
      } catch { /* not there yet */ }
    }
    throw new Error('the shell never produced a healthy core');
  })();
  const close = async () => {
    // The core of a window that was closed is a child of its shell: only the shell goes.
    if (resident) proc.kill('SIGKILL'); else killProcessTree(proc.pid);
    if (!resident && corePid !== 0) killProcessTree(corePid);
    await Bun.sleep(1_000);
  };
  try {
    const page = await BrowserPage.attach(port);
    await page.evaluate(PROBE);
    return { page, port, spawnedAt, coreMs: await answered, close: async () => { await page.close().catch(() => undefined); await close(); } };
  } catch (error) {
    await close();
    throw error;
  }
}

/** One of the apps compared, with a folder of its own that a first launch left on the long conversation. */
interface App { tree: string; exe: string; dataDir: string; long: string }

/** The core killed under an open window, 11 s after the page last had it back. */
async function crash(page: BrowserPage, dataDir: string): Promise<Cut & { from: number; core: number; kept: boolean }> {
  await Bun.sleep(11_000);
  const held = () => JSON.parse(readFileSync(join(dataDir, 'core.json'), 'utf8')) as { port: number; pid: number };
  const { pid } = held();
  await page.evaluate(WATCH);
  const killedAt = Date.now();
  killProcessTree(pid);
  let core = 0;
  for (const deadline = killedAt + 60_000; core === 0 && Date.now() < deadline; await Bun.sleep(5)) {
    try { const next = held(); if (next.pid !== pid && (await fetch(`http://127.0.0.1:${next.port}/health`, { signal: AbortSignal.timeout(500) })).ok) core = Date.now() - killedAt; } catch { /* not there yet */ }
  }
  await page.waitFor('window.__cut.live !== null', 60_000).catch(() => undefined);
  await Bun.sleep(1_000);
  const cut = await page.evaluate<Cut & { from: number }>('(() => { window.__cut.stop(); return window.__cut; })()');
  const at = (value: number | null) => value === null ? null : Math.round(value - cut.from);
  const kept = await page.evaluate<boolean>(`document.querySelector('[data-testid="composer-input"]')?.value === 'words in the field'`);
  return { ...cut, core, lost: at(cut.lost), ready: at(cut.ready), live: at(cut.live), kept };
}

async function crashes(apps: App[]): Promise<void> {
  const opened: Opened[] = [], runs = apps.map((): Awaited<ReturnType<typeof crash>>[] => []);
  try {
    for (const { exe, dataDir } of apps) {
      const one = await openShell(exe, dataDir, false);
      opened.push(one);
      await one.page.waitFor('window.__restore?.send !== undefined && document.querySelector(\'[data-testid="timeline"] [data-mid^="msg_fixture"]\')', 60_000);
      await Bun.sleep(2_000);
      await one.page.type('[data-testid="composer-input"]', 'words in the field');
    }
    for (let index = 0; index < RUNS; index += 1) {
      for (const [at, { tree, dataDir }] of apps.entries()) {
        const { said, ...run } = await crash(opened[at]!.page, dataDir);
        runs[at]!.push({ ...run, said });
        console.log(`crash ${tree} ${index + 1}: ${JSON.stringify(run)}${index === 0 ? `\n    ${said.join('\n    ')}` : ''}`);
      }
    }
  } finally { for (const one of opened) await one.close(); }
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} crashes of the core under an open window, medians (worst)\n| kill to | ${apps.map(({ tree }) => tree).join(' | ')} |\n| --- |${' ---: |'.repeat(apps.length)}`);
  for (const [key, name] of [['lost', 'the page knows'], ['core', 'next core answering /health'], ['ready', 'page connected'], ['live', 'Send live'], ['changes', 'changes drawn']] as const) console.log(`| ${name} | ${runs.map((all) => middle(all.map((run) => run[key]))).join(' | ')} |`);
  console.log(`| words kept | ${runs.map((all) => `${all.filter((run) => run.kept).length}/${all.length}`).join(' | ')} |`);
}

/** The median and the worst of what came, and how often it never did. */
function middle(all: (number | null)[]): string {
  const values = all.filter((value): value is number => value !== null);
  return `${values.length === 0 ? 'never' : `${Math.round(median(values))} (${Math.max(...values)})`}${values.length < all.length ? `, never in ${all.length - values.length}` : ''}`;
}

/** A folder with the long conversation, opened once by `exe` and closed. */
async function prepare(tree: string, exe: string, resident: boolean): Promise<App> {
  const { core: { dataDir, stop }, long } = await startCoreWithLongThread({});
  await stop({ keepDataDir: true });
  const { page, close } = await openShell(exe, dataDir, resident);
  try {
    const row = `[data-testid="thread-row"][data-thread-id="${long}"]`;
    await page.waitFor(`document.querySelector('${row}')`, 60_000);
    await page.click(row);
    await page.waitFor('document.querySelector(\'[data-testid="timeline"] [data-mid^="msg_fixture"]\')', 60_000);
    await page.waitFor(holds(long), 30_000);
    await page.waitFor(`performance.getEntriesByName('boite:startup-list').some(entry => entry.detail?.open === '${long}')`, 30_000);
    // The browser writes what the page stored a few seconds after it.
    await Bun.sleep(8_000);
  } finally { await close(); }
  return { tree, exe, dataDir, long };
}

async function launch({ exe, dataDir, long }: App, resident: boolean): Promise<Again> {
  const { page, spawnedAt, coreMs, close } = await openShell(exe, dataDir, resident);
  try {
    const field = `document.querySelector('[data-testid="composer-input"]')`;
    const origin = await page.evaluate<number>('performance.timeOrigin') - spawnedAt, looked = await page.evaluate<number>('performance.now()');
    for (const deadline = Date.now() + 30_000; Date.now() < deadline && !(await page.evaluate<boolean>('window.__restore?.typed != null')); await Bun.sleep(5)) {
      await page.evaluate(`window.__restore === undefined && ${PROBE}`);
      if (!(await page.evaluate<boolean>(`!!${field} && document.activeElement === ${field}`))) continue;
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: KEY, code: `Key${KEY.toUpperCase()}`, text: KEY, unmodifiedText: KEY });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: KEY, code: `Key${KEY.toUpperCase()}` });
    }
    await page.waitFor('window.__restore.transcript !== null && window.__restore.send !== null && window.__restore.ready !== null', 30_000).catch(() => undefined);
    await Bun.sleep(1_000);
    const marks = await page.evaluate<Marks>('window.__restore'), drawn = await page.evaluate<Drawn>(DRAWN);
    const kept = await page.evaluate<boolean>(`${field}?.value === '${KEY}' && ${field}.closest('[data-testid="composer"]')?.dataset.composerThread === '${long}'`);
    const at = (value: number | null) => value === null ? null : Math.round(origin + value);
    await page.evaluate(`(() => { const el = ${field}; el.value = ''; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await Bun.sleep(6_000);
    return { page: Math.round(origin), core: coreMs, looked: at(looked)!, paint: at(marks.fcp), transcript: at(marks.transcript), composer: at(marks.composer), focus: at(marks.focus), typed: at(marks.typed), ready: at(marks.ready), send: at(marks.send), kept, drawn, steps: steps(dataDir, spawnedAt) };
  } finally { await close(); }
}

async function again(): Promise<void> {
  const resident = process.argv.includes('--resident'), against = flag('against', '');
  const apps: App[] = [];
  const results: Again[][] = [];
  try {
    if (against !== '') apps.push(await prepare('before', against, resident));
    apps.push(await prepare('after', EXE, resident));
    if (process.argv.includes('--crash')) return await crashes(apps);
    results.push(...apps.map((): Again[] => []));
    for (let index = 0; index < RUNS; index += 1) {
      for (const [at, app] of apps.entries()) {
        const run = await launch(app, resident);
        results[at]!.push(run);
        const { drawn: _, steps: __, ...numbers } = run;
        console.log(`run ${app.tree} ${index + 1}: ${JSON.stringify(numbers)}`);
      }
    }
  } finally {
    for (const { dataDir } of apps) {
      try { killProcessTree((JSON.parse(readFileSync(join(dataDir, 'core.json'), 'utf8')) as { pid: number }).pid); } catch { /* no core runs there */ }
      await Bun.sleep(500);
      await removeDirectory(dataDir);
    }
  }
  const last = results.at(-1)!.at(-1)!;
  console.log(`\nthe last run, ms from the spawn (the page's own from its navigation, ${last.page} ms after it)\n${last.steps.join('\n')}`);
  for (const [name, lines] of Object.entries(last.drawn)) console.log(`${name}: ${lines.map((line: object) => JSON.stringify(line)).join('\n  ')}`);
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} launches again, ${resident ? 'the core still runs' : 'no core runs'}, medians (worst)\n| spawn to | ${apps.map(({ tree }) => tree).join(' | ')} |\n| --- |${' ---: |'.repeat(apps.length)}`);
  for (const [key, name] of [['page', "the page's navigation"], ['core', 'core answering /health'], ['paint', 'first contentful paint'], ['transcript', 'conversation drawn'], ['composer', 'field drawn'], ['focus', 'field takes keys'], ['typed', 'key typed'], ['ready', 'the machine\'s own list'], ['send', 'Send live']] as const) {
    console.log(`| ${name} | ${results.map((runs) => middle(runs.map((run) => run[key]))).join(' | ')} |`);
  }
  console.log(`| key kept | ${results.map((runs) => `${runs.filter((run) => run.kept).length}/${runs.length}`).join(' | ')} |`);
  const out = flag('json', '');
  if (out !== '') writeFileSync(out, JSON.stringify(results, null, 2));
}

if (process.argv.includes('--again')) { await again(); process.exit(0); }
const runs: Run[] = [];
for (let index = 0; index < RUNS; index += 1) {
  const run = await once();
  runs.push(run);
  console.log(`run ${index + 1}: core ${Math.round(run.coreMs)} ms, first paint ${Math.round(run.paintMs)} ms, ui ready ${Math.round(run.readyMs)} ms`);
}
console.log(`\n${EXE}\ncore: ${CORE_COMMAND === '' ? 'the sidecar beside it' : CORE_COMMAND}\n${new Date().toISOString().slice(0, 10)}, ${RUNS} runs, medians, fresh WebView2 profile each run`);
console.log('| spawn to | ms |\n| --- | ---: |');
console.log(`| core answering /health | ${Math.round(median(runs.map((run) => run.coreMs)))} |`);
console.log(`| first contentful paint | ${Math.round(median(runs.map((run) => run.paintMs)))} |`);
console.log(`| UI holding its data | ${Math.round(median(runs.map((run) => run.readyMs)))} |`);
