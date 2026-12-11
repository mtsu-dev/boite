/**
 * The agent's browser of a server, watched and driven from the real UI.
 *
 * A scratch core starts its own headless Chromium as a server without a GPU
 * does (`BOITE_BROWSER_GPU=off`, unless `--gpu`), held to `--cores` logical
 * processors on distinct physical cores (Windows: an affinity mask its
 * Chromium inherits; elsewhere the whole machine). The production UI watches
 * the conversation's tab from a hidden Chrome, in the dark theme, at each size:
 *
 *   narrow  a 1920x1080 window, the panel at its default width
 *   wide    the same window, the panel 900 px wide
 *   full    the same window, the panel maximized
 *   phone   390x844, touch, paired as a phone
 *
 * each at a density of 1 and 2 (`--dpr`). The page is sized to the panel as
 * the viewer does on its own, unless `--fit off`, which pins it at the browser
 * window's size (1264x705 for Chromium's 1280x800 window on Windows), or
 * `--fit <width>x<height>`. Pages are made up and served by
 * the bench: `text` (a long article), `form` (fields, typing and a drag pad),
 * `anim` (continuous animation), `video` (a clip ffmpeg makes from its own
 * test pattern, a canvas animation without ffmpeg), `scripts` (a page whose
 * main thread is busy 30 ms in every 50) and `wide` (a table 3000 px wide).
 *
 * Every page shows two witness squares whose colours count the input it got.
 * The viewer's canvas is watched as it paints (`drawImage`), so a gesture's
 * delay ends at the first picture painted that shows the page's answer to it.
 * The core is preloaded with `bench/lib/stream-trace.ts`, which notes when each
 * picture reached it and when Chromium drew it, so the delay is split by step:
 *
 *   ui       the viewer's event to its `browser.remoteInput` call
 *   to page  that call to the page's event (link, core, DevTools input)
 *   draw     the page's event to its next animation frame
 *   chrome   that frame to its screencast picture at the core (capture, JPEG,
 *            DevTools; Chromium's own timestamp of the picture is a few ms off
 *            the system clock, so the two are not split)
 *   core     the core to the viewer's socket (page read, wire, link)
 *   decode   arrival to decoded (waiting for the decoder included)
 *   paint    decoded to drawn on the canvas
 *
 * Clocks: one machine, `Date.now()` everywhere.
 *
 *   bun bench/server-browser.ts [--gpu] [--cores 4] [--sizes narrow,wide,full,phone] [--dpr 1,2]
 *     [--pages text,form,anim,video,scripts,wide] [--fit on|off|<width>x<height>] [--seconds 5] [--idle] [--relay]
 *     [--shapes <dir>] [--json <file>] [--label <name>]
 *
 * `--shapes` first checks a geometry page for distortion from a desktop and a
 * phone viewer at once, through every size, zoom, density and stream change,
 * and saves a capture of each step in `<dir>`. `--sizes=` skips the gesture
 * runs. `--idle` adds the processor of the core's browser with no viewer, awake and
 * once its tab sleeps. `--relay` adds a scripted viewer of a tab on a second
 * core of the group, reached through the first one's relay, beside the same
 * viewer on the second core directly (no UI: the desktop reaches a member
 * directly when it can).
 *
 * Results: bench/results/2026-12-07-server-browser.md.
 */
import { appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { groupRelayUrl } from '../packages/contracts/src/index.ts';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { killProcessTree, mintPairing, pairingUrlOf, startCore, type RunningCore } from '../tests/e2e/lib/core.ts';
import { mobileAction } from '../tests/e2e/lib/mobile.ts';
import { ensureProductionUi } from '../tests/e2e/lib/prod-ui.ts';
import { SUITE_ENV, suiteUiDir } from '../tests/e2e/lib/suite-build.ts';
import { PAGE_HTML, type PageName } from './lib/server-browser-pages.ts';

const { values } = parseArgs({ options: {
  gpu: { type: 'boolean', default: false }, cores: { type: 'string', default: '4' },
  sizes: { type: 'string', default: 'narrow,wide,full,phone' }, dpr: { type: 'string', default: '1,2' },
  pages: { type: 'string', default: 'text,form,anim,video,scripts,wide' }, fit: { type: 'string', default: 'on' },
  seconds: { type: 'string', default: '5' }, idle: { type: 'boolean', default: false }, relay: { type: 'boolean', default: false },
  json: { type: 'string' }, label: { type: 'string', default: '' }, shapes: { type: 'string' },
} });
const CORES = Number(values.cores), SECONDS = Number(values.seconds);
const SIZES = values.sizes.split(',').filter(Boolean) as Size[], DPRS = values.dpr.split(',').map(Number);
const PAGES = values.pages.split(',').filter(Boolean) as PageName[];
type Size = 'narrow' | 'wide' | 'full' | 'phone';
const root = join(import.meta.dir, '..');
const id = (name: string) => `[data-testid="${name}"]`;
const median = (a: number[]) => a.length ? [...a].sort((x, y) => x - y)[Math.floor(a.length / 2)]! : NaN;
const pct = (a: number[], p: number) => a.length ? [...a].sort((x, y) => x - y)[Math.min(a.length - 1, Math.floor(a.length * p))]! : NaN;
const sleep = (ms: number) => Bun.sleep(ms);

// ---------------------------------------------------------------- the viewer's notes

/** Evaluated in the viewer before its stream opens: its input, its stream socket, its decodes and its paints. */
const INSTRUMENT = `(() => {
  if (window.__vb) return true;
  const vb = window.__vb = { input: [], arrivals: [], pages: [], paints: [], rpc: [], sockets: [], geometry: false };
  for (const type of ['pointerdown', 'pointerup', 'pointermove', 'wheel', 'keydown', 'touchstart', 'touchmove', 'touchend'])
    addEventListener(type, e => { if (type === 'pointermove' && !(e.buttons & 1)) return; vb.input.push({ type, at: Date.now(), x: e.clientX ?? e.touches?.[0]?.clientX, y: e.clientY ?? e.touches?.[0]?.clientY }); if (vb.input.length > 20000) vb.input.splice(0, 10000); }, { capture: true, passive: true });
  const send = WebSocket.prototype.send;
  WebSocket.prototype.send = function (payload) {
    if (typeof payload === 'string' && payload.includes('"browser.remoteInput"')) {
      try { const m = JSON.parse(payload); const r = { at: Date.now(), id: m.id, kind: m.params?.input?.kind, action: m.params?.input?.action };
        vb.rpc.push(r); if (vb.rpc.length > 20000) vb.rpc.splice(0, 10000);
        const reply = e => { if (typeof e.data !== 'string' || !e.data.includes('"id":' + m.id)) return; try { if (JSON.parse(e.data).id === m.id) { r.done = Date.now(); this.removeEventListener('message', reply); } } catch {} };
        this.addEventListener('message', reply); } catch {}
    }
    return send.call(this, payload);
  };
  const Native = WebSocket;
  window.WebSocket = class extends Native {
    constructor(url, protocols) {
      super(url, protocols);
      if (!String(url).includes('/browser-stream/')) return;
      vb.sockets.push(this);
      this.addEventListener('message', e => {
        const at = Date.now();
        if (typeof e.data === 'string') { try { const m = JSON.parse(e.data); if (m.type === 'page') vb.pages.push({ at, width: m.page.width, height: m.page.height, url: m.page.url }); } catch {} return; }
        vb.arrivals.push({ at, bytes: e.data.byteLength ?? e.data.size }); if (vb.arrivals.length > 20000) vb.arrivals.splice(0, 10000);
      });
    }
  };
  const decodes = new WeakMap(), native = window.createImageBitmap.bind(window);
  window.createImageBitmap = async (source, ...rest) => { const t0 = Date.now(), bytes = source && source.size; const bitmap = await native(source, ...rest); decodes.set(bitmap, { t0, t1: Date.now(), bytes }); return bitmap; };
  const PALETTE = [[0,0,0],[255,255,255],[255,0,0],[0,192,0],[0,0,255],[255,255,0],[0,255,255],[255,0,255],[255,128,0],[128,0,255],[128,128,128],[0,96,96]];
  const probe = new OffscreenCanvas(4, 4).getContext('2d', { willReadFrequently: true });
  const colour = (image, x, y, r) => {
    probe.clearRect(0, 0, 4, 4); probe.drawImage(image, x - r, y - r, 2 * r, 2 * r, 0, 0, 4, 4);
    const d = probe.getImageData(1, 1, 2, 2).data; let red = 0, green = 0, blue = 0; for (let i = 0; i < 16; i += 4) { red += d[i]; green += d[i + 1]; blue += d[i + 2]; }
    red /= 4; green /= 4; blue /= 4; let best = 0, bestD = Infinity;
    PALETTE.forEach(([pr, pg, pb], i) => { const dist = (pr - red) ** 2 + (pg - green) ** 2 + (pb - blue) ** 2; if (dist < bestD) { bestD = dist; best = i; } });
    return best;
  };
  let whole = null;
  const geometry = (image, width, height) => {
    if (!whole || whole.canvas.width !== width || whole.canvas.height !== height) whole = new OffscreenCanvas(width, height).getContext('2d', { willReadFrequently: true });
    whole.drawImage(image, 0, 0);
    const red = (x, y) => { const d = whole.getImageData(x, y, 1, 1).data; return d[0] > 150 && d[1] < 100 && d[2] < 100; };
    const blue = (x, y) => { const d = whole.getImageData(x, y, 1, 1).data; return d[2] > 150 && d[0] < 100 && d[1] < 100; };
    const row = whole.getImageData(0, Math.floor(height / 2), width, 1).data, col = whole.getImageData(Math.floor(width / 2), 0, 1, height).data;
    const span = (d, n) => { let first = -1, last = -1; for (let i = 0; i < n; i++) { const o = i * 4; if (d[o] > 150 && d[o + 1] < 100 && d[o + 2] < 100) { if (first < 0) first = i; last = i; } } return first < 0 ? null : [first, last]; };
    const h = span(row, width), v = span(col, height), m = Math.max(1, Math.round(Math.min(width, height) * 0.01));
    // The witness squares start 1vw from the left: the left corners are probed nearer the edge.
    const l = Math.max(1, Math.round(width * 0.004)), t = Math.max(m, Math.round(Math.min(width, height) * 0.02));
    return { h, v, corners: [blue(l, t), blue(width - 1 - m, m), blue(l, height - 1 - m), blue(width - 1 - m, height - 1 - m)], centre: red(Math.floor(width / 2), Math.floor(height / 2)) };
  };
  const draw = CanvasRenderingContext2D.prototype.drawImage;
  CanvasRenderingContext2D.prototype.drawImage = function (image, ...rest) {
    const result = draw.call(this, image, ...rest);
    if (rest.length === 2 && this.canvas && this.canvas.dataset && this.canvas.dataset.testid === 'remote-browser-frame') {
      const width = image.width, height = image.height, box = this.canvas.getBoundingClientRect(), decoded = decodes.get(image) || {};
      const r = Math.max(1, Math.round(width * 0.008));
      const paint = { at: Date.now(), width, height, bytes: decoded.bytes, t0: decoded.t0, t1: decoded.t1, w: colour(image, width * 0.035, width * 0.035, r) * 12 + colour(image, width * 0.09, width * 0.035, r),
        box: [box.width, box.height], dpr: devicePixelRatio, page: vb.pages.at(-1) ? [vb.pages.at(-1).width, vb.pages.at(-1).height] : null };
      if (vb.geometry) paint.geo = geometry(image, width, height);
      // The box as the next frame shows it, once the view laid out what this picture changed.
      const canvas = this.canvas; requestAnimationFrame(() => { const r = canvas.getBoundingClientRect(); paint.shown = [r.width, r.height]; });
      vb.paints.push(paint); if (vb.paints.length > 20000) vb.paints.splice(0, 10000);
    }
    return result;
  };
  return true;
})()`;

// ---------------------------------------------------------------- processes

interface Use { cpu: number; mib: number; count: number }
interface Sample { at: number; core: Use; chrome: Use; viewer: Use }
/** Processor seconds and working set of the core, the browser under it, and the viewers' browsers. */
function sample(corePid: number, viewerPids: number[]): Sample {
  const empty = (): Use => ({ cpu: 0, mib: 0, count: 0 });
  const out: Sample = { at: performance.now(), core: empty(), chrome: empty(), viewer: empty() };
  if (process.platform === 'linux') {
    const stat = (pid: number) => { const raw = readFileSync(`/proc/${pid}/stat`, 'utf8'), f = raw.split(') ')[1]!.split(' '); return { name: raw.slice(raw.indexOf('(') + 1, raw.lastIndexOf(')')), parent: Number(f[1]), cpu: (Number(f[11]) + Number(f[12])) / 100, mib: Number(f[21]) * 4096 / 1048576 }; };
    const rows = new Map<number, ReturnType<typeof stat>>();
    for (const name of require('node:fs').readdirSync('/proc') as string[]) if (/^\d+$/.test(name)) try { rows.set(Number(name), stat(Number(name))); } catch { /* gone */ }
    return group(out, [...rows].map(([pid, row]) => ({ pid, ...row })), corePid, viewerPids);
  }
  const listed = Bun.spawnSync(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', 'Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId) $($_.ParentProcessId) $($_.KernelModeTime + $_.UserModeTime) $($_.WorkingSetSize) $($_.Name)" }'], { windowsHide: true });
  const rows = listed.stdout.toString().split(/\r?\n/).map(line => line.trim().split(' ')).filter(row => row.length === 5).map(([pid, parent, time, set, name]) => ({ pid: Number(pid), parent: Number(parent), cpu: Number(time) / 1e7, mib: Number(set) / 1048576, name: name! }));
  return group(out, rows, corePid, viewerPids);
}
/** The core is its process and what it runs that is not a browser (its launcher, Bun); the browser is every Chromium process under it. */
function group(out: Sample, rows: { pid: number; parent: number; cpu: number; mib: number; name: string }[], corePid: number, viewerPids: number[]): Sample {
  const under = (top: number[]) => { const set = new Set(top); for (let grew = true; grew;) { grew = false; for (const row of rows) if (set.has(row.parent) && !set.has(row.pid)) { set.add(row.pid); grew = true; } } return set; };
  const tree = under([corePid]), viewers = under(viewerPids), browser = (name: string) => /chrom|msedge/i.test(name);
  for (const row of rows) {
    const into = tree.has(row.pid) ? (browser(row.name) ? out.chrome : out.core) : viewers.has(row.pid) ? out.viewer : null;
    if (into) { into.cpu += row.cpu; into.mib += row.mib; into.count++; }
  }
  return out;
}
const usage = (a: Sample, b: Sample) => {
  const s = (b.at - a.at) / 1000, share = (x: number, y: number) => Math.round((y - x) / s * 100);
  return { coreCpu: share(a.core.cpu, b.core.cpu), chromeCpu: share(a.chrome.cpu, b.chrome.cpu), viewerCpu: share(a.viewer.cpu, b.viewer.cpu), coreMiB: Math.round(b.core.mib), chromeMiB: Math.round(b.chrome.mib), viewerMiB: Math.round(b.viewer.mib) };
};

/** Holds a process, and what it starts afterwards, to `cores` logical processors on distinct physical cores. */
function pin(pid: number, cores: number): string {
  if (process.platform !== 'win32') return 'the whole machine (affinity is set on Windows only)';
  const mask = Array.from({ length: cores }, (_, i) => 1 << (i * 2)).reduce((a, b) => a | b, 0);
  const done = Bun.spawnSync(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', `(Get-Process -Id ${pid}).ProcessorAffinity = ${mask}; (Get-Process -Id ${pid}).ProcessorAffinity`], { windowsHide: true });
  return `affinity 0x${mask.toString(16)} (${done.stdout.toString().trim()})`;
}
/** Holds every process under `pid` (its browser, started after it) to the same processors: Windows does not hand the mask down through the core's spawn. */
function pinTree(pid: number, cores: number): string {
  if (process.platform !== 'win32') return '-';
  const mask = Array.from({ length: cores }, (_, i) => 1 << (i * 2)).reduce((a, b) => a | b, 0);
  const script = `$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $set = @{ ${pid} = 1 }; do { $grew = $false; foreach ($p in $all) { if ($set.ContainsKey([int]$p.ParentProcessId) -and -not $set.ContainsKey([int]$p.ProcessId)) { $set[[int]$p.ProcessId] = 1; $grew = $true } } } while ($grew); $out = @(); foreach ($k in $set.Keys) { if ($k -ne ${pid}) { try { $proc = Get-Process -Id $k -ErrorAction Stop; $proc.ProcessorAffinity = ${mask}; $out += "$k=$([int64]$proc.ProcessorAffinity)" } catch {} } }; $out -join ','`;
  return Bun.spawnSync(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script], { windowsHide: true }).stdout.toString().trim();
}

// ---------------------------------------------------------------- the run

interface PageEvent { type: string; w: number; at: number; raf?: number; x?: number; y?: number }
interface Paint { at: number; width: number; height: number; bytes?: number; t0?: number; t1?: number; w: number; box: [number, number]; dpr: number; page: [number, number] | null; shown?: [number, number];
  geo?: { h: [number, number] | null; v: [number, number] | null; corners: boolean[]; centre: boolean } }
interface Trace { t: 'frame' | 'send'; at: number; cap?: number | null; bytes?: number; m?: string; end?: number; x?: string; type?: string; maxWidth?: number }
interface Notes { input: { type: string; at: number }[]; arrivals: { at: number; bytes: number }[]; paints: Paint[]; rpc: { at: number; kind: string; action?: string; done?: number }[] }
const STEPS = ['ui', 'toPage', 'draw', 'chrome', 'core', 'decode', 'paint'] as const;
interface Latency { n: number; lost: number; median: number; p90: number; steps: Record<string, number> }

process.env.BOITE_BUILD_VERSION = SUITE_ENV.BOITE_BUILD_VERSION;
ensureProductionUi();
const work = mkdtempSync(join(tmpdir(), 'boite-server-browser-'));
const traceFile = join(work, 'trace.jsonl');
let clip = false;
const ffmpeg = Bun.which('ffmpeg');
if (ffmpeg) {
  const made = Bun.spawnSync([ffmpeg, '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=size=1280x720:rate=30', '-t', '6', '-c:v', 'libvpx-vp9', '-b:v', '2M', '-deadline', 'realtime', '-cpu-used', '8', join(work, 'clip.webm')], { windowsHide: true });
  clip = made.exitCode === 0 && existsSync(join(work, 'clip.webm'));
}
const site = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
  const path = new URL(request.url).pathname.slice(1);
  if (path === 'clip.webm' && clip) return new Response(Bun.file(join(work, 'clip.webm')), { headers: { 'content-type': 'video/webm' } });
  const html = PAGE_HTML[path as PageName];
  return html ? new Response(html, { headers: { 'content-type': 'text/html;charset=utf-8' } }) : new Response('not found', { status: 404 });
} });
const pageUrl = (name: string) => `${site.url.href}${name}`;

