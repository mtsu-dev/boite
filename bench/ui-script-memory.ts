/**
 * What the page's scripts cost the renderer: which production chunks a cold
 * start loads and which more opening a conversation adds, how many of their
 * characters fall past Latin-1, and the renderer's memory with them. A V8 or
 * JavaScriptCore string holding one character past U+00FF stores every
 * character in two bytes, the script's source included, so a single `→` in a
 * megabyte chunk keeps two megabytes where one would do.
 * docs/internals/performance.md, "Script text at launch".
 *
 * Run: bun bench/ui-script-memory.ts [--bundle packages/ui/dist] [--runs 5] [--phone | --android <emulator serial>] [--json <out.json>] [--shots <dir>]
 *
 * Each run starts a real core on a fresh data directory that serves the bundle,
 * gives it one echo conversation with a finished turn (Markdown, a list and a
 * code block), then opens the page in a fresh headless Chrome profile: "cold"
 * is measured once the sidebar lists the conversation, "open" once its answer
 * shows. Both are taken after two garbage collections and 5 s of quiet.
 *
 * - `chunks`: the scripts the page and its workers requested (Network domain,
 *   workers attached), with each one's UTF-16 length and whether it holds a
 *   character past U+00FF; `source` is what their text takes as a one-byte or
 *   a two-byte string.
 * - `parkable`: Blink's `parkable_strings` memory dump, where a fetched
 *   script's decoded text lives while V8 compiles from it and keeps it for
 *   lazy functions (`original_size` before any compression).
 * - `private`: the page renderer's private bytes (Linux `smaps_rollup`
 *   Private_Clean + Private_Dirty, Windows PrivateMemorySize64).
 * - `v8`: the V8 heap's used size.
 *
 * `--phone` emulates a 390 x 844 touch screen at 3x and starts Chrome with
 * `--enable-low-end-device-mode`, as Android runs on a phone with 1 GB or less.
 * `--android emulator-5554` drives Chrome on that emulator (`ADB` names the
 * executable), low-end mode on, its profile cleared before each run: see
 * `androidBrowser`. It refuses any other device, whose Chrome data it would
 * erase.
 */
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { ONBOARDING_STORAGE_KEY, ONBOARDING_VERSION } from '../packages/ui/src/lib/onboarding.ts';
import { connect } from '../packages/core/src/client.ts';
import { findBrowser, freePort } from '../tests/e2e/lib/cdp.ts';
import { pairingUrlOf, startCore } from '../tests/e2e/lib/core.ts';
import { answerOf, type BlindPhase, blindPhaseMissing, entryScript, navigated, openRequest } from './lib/blind-phase.ts';
import { median } from './lib/report.ts';

const argv = process.argv.slice(2);
const option = (name: string): string | undefined => {
  const at = argv.indexOf(`--${name}`);
  return at < 0 ? undefined : argv[at + 1];
};
const BUNDLE = resolve(option('bundle') ?? join(import.meta.dir, '..', 'packages', 'ui', 'dist'));
const RUNS = Number(option('runs') ?? 5);
const PHONE = argv.includes('--phone');
const JSON_OUT = option('json');
const SHOTS = option('shots');
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
/** `--android <serial>`: Chrome on that emulator instead of a headless Chrome here. */
const ANDROID = argv.includes('--android') ? option('android') ?? '' : undefined;
if (ANDROID !== undefined && !/^emulator-\d+$/.test(ANDROID)) {
  throw new Error(`--android: expected an emulator's serial such as emulator-5554, got ${JSON.stringify(ANDROID)}: the bench clears Chrome's data on it`);
}
const ADB = process.env.ADB ?? 'adb';
const CHROME = 'com.android.chrome';
/** How long an Android page gets to boot before it is measured, in ms. */
const ANDROID_WAIT = Number(process.env.BENCH_ANDROID_WAIT ?? 25_000);
const SIZE = PHONE ? { width: 390, height: 844 } : { width: 1280, height: 860 };
const SETUP = `try { localStorage.setItem(${JSON.stringify(ONBOARDING_STORAGE_KEY)}, ${JSON.stringify(JSON.stringify({ version: ONBOARDING_VERSION, at: 0 }))}); } catch {}`;
const PROMPT = [
  '## Plan',
  '',
  'The parser reads the **whole file** before it checks the `imports`:',
  '',
  '1. Read the module and its tests.',
  '2. Run the checks, then write down what failed.',
  '',
  '```ts',
  'export function sum(values: number[]): number {',
  '  return values.reduce((total, value) => total + value, 0);',
  '}',
  '```',
  '',
  '> Keep the old entry point until the callers move.',
].join('\n');

type Message = { id?: number; sessionId?: string; result?: Record<string, unknown>; error?: { message: string }; method?: string; params?: Record<string, unknown> };

/** One DevTools socket, flat sessions included. */
class Devtools {
  #id = 0;
  #pending = new Map<number, { settle: (value: Record<string, unknown>) => void; fail: (error: Error) => void }>();
  readonly events: ((message: Message) => void)[] = [];
  private constructor(private readonly socket: WebSocket) {
    socket.addEventListener('message', (event) => {
      const message = JSON.parse(String(event.data)) as Message;
      for (const listener of this.events) listener(message);
      if (typeof message.id !== 'number') return;
      const pending = this.#pending.get(message.id);
      if (!pending) return;
      this.#pending.delete(message.id);
      if (message.error) pending.fail(new Error(message.error.message));
      else pending.settle(message.result ?? {});
    });
  }
  static async open(url: string): Promise<Devtools> {
    const socket = new WebSocket(url);
    await new Promise((ready, fail) => { socket.addEventListener('open', ready); socket.addEventListener('error', fail); });
    return new Devtools(socket);
  }
  send(method: string, params: Record<string, unknown> = {}, sessionId?: string, ms = 120_000): Promise<Record<string, unknown>> {
    const id = ++this.#id;
    this.socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    return new Promise((settle, fail) => {
      const timer = setTimeout(() => { this.#pending.delete(id); fail(new Error(`${method} got no answer in ${ms / 1000} s`)); }, ms);
      this.#pending.set(id, { settle: (value) => { clearTimeout(timer); settle(value); }, fail: (error) => { clearTimeout(timer); fail(new Error(`${method}: ${error.message}`)); } });
    });
  }
  close(): void { this.socket.close(); }
}

/** UTF-16 length of a bundle file and how many of its characters fall past U+00FF. */
function chunkText(path: string): { length: number; wide: number } | null {
  const file = join(BUNDLE, path);
  if (!existsSync(file)) return null;
  const text = readFileSync(file, 'utf8');
  let wide = 0;
  for (let index = 0; index < text.length; index += 1) if (text.charCodeAt(index) > 0xff) wide += 1;
  return { length: text.length, wide };
}

interface Sample { chunks: { path: string; length: number; wide: number }[]; source: number; wideSource: number; parkable: number | null; privateBytes: number | null; v8: number }

/** Private_Clean + Private_Dirty of a Linux or Android process, from its `smaps_rollup`. */
function rollupPrivate(text: string): number {
  let bytes = 0;
  for (const key of ['Private_Clean', 'Private_Dirty']) bytes += Number(new RegExp(`^${key}:\\s+(\\d+) kB`, 'm').exec(text)?.[1] ?? 0) * 1024;
  return bytes;
}

/** A browser to measure in, with the private bytes of one of its processes. */
interface Browser { devtools: string; privateOf(pid: number): number | null; screenshot?(): Buffer; close(): Promise<void> }

/** Fresh headless Chrome on this machine. */
async function desktopBrowser(): Promise<Browser> {
  const debugPort = await freePort();
  const profile = mkdtempSync(join(tmpdir(), 'boite-script-memory-'));
  const chrome = Bun.spawn({
    cmd: [findBrowser(), '--headless=new', '--mute-audio', '--no-first-run', '--no-default-browser-check', '--disable-background-networking',
      '--lang=en-US', '--accept-lang=en-US', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1', '--remote-allow-origins=*',
      ...(process.env.CI === 'true' ? ['--disable-gpu', '--disable-software-rasterizer'] : []),
      ...(PHONE ? ['--enable-low-end-device-mode'] : []),
      `--window-size=${SIZE.width},${SIZE.height}`, `--user-data-dir=${profile}`, `--remote-debugging-port=${debugPort}`, 'about:blank'],
    stdout: 'ignore', stderr: 'ignore', windowsHide: true,
  });
  return {
    devtools: `http://127.0.0.1:${debugPort}`,
    privateOf(pid) {
      if (process.platform === 'linux') {
        try { return rollupPrivate(readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8')); } catch { return null; }
      }
      if (process.platform !== 'win32') return null;
      const answer = Bun.spawnSync({ cmd: ['powershell', '-NoProfile', '-Command', `(Get-Process -Id ${pid}).PrivateMemorySize64`], stdout: 'pipe', stderr: 'ignore', windowsHide: true });
      return Number(answer.stdout.toString().trim()) || null;
    },
    async close() {
      chrome.kill();
      await chrome.exited;
      rmSync(profile, { recursive: true, force: true });
    },
  };
}

/**
 * Chrome on the Android emulator `ANDROID` names, debuggable and rootable (a
 * `google_apis` image): its profile cleared, low-end mode on, the core reached
 * through `adb reverse`. The device must say it is an emulator before
 * anything on it changes.
 */
async function androidBrowser(corePort: number): Promise<Browser> {
  const adb = (...args: string[]): string => {
    const answer = Bun.spawnSync({ cmd: [ADB, '-s', ANDROID!, ...args], stdout: 'pipe', stderr: 'pipe', windowsHide: true });
    if (answer.exitCode !== 0) throw new Error(`adb ${args.join(' ')}: ${answer.stderr.toString().trim()}`);
    return answer.stdout.toString();
  };
  if (adb('shell', 'getprop', 'ro.boot.qemu').trim() !== '1' && adb('shell', 'getprop', 'ro.kernel.qemu').trim() !== '1') {
    throw new Error(`--android ${ANDROID}: not an emulator (ro.boot.qemu and ro.kernel.qemu are not 1), its Chrome data stays untouched`);
  }
  adb('root');
  adb('wait-for-device');
  // A screen that turns off sends Chrome to the background, where it freezes the page.
  adb('shell', 'svc', 'power', 'stayon', 'true');
  adb('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP');
  adb('shell', 'wm', 'dismiss-keyguard');
  adb('shell', 'am', 'force-stop', CHROME);
  adb('shell', 'pm', 'clear', CHROME);
  // Chrome's first notification prompt would cover the page.
  adb('shell', 'pm', 'grant', CHROME, 'android.permission.POST_NOTIFICATIONS');
  adb('shell', `echo '_ --disable-fre --no-default-browser-check --no-first-run --enable-low-end-device-mode' > /data/local/tmp/chrome-command-line`);
  adb('shell', 'chmod', '644', '/data/local/tmp/chrome-command-line');
  const debugPort = await freePort();
  // Every step runs even when one before it failed; each failure is reported.
  const undo = () => {
    const failed: unknown[] = [];
    for (const step of [['shell', 'am', 'force-stop', CHROME], ['forward', '--remove', `tcp:${debugPort}`], ['reverse', '--remove', `tcp:${corePort}`]]) {
      try { adb(...step); } catch (error) { failed.push(error); }
    }
    if (failed.length) throw new AggregateError(failed, `adb: ${failed.length} cleanup step(s) failed`);
  };
  try {
    adb('reverse', `tcp:${corePort}`, `tcp:${corePort}`);
    adb('forward', `tcp:${debugPort}`, 'localabstract:chrome_devtools_remote');
    adb('shell', 'am', 'start', '-n', `${CHROME}/com.google.android.apps.chrome.Main`, '-a', 'android.intent.action.VIEW', '-d', 'about:blank');
  } catch (error) {
    try { undo(); } catch { /* the launch error says more */ }
    throw error;
  }
  return {
    devtools: `http://127.0.0.1:${debugPort}`,
    privateOf(pid) {
      try { return rollupPrivate(adb('shell', 'cat', `/proc/${pid}/smaps_rollup`)); } catch { return null; }
    },
    // The device's screen: devtools captures a stale frame once the page lost its context.
    screenshot() {
      return Bun.spawnSync({ cmd: [ADB, '-s', ANDROID!, 'exec-out', 'screencap', '-p'], stdout: 'pipe', stderr: 'ignore', windowsHide: true }).stdout;
    },
    async close() {
      undo();
    },
  };
}

/** The largest renderer's private bytes: the page's; a spare or a new-tab page holds a few MiB. */
async function rendererPrivate(devtools: Devtools, browser: Browser): Promise<{ pid: number; bytes: number } | null> {
  const { processInfo } = await devtools.send('SystemInfo.getProcessInfo') as { processInfo: { type: string; id: number }[] };
  let best: { pid: number; bytes: number } | null = null;
  for (const { id } of processInfo.filter((entry) => entry.type === 'renderer')) {
    const bytes = browser.privateOf(id);
    if (bytes !== null && (!best || bytes > best.bytes)) best = { pid: id, bytes };
  }
  return best;
}

/** Blink's parkable strings in the renderer `pid`, from one detailed memory-infra dump. */
async function parkableStrings(devtools: Devtools, pid: number): Promise<number | null> {
  const events: { ph?: string; pid?: number; args?: { dumps?: { allocators?: Record<string, { attrs?: Record<string, { value: string }> }> } } }[] = [];
  let complete!: () => void;
  const done = new Promise<void>((settle) => { complete = settle; });
  const listener = (message: Message) => {
    if (message.method === 'Tracing.dataCollected') events.push(...(message.params?.['value'] as typeof events));
    if (message.method === 'Tracing.tracingComplete') complete();
  };
  devtools.events.push(listener);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let dumped: { success: boolean };
  try {
    await devtools.send('Tracing.start', { transferMode: 'ReportEvents', traceConfig: { includedCategories: ['disabled-by-default-memory-infra'], excludedCategories: ['*'], memoryDumpConfig: { triggers: [] } } });
    dumped = await devtools.send('Tracing.requestMemoryDump', { levelOfDetail: 'detailed' }) as { success: boolean };
    await devtools.send('Tracing.end');
    // A browser that goes away after answering Tracing.end never sends tracingComplete.
    const late = new Promise<never>((_, fail) => { timer = setTimeout(() => fail(new Error('Tracing.tracingComplete did not arrive within 30 s')), 30_000); });
    await Promise.race([done, late]);
  } finally {
    clearTimeout(timer);
    devtools.events.splice(devtools.events.indexOf(listener), 1);
  }
  if (!dumped.success) return null;
  for (const event of events) {
    const attrs = event.ph === 'v' && event.pid === pid ? event.args?.dumps?.allocators?.['parkable_strings']?.attrs : undefined;
    const original = attrs?.['original_size'] ?? attrs?.['size'];
    if (original) return parseInt(original.value, 16);
  }
  return null;
}

/**
 * One page in a fresh browser on a fresh core. `both` loads the page, then
 * clicks the conversation. On Android, whose Chrome loses the page's script
 * context after the app's first frames (no context can be evaluated in, even
 * on a new session), each phase is a page of its own measured after a fixed
 * wait: `cold` the app's address, `open` the address a notification opens a
 * conversation with (`?thread=`). Its traffic must show it reached that phase
 * (`blindPhaseMissing`), or the run stops instead of measuring another page.
 */
async function measure(mode: 'both' | 'cold' | 'open'): Promise<{ cold?: Sample; open?: Sample }> {
  const core = await startCore({ env: { BOITE_UI_DIR: BUNDLE } });
  let owner: Awaited<ReturnType<typeof connect>> | undefined;
  let launched: Browser | undefined;
  let devtools: Devtools | null = null;
  try {
    owner = await connect(core.url, core.token);
    const browserHere = launched = ANDROID === undefined ? await desktopBrowser() : await androidBrowser(core.port);
    await owner.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    const cwd = join(core.dataDir, 'project');
    mkdirSync(cwd);
    const project = await owner.call('projects.add', { path: cwd, name: 'Script memory' });
    const account = (await owner.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
    const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Parser plan' });
    const finished = owner.next('turn.finished', (event) => event.threadId === thread.id);
    await owner.call('turns.start', { threadId: thread.id, prompt: PROMPT });
    await finished;

    let version: { webSocketDebuggerUrl: string } | undefined;
    for (let attempt = 0; attempt < 100 && !version; attempt++) {
      try { version = await (await fetch(`${browserHere.devtools}/json/version`)).json() as { webSocketDebuggerUrl: string }; } catch { /* not up yet */ }
      if (!version) await Bun.sleep(100);
    }
    if (!version) throw new Error('Chrome did not answer');
    const browser = devtools = await Devtools.open(version.webSocketDebuggerUrl);
    await browser.send('Target.setDiscoverTargets', { discover: true });
    const requested = new Set<string>();
    const seen: BlindPhase = { documentStatus: null, scripts: requested, listed: false, openAnswer: null };
    /** RPC ids of the page's openings of the conversation, until the core answers them. */
    const opening = new Set<number | string>();
    const origin = new URL(core.url).origin;
    const watchNetwork = async (sessionId: string) => { await browser.send('Network.enable', {}, sessionId); };
    browser.events.push((message) => {
      const request = message.method === 'Network.requestWillBeSent' ? message.params?.['request'] as { url: string } | undefined : undefined;
      if (request) {
        const url = new URL(request.url);
        if (url.origin === origin && /\.m?js$/.test(url.pathname)) requested.add(url.pathname.replace(/^\//, ''));
      }
      if (message.method === 'Network.responseReceived' && message.params?.['type'] === 'Document') {
        const response = message.params['response'] as { url: string; status: number };
        if (new URL(response.url).origin === origin) seen.documentStatus = response.status;
      }
      const frame = message.method?.startsWith('Network.webSocketFrame') ? String((message.params?.['response'] as { payloadData?: unknown } | undefined)?.payloadData ?? '') : '';
      if (message.method === 'Network.webSocketFrameSent') {
        const id = openRequest(frame, thread.id);
        if (id !== null) opening.add(id);
      }
      if (message.method === 'Network.webSocketFrameReceived') {
        if (frame.includes(thread.id)) seen.listed = true;
        for (const id of opening) {
          const answer = answerOf(frame, id);
          if (!answer) continue;
          opening.delete(id);
          // One answered opening is enough; a later refusal does not undo it.
          if (seen.openAnswer !== 'ok') seen.openAnswer = answer;
        }
      }
      if (message.method === 'Target.targetCrashed' || message.method === 'Inspector.targetCrashed') console.error(`${message.method} ${JSON.stringify(message.params)}`);
      if (message.method === 'Target.attachedToTarget') {
        const sessionId = message.params?.['sessionId'] as string;
        void (async () => {
          await watchNetwork(sessionId).catch(() => undefined);
          await browser.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, sessionId).catch(() => undefined);
          await browser.send('Runtime.runIfWaitingForDebugger', {}, sessionId).catch(() => undefined);
        })();
      }
    });
    const { targetInfos } = await browser.send('Target.getTargets') as { targetInfos: { targetId: string; type: string }[] };
    const pageTarget = targetInfos.find((target) => target.type === 'page')!.targetId;
    const { sessionId: page } = await browser.send('Target.attachToTarget', { targetId: pageTarget, flatten: true }) as { sessionId: string };
    await browser.send('Runtime.enable', {}, page);
    await browser.send('Page.enable', {}, page);
    await watchNetwork(page);
    await browser.send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: true, flatten: true }, page);
    await browser.send('Page.addScriptToEvaluateOnNewDocument', { source: SETUP }, page);
    if (PHONE) {
      await browser.send('Emulation.setDeviceMetricsOverride', { width: SIZE.width, height: SIZE.height, deviceScaleFactor: 3, mobile: true }, page);
      await browser.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 }, page);
    }
    const evaluate = async <T>(expression: string): Promise<T> => {
      const answer = await browser.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, page) as { result?: { value?: T }; exceptionDetails?: unknown };
      if (answer.exceptionDetails) throw new Error(JSON.stringify(answer.exceptionDetails).slice(0, 400));
      return answer.result?.value as T;
    };
    const waitFor = async (expression: string, ms = 60_000) => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        // A page between two documents has no context to evaluate in yet.
        const met = await evaluate<boolean>(`!!(${expression})`).catch(() => false);
        if (met) return;
        await Bun.sleep(100);
      }
      const where = await evaluate<string>(`location.href + ': ' + (document.body?.innerText ?? '').slice(0, 300)`).catch((error: Error) => error.message);
      throw new Error(`timed out waiting for ${expression} on ${where}`);
    };
    const sample = async (): Promise<Sample> => {
      await Bun.sleep(5000);
      await browser.send('HeapProfiler.collectGarbage', {}, page);
      await browser.send('HeapProfiler.collectGarbage', {}, page);
      const { usedSize } = await browser.send('Runtime.getHeapUsage', {}, page) as { usedSize: number };
      const renderer = await rendererPrivate(browser, browserHere);
      const chunks = [...requested].sort().flatMap((path) => { const text = chunkText(path); return text ? [{ path, ...text }] : []; });
      return {
        chunks,
        source: chunks.reduce((sum, chunk) => sum + chunk.length * (chunk.wide > 0 ? 2 : 1), 0),
        wideSource: chunks.reduce((sum, chunk) => sum + (chunk.wide > 0 ? chunk.length * 2 : 0), 0),
        parkable: renderer ? await parkableStrings(browser, renderer.pid) : null,
        privateBytes: renderer?.bytes ?? null,
        v8: usedSize,
      };
    };
    const navigate = async (url: string) => navigated(await browser.send('Page.navigate', { url }, page), url);
    if (mode !== 'both') {
      const url = new URL(pairingUrlOf(core));
      if (mode === 'open') url.searchParams.set('thread', thread.id);
      await navigate(url.href);
      await Bun.sleep(ANDROID_WAIT);
      // Nothing can be asked of the page, so its traffic tells whether it reached the phase.
      const missing = blindPhaseMissing(mode, seen, entryScript(readFileSync(join(BUNDLE, 'index.html'), 'utf8')));
      if (missing) throw new Error(`${mode}: ${missing} ${ANDROID_WAIT / 1000} s after loading, so it is not measured`);
      const measured = await sample();
      // What the page showed, since nothing can be asked of it: `--shots <dir>`.
      if (SHOTS && browserHere.screenshot) writeFileSync(join(SHOTS, `${mode}-${Date.now()}.png`), browserHere.screenshot());
      return { [mode]: measured };
    }
    await navigate(pairingUrlOf(core));
    // The sidebar's row on a desktop, the list's button on a phone.
    const row = `[data-testid=thread-row][data-thread-id=${JSON.stringify(thread.id)}], [data-testid=${JSON.stringify(`mobile-thread-${thread.id}`)}]`;
    await waitFor(`document.readyState === 'complete' && document.querySelector(${JSON.stringify(row)})`);
    const cold = await sample();
    await evaluate(`document.querySelector(${JSON.stringify(row)}).click()`);
    await waitFor(`[...document.querySelectorAll('[data-role=assistant]')].some((row) => row.textContent.includes('Keep the old entry point'))`);
    const open = await sample();
    return { cold, open };
  } finally {
    devtools?.close();
    owner?.close();
    // The core stops even when the browser refused or failed to close.
    try { await launched?.close(); } finally { await core.stop(); }
  }
}