const MAIN = join(root, 'packages/core/src/main.ts'), PRELOAD = join(root, 'bench/lib/stream-trace.ts');
const coreEnv = (trace: string) => ({ BOITE_UI_DIR: suiteUiDir(), BOITE_BENCH_STREAM_TRACE: trace, BOITE_BROWSER_GPU: values.gpu ? '' : 'off' });
const cores: RunningCore[] = [];
const pages: BrowserPage[] = [];
const results: Record<string, unknown>[] = [];
const header: Record<string, unknown> = {};

async function startTraced(trace: string): Promise<RunningCore> {
  const core = await startCore({ command: ['bun', '--preload', PRELOAD, MAIN], env: coreEnv(trace) });
  cores.push(core);
  return core;
}
function readTrace(file: string): Trace[] {
  if (!existsSync(file)) return [];
  return readFileSync(file, 'utf8').split('\n').filter(Boolean).map(line => JSON.parse(line) as Trace);
}

try {
  const core = await startTraced(traceFile);
  header.affinity = pin(core.pid, CORES);
  const owner = await connect(core.url, core.token);
  await owner.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
  const project = await owner.call('projects.add', { path: core.dataDir, name: 'Bench' });
  const account = (await owner.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
  const thread = await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Server browser' });
  const opened = await owner.call('browser.command', { threadId: thread.id, action: { kind: 'open', url: pageUrl('text') } });
  const tabId = opened.tabId!;
  const command = (action: Record<string, unknown>) => (owner.call('browser.command', { threadId: thread.id, tabId, action } as never) as Promise<{ value?: unknown }>).catch((error: unknown) => { throw new Error(`browser.command ${JSON.stringify(action).slice(0, 200)} failed: ${String(error)}`); });
  const evaluate = async <T>(expression: string): Promise<T> => (await command({ kind: 'evaluate', expression })).value as T;
  header.chromeAffinity = pinTree(core.pid, CORES);
  header.renderer = await evaluate<string>(`(() => { const gl = document.createElement('canvas').getContext('webgl'); return gl ? gl.getParameter(gl.getExtension('WEBGL_debug_renderer_info')?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER) : 'no WebGL' })()`);
  header.userAgent = await evaluate<string>('navigator.userAgent');
  // The page's size before any viewer gives it its panel's: the browser window's (`--window-size` in `chromium.ts`).
  const windowSize = await evaluate<{ width: number; height: number }>('({ width: innerWidth, height: innerHeight })');
  console.log(`server-browser ${new Date().toISOString()} ${values.label} ${process.platform} Bun ${Bun.version}, core's browser ${values.gpu ? 'on the GPU' : 'drawing in software'} (${header.renderer}), core ${header.affinity}, its browser ${header.chromeAffinity}, video ${clip ? 'webm from ffmpeg' : 'canvas'}`);

  /** The production UI in a hidden Chrome of `size` at density `dpr`, watching the conversation's tab. */
  async function openViewer(size: Size, dpr: number, geometry = false): Promise<BrowserPage> {
    const phone = size === 'phone';
    const window = phone ? { width: 390, height: 844 } : { width: 1920, height: 1080 };
    const page = await BrowserPage.launch({ url: phone ? await mintPairing(core) : pairingUrlOf(core), windowSize: window });
    pages.push(page);
    await page.send('Emulation.setDeviceMetricsOverride', { ...window, deviceScaleFactor: dpr, mobile: phone });
    if (phone) await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
    const ready = 'document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"';
    await page.waitFor(ready, 30_000);
    // Reloaded once connected: the pairing it opened with is spent by then, and the session kept.
    if (size === 'wide') { await page.evaluate(`localStorage.setItem('boite:right-panel-width', '900')`); await page.reload(); await page.waitFor(ready, 30_000); }
    await page.evaluate(INSTRUMENT);
    if (geometry) await page.evaluate('(() => { __vb.geometry = true; return true; })()');
    if (phone) await mobileAction(page, 'mobile-conversations');
    const row = phone ? id(`mobile-thread-${thread.id}`) : `[data-thread-id="${thread.id}"]`;
    await page.waitFor(`document.querySelector('${row}')`, 20_000);
    await page.click(row);
    await sleep(800);
    if (phone && await page.evaluate<boolean>(`!!document.querySelector('${id('mobile-back')}')`)) await page.click(id('mobile-back'));
    const background = phone ? `${id('mobile-list')} ${id('agent-browser-background')}` : id('agent-browser-background');
    await page.waitFor(`document.querySelector('${background}')?.getBoundingClientRect().width > 0`, 20_000);
    await page.settleAnimations();
    await page.click(background);
    if (size === 'full') { await page.waitFor(`document.querySelector('${id('panel-maximize')}')`); await page.click(id('panel-maximize')); }
    await page.waitFor(`window.__vb.paints.length > 0`, 30_000);
    await sleep(600);
    return page;
  }

  /**
   * Distortion: what the viewer shows of the geometry page (a circle and four
   * corner squares) through everything that changes a picture's size or its
   * stream. A picture is distorted when its circle is not round as shown (more
   * than 4 % off), as Chromium sent it, or when a corner or the centre is gone.
   */
  async function shapes(dir: string) {
    mkdirSync(dir, { recursive: true });
    const tag = values.label || (values.gpu ? 'gpu' : 'software');
    await command({ kind: 'navigate', url: pageUrl('geometry') });
    await command({ kind: 'reset-viewport' });
    await sleep(800);
    const settings = (p: BrowserPage, open: boolean) => p.evaluate(`(() => { if (!!document.querySelector('.display-settings') !== ${open}) document.querySelector('${id('remote-browser-display')}').click(); return true; })()`);
    /** A button of the Display panel: group 0 sizes (Fit this screen, Phone, Tablet, PC, Rotate), group 1 preview zoom (Fit, 100 %, 150 %, 200 %). */
    const press = async (p: BrowserPage, group: number, index: number) => {
      await settings(p, true); await sleep(200);
      await p.evaluate(`(() => { document.querySelectorAll('.display-settings .options')[${group}].children[${index}].click(); return true; })()`);
      await sleep(100); await settings(p, false);
    };
    const shot = async (p: BrowserPage, file: string) => {
      const r = await p.evaluate<{ x: number; y: number; width: number; height: number }>(`(() => { const r = document.querySelector('${id('remote-browser')}').getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; })()`);
      const raw = await p.send('Page.captureScreenshot', { format: 'png', clip: { ...r, scale: 1 } }) as { data: string };
      writeFileSync(file, Buffer.from(raw.data, 'base64'));
    };
    const off = (v: number) => Math.round(Math.abs(v - 1) * 1000) / 10;
    const judge = async (p: BrowserPage, who: string, name: string, since: number, until = Infinity) => {
      if (until === Infinity) await sleep(1500);
      const paints = (JSON.parse(await p.evaluate<string>(`JSON.stringify(__vb.paints.filter(x => x.at >= ${since} && x.geo))`)) as Paint[]).filter(x => x.at <= until);
      const seen = paints.filter(x => x.geo!.h && x.geo!.v && x.shown).map(x => {
        const g = x.geo!, hs = g.h![1] - g.h![0] + 1, vs = g.v![1] - g.v![0] + 1;
        return { at: x.at, picture: [x.width, x.height], page: x.page, box: x.shown!.map(Math.round), round: off(hs / vs), shownRound: off((hs * x.shown![0] / x.width) / (vs * x.shown![1] / x.height)), corners: g.corners.filter(Boolean).length, missing: g.corners.map((on, i) => on ? '' : ['tl', 'tr', 'bl', 'br'][i]).join(''), centre: g.centre };
      });
      const lost = paints.length - seen.length;
      // The canvas as shown now, painted or not: its box against its picture.
      const canvas = await p.evaluate<{ buffer: [number, number]; box: [number, number] }>(`(() => { const c = document.querySelector('${id('remote-browser-frame')}'); const r = c.getBoundingClientRect(); return { buffer: [c.width, c.height], box: [Math.round(r.width), Math.round(r.height)] }; })()`);
      const stretch = off((canvas.box[0] / canvas.box[1]) / (canvas.buffer[0] / canvas.buffer[1]));
      const bad = seen.filter(s => s.round > 4 || s.shownRound > 4 || s.corners < 4 || !s.centre);
      await shot(p, join(dir, `${tag}-${who}-${name}.png`));
      const row = { label: tag, gpu: values.gpu, shapes: name, who, paints: paints.length, distorted: bad.length + lost, worstShown: Math.max(0, ...seen.map(s => s.shownRound)), worstPicture: Math.max(0, ...seen.map(s => s.round)),
        cornersMissing: seen.filter(s => s.corners < 4).length, noCircle: lost, canvas, stretch, first: bad[0] ?? null, last: seen.at(-1) ?? null };
      results.push(row); console.log(JSON.stringify(row));
      if (values.json) appendFileSync(values.json, `${JSON.stringify({ header, ...row })}\n`);
    };
    const now = () => Date.now();
    const desk = await openViewer('narrow', 1, true);
    let t = 0;
    await judge(desk, 'desk', 'start', 0);
    t = now(); await press(desk, 0, 0); await judge(desk, 'desk', 'fit', t);
    for (const [name, index] of [['phone-size', 1], ['tablet', 2], ['pc', 3], ['rotate', 4]] as const) { t = now(); await press(desk, 0, index); await judge(desk, 'desk', name, t); }
    t = now(); await command({ kind: 'resize', width: 2400, height: 600 }); await judge(desk, 'desk', 'agent-2400x600', t);
    t = now(); await press(desk, 0, 0); await judge(desk, 'desk', 'fit-again', t);
    for (const [name, index] of [['zoom-150', 2], ['zoom-200', 3], ['zoom-fit', 0]] as const) { t = now(); await press(desk, 1, index); await judge(desk, 'desk', name, t); }
    t = now(); await desk.click(id('panel-maximize')); await judge(desk, 'desk', 'maximized', t);
    t = now(); await desk.click(id('panel-maximize')); await judge(desk, 'desk', 'restored', t);
    t = now(); await desk.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 760, deviceScaleFactor: 1, mobile: false }); await judge(desk, 'desk', 'window-smaller', t);
    t = now(); await desk.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 2, mobile: false }); await judge(desk, 'desk', 'density-2', t);
    t = now(); await desk.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false }); await judge(desk, 'desk', 'density-1', t);
    t = now(); await press(desk, 0, 0); await sleep(1200);
    // A continuous scroll, its half-width pictures, then the still once it stops.
    const box = await desk.evaluate<{ x: number; y: number; width: number; height: number }>(`(() => { const r = document.querySelector('${id('remote-browser-frame')}').getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; })()`);
    const centre = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    t = now();
    for (let i = 0; i < 120; i++) { await desk.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...centre, deltaX: 0, deltaY: i < 60 ? 40 : -40 }); await sleep(16); }
    const stopped = now();
    await sleep(100);
    await judge(desk, 'desk', 'scrolling', t, stopped + 100);
    await judge(desk, 'desk', 'still-after-scroll', stopped + 150);
    t = now(); await command({ kind: 'navigate', url: `${pageUrl('geometry')}?again` }); await judge(desk, 'desk', 'document-change', t);
    t = now(); await desk.evaluate('(() => { __vb.sockets.at(-1)?.close(); return true; })()'); await sleep(1500); await judge(desk, 'desk', 'reconnect', t);
    // A phone watches the same tab and fits it to itself as it joins, then the desk takes it back.
    const phone = await openViewer('phone', 3, true);
    await judge(phone, 'phone', 'joins', 0);
    t = now(); await press(phone, 0, 0); await judge(phone, 'phone', 'fit', t); await judge(desk, 'desk', 'phone-fitted', t);
    t = now(); await press(desk, 0, 0); await judge(desk, 'desk', 'fit-back', t); await judge(phone, 'phone', 'desk-fitted', t);
    for (const [name, index] of [['zoom-150', 2], ['zoom-fit', 0]] as const) { t = now(); await press(phone, 1, index); await judge(phone, 'phone', name, t); }
    await phone.close(); pages.splice(pages.indexOf(phone), 1);
    // Nobody watches past the sleep delay: the tab sleeps, then wakes for the viewer.
    t = now(); await desk.click(id('remote-browser-pause'));
    await sleep(45_000);
    const resumed = now(); await desk.click(id('remote-browser-pause')); await sleep(2500); await judge(desk, 'desk', 'woken', resumed);
    void t;
  }

  if (values.shapes) await shapes(values.shapes);
  else for (const size of SIZES) for (const dpr of DPRS) {
    const phone = size === 'phone';
    const page = await openViewer(size, dpr);
    try {
      const area = await page.evaluate<{ width: number; height: number }>(`(() => { const a = document.querySelector('${id('remote-browser-frame')}').closest('.screen-area'); return { width: a.clientWidth, height: a.clientHeight }; })()`);
      // The viewer fits the page to its panel as it opens; the agent pins that size, the browser window's or the one given.
      const given = /^(\d+)x(\d+)$/.exec(values.fit);
      if (values.fit === 'on') await command({ kind: 'resize', width: Math.max(240, Math.round(area.width)), height: Math.max(240, Math.round(area.height)) });
      else if (given) await command({ kind: 'resize', width: Number(given[1]), height: Number(given[2]) });
      else await command({ kind: 'resize', ...windowSize });
      const viewport = await evaluate<{ width: number; height: number }>('({ width: innerWidth, height: innerHeight })');
      const viewerPids = page.pid ? [page.pid] : [];
      const notes = async (): Promise<Notes> => JSON.parse(await page.evaluate<string>(`JSON.stringify({ input: __vb.input, arrivals: __vb.arrivals, paints: __vb.paints, rpc: __vb.rpc })`)) as Notes;
      const clear = () => page.evaluate(`(() => { for (const k of ['input', 'arrivals', 'paints', 'rpc']) __vb[k].length = 0; })()`);
      const events = async (): Promise<PageEvent[]> => JSON.parse(await evaluate<string>('JSON.stringify(__ev)')) as PageEvent[];
      const canvasBox = () => page.evaluate<{ x: number; y: number; width: number; height: number }>(`(() => { const r = document.querySelector('${id('remote-browser-frame')}').getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; })()`);

      const at = async (fx: number, fy: number) => { const box = await canvasBox(); return { x: box.x + box.width * fx, y: box.y + box.height * fy }; };
      const click = async (fx: number, fy: number) => {
        const p = await at(fx, fy);
        if (phone) { await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [p] }); await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }); }
        else { await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...p }); await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...p, button: 'left', clickCount: 1 }); await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...p, button: 'left', clickCount: 1 }); }
      };
      const wheel = async (dy: number, dx = 0) => {
        const p = await at(0.5, 0.5);
        if (!phone) { await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...p, deltaX: dx, deltaY: dy }); return; }
        // A finger drags the page up: five moves.
        await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [p] });
        for (let i = 1; i <= 5; i++) await page.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: p.x - dx * i / 5, y: p.y - dy * i / 5 }] });
        await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
      };
      const key = async (char: string) => {
        await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: char, text: char, code: `Key${char.toUpperCase()}`, windowsVirtualKeyCode: char.toUpperCase().charCodeAt(0) });
        await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: char, code: `Key${char.toUpperCase()}`, windowsVirtualKeyCode: char.toUpperCase().charCodeAt(0) });
      };
      const show = async (name: string) => {
        await clear();
        await command({ kind: 'navigate', url: pageUrl(name) });
        await page.waitFor(`window.__vb.pages.some(p => p.url && p.url.endsWith('/${name}')) && window.__vb.paints.length > 0`, 20_000);
        await sleep(800);
        pinTree(core.pid, CORES);
      };

      /** Each gesture of `type` in the viewer, matched to the page's answer of `answer` and the first picture painted with it. */
      const discrete = (n: Notes, trace: Trace[], ev: PageEvent[], type: string, answer: string, rpcKinds: string[], since: number): Latency => {
        const gestures = n.input.filter(e => e.type === type && e.at >= since);
        const lat: number[] = [], steps: Record<string, number[]> = Object.fromEntries(STEPS.map(s => [s, []]));
        let lost = 0;
        gestures.forEach((g, k) => {
          const until = gestures[k + 1]?.at ?? g.at + 3000;
          const answers = ev.filter(e => e.type === answer && e.at >= g.at && e.at < until);
          if (answers.length === 0) { lost++; return; }
          const ws = new Set(answers.map(e => e.w));
          const paint = n.paints.find(p => p.at >= answers[0]!.at && p.at < until + 1500 && ws.has(p.w));
          if (!paint) { lost++; return; }
          lat.push(paint.at - g.at);
          const first = answers[0]!, rpc = n.rpc.find(r => r.at >= g.at - 1 && rpcKinds.includes(r.kind));
          const arrival = [...n.arrivals].reverse().find(a => a.bytes === paint.bytes && a.at <= paint.at);
          const frame = [...trace].reverse().find(t => t.t === 'frame' && t.bytes === paint.bytes && arrival && t.at <= arrival.at + 1);
          const put = (step: string, value: number | undefined) => { if (value !== undefined && Number.isFinite(value)) steps[step]!.push(value); };
          put('ui', rpc ? rpc.at - g.at : undefined);
          put('toPage', rpc ? first.at - rpc.at : undefined);
          put('draw', first.raf !== undefined ? first.raf - first.at : undefined);
          if (frame && first.raf !== undefined) put('chrome', frame.at - first.raf);
          if (frame && arrival) put('core', arrival.at - frame.at);
          if (arrival && paint.t1 !== undefined) put('decode', paint.t1 - arrival.at);
          if (paint.t1 !== undefined) put('paint', paint.at - paint.t1);
        });
        return { n: gestures.length, lost, median: Math.round(median(lat)), p90: Math.round(pct(lat, 0.9)), steps: Object.fromEntries(Object.entries(steps).map(([s, v]) => [s, Math.round(median(v))])) };
      };
      /** Pictures painted and their weight over a window, with the age of what each showed since the page drew it. */
      const flow = (n: Notes, ev: PageEvent[], from: number, to: number) => {
        const trace = readTrace(traceFile).filter(t => t.at >= from && t.at <= to);
        const reads = trace.filter(t => t.t === 'send' && t.m === 'Runtime.evaluate' && t.x?.startsWith('({width:innerWidth')).map(t => t.end! - t.at);
        const shapes = n.paints.filter(p => p.at >= from && p.at <= to && p.page);
        const off = (x: number) => Math.round(Math.abs(x - 1) * 1000) / 10;
        const core = { coreFrames: trace.filter(t => t.t === 'frame').length, pageReadMedian: Math.round(median(reads)), pageReadP90: Math.round(pct(reads, 0.9)),
          aspectOffMax: shapes.length ? Math.max(...shapes.map(p => off((p.width / p.height) / (p.page![0] / p.page![1])))) : NaN,
          boxOffMax: shapes.length ? Math.max(...shapes.map(p => off((p.box[0] / p.box[1]) / (p.width / p.height)))) : NaN };
        const paints = n.paints.filter(p => p.at >= from && p.at <= to), s = (to - from) / 1000;
        const arrivals = n.arrivals.filter(a => a.at >= from && a.at <= to);
        const ages = paints.map(p => { const e = [...ev].reverse().find(x => x.w === p.w && x.at <= p.at); return e?.raf ? p.at - e.raf : NaN; }).filter(Number.isFinite);
        const fresh = paints.filter((p, i) => i === 0 || p.w !== paints[i - 1]!.w).length;
        const widths = paints.map(p => p.width);
        return { paintsPerS: +(paints.length / s).toFixed(1), freshPerS: +(fresh / s).toFixed(1), kibPerS: Math.round(arrivals.reduce((a, b) => a + b.bytes, 0) / 1024 / s), kibPerPicture: Math.round(median(arrivals.map(a => a.bytes)) / 1024),
          width: Math.round(median(widths)), smallShare: widths.length ? +(widths.filter(w => w < Math.max(...widths) * 0.75).length / widths.length).toFixed(2) : 0, ageMedian: Math.round(median(ages)), ageP90: Math.round(pct(ages, 0.9)),
          upscale: paints.length ? +(median(paints.map(p => p.box[0] * p.dpr / p.width))).toFixed(2) : NaN, ...core };
      };

      for (const name of PAGES) {
        await show(name);
        const row: Record<string, unknown> = { label: values.label, gpu: values.gpu, size, dpr, page: name, viewport, area };
        const t0 = Date.now();
        // At rest: the page shown, nobody moves.
        let a = sample(core.pid, viewerPids); await sleep(SECONDS * 1000); let b = sample(core.pid, viewerPids);
        row.rest = { ...usage(a, b), ...flow(await notes(), await events(), t0, Date.now()) };
        // Clicks, one every 700 ms.
        const c0 = Date.now();
        for (let i = 0; i < 8; i++) { await click(0.6, 0.55); await sleep(700); }
        await sleep(800);
        row.click = discrete(await notes(), readTrace(traceFile), await events(), phone ? 'pointerup' : 'pointerup', 'click', ['tap'], c0);
        if (name === 'form' && !phone) {
          await click(0.5, 0.25); await sleep(500);
          const k0 = Date.now();
          for (const char of 'bonjourlemonde') { await key(char); await sleep(150); }
          await sleep(1000);
          row.key = discrete(await notes(), readTrace(traceFile), await events(), 'keydown', 'input', ['press', 'text'], k0);
          // A burst, as fast as a person types: the last key's picture.
          const b0 = Date.now();
          for (const char of 'abcdefghijkl') { await key(char); await sleep(35); }
          await sleep(1500);
          const burst = discrete(await notes(), readTrace(traceFile), await events(), 'keydown', 'input', ['press', 'text'], b0);
          row.burst = burst;
          // A drag on the pad: moves every 16 ms for 1.5 s, and how old each painted picture is.
          const start = await at(0.1, 0.8), d0 = Date.now();
          a = sample(core.pid, viewerPids);
          await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...start });
          await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...start, button: 'left', clickCount: 1 });
          for (let i = 1; i <= 90; i++) { await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: start.x + i * 4, y: start.y, button: 'left', buttons: 1 }); await sleep(16); }
          await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: start.x + 360, y: start.y, button: 'left', clickCount: 1 });
          const d1 = Date.now(); b = sample(core.pid, viewerPids);
          await sleep(800);
          row.drag = { ...usage(a, b), ...flow(await notes(), await events(), d0, d1 + 300) };
        }
        if (name === 'text' || name === 'wide' || name === 'scripts') {
          const w0 = Date.now();
          for (let i = 0; i < 8; i++) { await wheel(name === 'wide' ? 0 : 120, name === 'wide' ? 160 : 0); await sleep(700); }
          await sleep(800);
          row.wheel = discrete(await notes(), readTrace(traceFile), await events(), phone ? 'touchstart' : 'wheel', 'scroll', ['scroll'], w0);
          // A continuous scroll: a wheel step every 16 ms for 3 s.
          const s0 = Date.now(); a = sample(core.pid, viewerPids);
          const p = await at(0.5, 0.5);
          if (phone) {
            await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: p.x, y: p.y + 200 }] });
            for (let i = 1; i <= 180; i++) { await page.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: p.x, y: p.y + 200 - (i % 60) * 6 }] }); if (i % 60 === 0) { await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }); await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: p.x, y: p.y + 200 }] }); } await sleep(16); }
            await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
          } else for (let i = 0; i < 180; i++) { await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...p, deltaX: name === 'wide' ? 40 : 0, deltaY: name === 'wide' ? 0 : 40 }); await sleep(16); }
          const s1 = Date.now(); b = sample(core.pid, viewerPids);
          await sleep(1000);
          row.scroll = { ...usage(a, b), ...flow(await notes(), await events(), s0, s1) };
          // The picture once the scroll stopped: full width again, and when.
          const after = (await notes()).paints.filter(x => x.at > s1);
          row.settle = after.length ? { width: after.at(-1)!.width, at: after.at(-1)!.at - s1 } : null;
        }
        if (name === 'anim' || name === 'video' || name === 'scripts') {
          // The witness counts the page's frames: how old each painted picture is.
          await evaluate('(() => { window.__tick = true; return true; })()');
          const m0 = Date.now(); a = sample(core.pid, viewerPids); await sleep(SECONDS * 1000); b = sample(core.pid, viewerPids);
          const m1 = Date.now(), pageFps = Math.round(await evaluate<number>('__fps'));
          await evaluate('(() => { window.__tick = false; return true; })()');
          row.motion = { ...usage(a, b), ...flow(await notes(), await events(), m0, m1), pageFps };
        }
        results.push(row);
        console.log(JSON.stringify(row));
        if (values.json) appendFileSync(values.json, `${JSON.stringify({ header, ...row })}\n`);
      }
    } finally {
      await page.close().catch(() => {});
      pages.splice(pages.indexOf(page), 1);
    }
  }

  if (values.idle) {
    // No viewer: the tab awake for its first 30 s, then asleep.
    await command({ kind: 'navigate', url: pageUrl('anim') });
    await sleep(4000);
    let a = sample(core.pid, []); await sleep(10_000); let b = sample(core.pid, []);
    const awake = usage(a, b);
    await sleep(25_000);
    a = sample(core.pid, []); await sleep(10_000); b = sample(core.pid, []);
    const asleep = usage(a, b);
    const row = { label: values.label, gpu: values.gpu, page: 'anim', idle: { awake, asleep } };
    results.push(row); console.log(JSON.stringify(row));
    if (values.json) appendFileSync(values.json, `${JSON.stringify({ header, ...row })}\n`);
  }

  if (values.relay) {
    // A second member draws; the viewer reaches it through the first one, then directly.
    const otherTrace = join(work, 'trace-b.jsonl');
    const desk = await startTraced(otherTrace);
    const b = await connect(desk.url, desk.token);
    await owner.call('group.create', { name: 'Bench' });
    const { invite } = await owner.call('group.invite', {});
    const coreId = (await b.call('group.join', { invite })).self;
    const deskProject = await b.call('projects.add', { path: desk.dataDir, name: 'Desk' });
    const deskAccount = (await b.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const deskThread = await b.call('threads.create', { projectId: deskProject.id, providerId: 'echo', accountId: deskAccount.id, title: 'Relayed' });
    const deskTab = (await b.call('browser.command', { threadId: deskThread.id, action: { kind: 'open', url: pageUrl('anim') } })).tabId!;
    await b.call('browser.command', { threadId: deskThread.id, tabId: deskTab, action: { kind: 'resize', width: 1200, height: 800 } });
    for (const way of ['direct', 'relay'] as const) {
      let viewer: Awaited<ReturnType<typeof connect>>, base: string;
      if (way === 'direct') { const { grant } = await b.call('pairing.grant', {}); viewer = await connect(desk.url, '', { grant, client: { name: 'pwa', version: 'bench' } }); base = desk.url; }
      else {
        const { grant } = await owner.call('pairing.grant', {});
        const phone = await connect(core.url, '', { grant, client: { name: 'pwa', version: 'bench' } });
        const { ticket } = await phone.call('group.ticket', { coreId });
        base = groupRelayUrl(core.url, coreId);
        viewer = await connect(base, '', { ticket, relay: phone.session!.token, client: { name: 'pwa', version: 'bench' } });
      }
      await viewer.call('threads.subscribe', { threadId: deskThread.id });
      const answer = await viewer.call('browser.remoteStream', { threadId: deskThread.id, tabId: deskTab, maxWidth: 1200 }) as { path?: string };
      const socket = new WebSocket(base.replace(/^http/, 'ws') + answer.path);
      socket.binaryType = 'arraybuffer';
      const seen: { at: number; bytes: number }[] = [];
      let page: { id: string } | null = null;
      socket.onmessage = ({ data }) => {
        if (typeof data === 'string') { const m = JSON.parse(data); if (m.type === 'page') page = m.page; return; }
        seen.push({ at: Date.now(), bytes: (data as ArrayBuffer).byteLength });
        socket.send('{"type":"ack"}');
      };
      await new Promise<void>((resolve, reject) => { socket.onopen = () => resolve(); socket.onerror = () => reject(new Error('the stream did not open')); });
      await sleep(2000);
      const from = seen.length, began = Date.now();
      await sleep(SECONDS * 1000);
      const span = (Date.now() - began) / 1000, got = seen.slice(from);
      // Taps on the page: the reply's round trip.
      const trips: number[] = [];
      for (let i = 0; i < 8 && page; i++) {
        const sent = Date.now();
        await viewer.call('browser.remoteInput', { threadId: deskThread.id, frameId: (page as { id: string }).id, input: { kind: 'pointer', action: 'move', x: 0.5, y: 0.5, width: 1200, height: 800, buttons: 0 } } as never).catch(() => {});
        trips.push(Date.now() - sent);
        await sleep(200);
      }
      socket.close(); viewer.close();
      const row = { label: values.label, gpu: values.gpu, page: 'anim', relay: way, picturesPerS: +(got.length / span).toFixed(1), kibPerS: Math.round(got.reduce((x, y) => x + y.bytes, 0) / 1024 / span), inputTripMedian: Math.round(median(trips)), inputTripP90: Math.round(pct(trips, 0.9)) };
      results.push(row); console.log(JSON.stringify(row));
      if (values.json) appendFileSync(values.json, `${JSON.stringify({ header, ...row })}\n`);
    }
    b.close();
  }
  owner.close();
} finally {
  for (const page of pages) await page.close().catch(() => {});
  for (const core of cores.reverse()) await core.stop().catch(() => { killProcessTree(core.pid); });
  site.stop(true);
  if (values.shapes && existsSync(traceFile)) copyFileSync(traceFile, join(values.shapes, 'trace.jsonl'));
  rmSync(work, { recursive: true, force: true });
}
void writeFileSync;