async function run(index: number): Promise<{ cold: Sample; open: Sample }> {
  const { cold, open } = ANDROID === undefined ? await measure('both') : { ...await measure('cold'), ...await measure('open') };
  console.error(`run ${index + 1}/${RUNS}: cold ${mib(cold!.privateBytes)} private, open ${mib(open!.privateBytes)} private`);
  return { cold: cold!, open: open! };
}

function mib(bytes: number | null): string {
  return bytes === null ? 'n/a' : (bytes / 1048576).toFixed(2);
}

async function main(): Promise<void> {
  if (!existsSync(join(BUNDLE, 'index.html'))) throw new Error(`${BUNDLE}: no index.html, run bun run build:ui first`);
  const runs: { cold: Sample; open: Sample }[] = [];
  for (let index = 0; index < RUNS; index += 1) runs.push(await run(index));
  const date = new Date().toISOString().slice(0, 10);
  console.log(`${date}, ${process.platform} ${process.arch}, ${ANDROID !== undefined ? 'Android Chrome, low-end mode' : PHONE ? 'phone 390x844 low-end mode' : 'desktop 1280x860'}, ${RUNS} runs, bundle ${BUNDLE}`);
  for (const phase of ['cold', 'open'] as const) {
    const last = runs.at(-1)![phase];
    console.log(`\n${phase}: ${last.chunks.length} chunks, ${last.chunks.filter((chunk) => chunk.wide > 0).length} with characters past U+00FF`);
    for (const chunk of last.chunks) console.log(`  ${String(chunk.length).padStart(9)} ${chunk.wide > 0 ? `two-byte (${chunk.wide})` : 'one-byte'.padEnd(10)} ${chunk.path}`);
    const values = (pick: (sample: Sample) => number | null) => runs.map((entry) => pick(entry[phase])).filter((value): value is number => value !== null);
    console.log(`  source as stored, MiB: ${mib(last.source)} (two-byte chunks ${mib(last.wideSource)})`);
    for (const [label, pick] of [['parkable strings', (sample: Sample) => sample.parkable], ['renderer private', (sample: Sample) => sample.privateBytes], ['V8 heap used', (sample: Sample) => sample.v8]] as const) {
      const list = values(pick);
      console.log(`  ${label}, MiB: median ${list.length ? mib(median(list)) : 'n/a'} (${list.map((value) => mib(value)).join(', ')})`);
    }
  }
  if (JSON_OUT) writeFileSync(JSON_OUT, JSON.stringify({ date, platform: process.platform, phone: PHONE, bundle: BUNDLE, runs }, null, 2));
}

await main();
// The core client keeps its socket timers alive past close.
process.exit(0);
