/**
 * The agent's browser of a server, streamed to its viewer as encoded video
 * rather than JPEG pictures: a prototype that measures both on the same
 * made-up pages. Nothing here is wired into Boite.
 *
 * A headless Chromium starts as the core starts it (`chromiumArgs` and
 * `gpuArgs`, a fresh profile), drawing in software (`--disable-gpu
 * --disable-software-rasterizer`) unless `--mode gpu`. One tab shows a page of
 * `server-browser-pages.ts` (`anim`, `text` scrolled two CSS pixels a frame,
 * `scripts`) at each width, the page that wide in CSS pixels and drawn at the
 * scale the core's arguments force (`--force-device-scale-factor`), or at
 * `--scale`; `--theme dark` lays a dark theme over the light pages. A second
 * hidden Chrome is the viewer: one tab that draws every picture it gets on a
 * canvas, at a density of 1. Paths:
 *
 *   jpeg                the core's screencast at JPEG quality 70, through the
 *                       production `PushStream` and `StreamWire`, decoded by
 *                       `createImageBitmap` as the UI does
 *   <codec>-tab         the tab captured with no JPEG (`getDisplayMedia`, the
 *                       tab picked by `--auto-select-tab-capture-source-by-title`),
 *                       read by `MediaStreamTrackProcessor` and encoded by
 *                       WebCodecs in a second tab of the same Chromium
 *   <codec>-screencast  the same screencast's JPEGs, decoded and encoded there
 *
 * Codecs: h264 (avc1, Annex B), vp8, vp9, av1, hevc, run where
 * `VideoEncoder.isConfigSupported` says so, at `latencyMode: 'realtime'`, a
 * variable bitrate of `--kbps` (by default 800, 2000 and 3500 kbit/s at 418,
 * 1280 and 1920 px), a key frame every `--key-seconds`, `contentHint` `--hint`,
 * and `prefer-software` (`prefer-hardware` with `--mode gpu`). A chunk goes
 * from the encoder's tab to the bench and on to the viewer, whose
 * `VideoDecoder` (`--decoder`) decodes it. Measured over `--seconds`, after the
 * first picture drawn and `--warmup`, for each page, width and path:
 *
 *   start   the feed's start to the first picture drawn
 *   delay   the page's animation frame to the viewer's first decoded picture
 *           that shows it (the page's two witness squares count its frames),
 *           median and 90th percentile, split into capture (to the frame in
 *           hand: the JPEG at the bench, or the captured frame in the encoder's
 *           tab), to encoder (screencast feed: relay and JPEG decode), encode,
 *           relay (to the viewer's socket) and decode (to drawn)
 *   fps     pictures drawn per second, and pictures sent
 *   KiB/s   payload on the viewer's socket, headers excluded, and per picture
 *   CPU     Chromium's process tree and the viewer's, in % of one core, from
 *           `Win32_Process` (`/proc` on Linux) before and after, split by
 *           process type; the bench's own relay
 *   memory  the working sets of both trees
 *
 * and, with `--captures`, a PNG of the viewer's canvas at the end of each run
 * of a page in `--capture-pages`. Every process of the bench, both browsers'
 * trees included, is held to `--mask` (Windows), and the bench waits while
 * `bench/server-browser.ts` runs, and measures again a run it started during.
 * Clocks: one machine, `Date.now()` everywhere.
 *
 *   bun bench/server-browser-video.ts [--mode software|gpu] [--widths 418,1280,1920]
 *     [--pages anim,text,scripts] [--paths jpeg,h264-tab,vp8-tab,vp9-tab,av1-tab]
 *     [--seconds 8] [--warmup 2] [--kbps <n>] [--key-seconds 4] [--fps 30] [--hint text|none]
 *     [--decoder no-preference|prefer-software|prefer-hardware] [--mask 0x5500]
 *     [--scale core|1|2] [--theme light|dark] [--capture-pages text] [--captures <dir>]
 *     [--json <file>] [--label <name>]
 *
 * Results: bench/results/2026-12-07-server-browser-video.md.
 */
import { appendFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import type { ServerWebSocket, Subprocess } from 'bun';
import { Cdp } from '../packages/core/src/browser/cdp.ts';
import { chromiumArgs, findChromium, gpuArgs, waitForEndpoint } from '../packages/core/src/browser/chromium.ts';
import { PushStream, StreamWire, type Picture } from '../packages/core/src/browser/push-stream.ts';
import { killProcessTree, removeDirectory } from '../tests/e2e/lib/cleanup.ts';
import { PAGE_HTML, type PageName } from './lib/server-browser-pages.ts';
import { DARK, ENCODER_HTML, SCROLL, SOURCE_TITLE, VIEWER_HTML } from './lib/video-pages.ts';

const { values } = parseArgs({ options: {
  mode: { type: 'string', default: 'software' }, widths: { type: 'string', default: '418,1280,1920' },
  pages: { type: 'string', default: 'anim,text,scripts' }, paths: { type: 'string', default: 'jpeg,h264-tab,vp8-tab,vp9-tab,av1-tab' },
  seconds: { type: 'string', default: '8' }, warmup: { type: 'string', default: '2' }, kbps: { type: 'string' },
  'key-seconds': { type: 'string', default: '4' }, fps: { type: 'string', default: '30' }, hint: { type: 'string', default: 'text' },
  decoder: { type: 'string', default: 'no-preference' }, theme: { type: 'string', default: 'light' }, mask: { type: 'string', default: '0x5500' },
  'capture-pages': { type: 'string', default: 'text' }, scale: { type: 'string', default: 'core' }, captures: { type: 'string' }, json: { type: 'string' }, label: { type: 'string', default: '' },
} });

const CODECS = { h264: 'avc1.42e028', vp8: 'vp8', vp9: 'vp09.00.40.08', av1: 'av01.0.08M.08', hevc: 'hvc1.1.6.L120.90' } as const;
type Codec = keyof typeof CODECS;
type Feed = 'tab' | 'screencast';
interface Path { name: string; codec: Codec | null; feed: Feed | null }

if (values.mode !== 'software' && values.mode !== 'gpu') throw new Error(`--mode is ${values.mode}; expected software or gpu`);
const GPU = values.mode === 'gpu';
const WIDTHS = values.widths.split(',').filter(Boolean).map(Number);
const PAGES = values.pages.split(',').filter(Boolean) as PageName[];
for (const page of PAGES) if (!(page in PAGE_HTML)) throw new Error(`--pages names ${page}; expected one of ${Object.keys(PAGE_HTML).join(', ')}`);
const PATHS: Path[] = values.paths.split(',').filter(Boolean).map(name => {
  if (name === 'jpeg') return { name, codec: null, feed: null };
  const [codec, feed] = name.split('-');
  if (!(codec! in CODECS) || (feed !== 'tab' && feed !== 'screencast')) throw new Error(`--paths names ${name}; expected jpeg or <${Object.keys(CODECS).join('|')}>-<tab|screencast>`);
  return { name, codec: codec as Codec, feed };
});
const SECONDS = Number(values.seconds), WARMUP_MS = Number(values.warmup) * 1000, KEY_MS = Number(values['key-seconds']) * 1000, FPS = Number(values.fps);
const HW = GPU ? 'prefer-hardware' : 'prefer-software';
const DECODER = values.decoder, HINT = values.hint, MASK = Number(values.mask);
const CAPTURE_PAGES = new Set(values['capture-pages'].split(',').filter(Boolean));
/** The page's height for a width: a side panel's for 418, the window's for the others. */
const HEIGHTS: Record<number, number> = { 418: 904, 1280: 720, 1920: 1080 };
const KBPS: Record<number, number> = { 418: 800, 1280: 2000, 1920: 3500 };
const heightOf = (width: number) => HEIGHTS[width] ?? Math.round(width * 9 / 32) * 2;
const kbpsOf = (width: number) => values.kbps ? Number(values.kbps) : KBPS[width] ?? Math.round(width * heightOf(width) * 0.0017);

const sleep = (ms: number) => Bun.sleep(ms);
const sorted = (a: number[]) => [...a].sort((x, y) => x - y);
const median = (a: number[]) => a.length ? sorted(a)[Math.floor(a.length / 2)]! : NaN;
const pct = (a: number[], p: number) => a.length ? sorted(a)[Math.min(a.length - 1, Math.floor(a.length * p))]! : NaN;
const round = (n: number, digits = 0) => Number.isFinite(n) ? Math.round(n * 10 ** digits) / 10 ** digits : null;
/** A PowerShell script's output. Never synchronous: the bench relays the video meanwhile. */
async function powershell(script: string): Promise<string> {
  const child = Bun.spawn(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script], { stdout: 'pipe', stderr: 'ignore', windowsHide: true });
  const out = await new Response(child.stdout).text();
  await child.exited;
  return out.trim();
}

// ---------------------------------------------------------------- processes

/** Whether `bench/server-browser.ts` runs: its measures go first, on processors of their own. */
async function mainBenchRunning(): Promise<boolean> {
  if (process.platform === 'win32') return (await powershell(`Get-CimInstance Win32_Process -Filter "Name like 'bun%'" | Where-Object { $_.CommandLine -match 'bench[\\\\/]server-browser\\.ts' } | Select-Object -ExpandProperty ProcessId`)).length > 0;
  if (process.platform !== 'linux') return false;
  return readdirSync('/proc').some(name => { try { return /^\d+$/.test(name) && /bench\/server-browser\.ts/.test(readFileSync(`/proc/${name}/cmdline`, 'utf8')); } catch { return false; } });
}
async function waitForQuiet(): Promise<void> {
  for (let waited = 0; await mainBenchRunning(); waited += 30) {
    if (waited === 0) console.log('bench/server-browser.ts is running: waiting for it to end before measuring');
    if (waited > 4 * 3600) throw new Error('bench/server-browser.ts ran for four more hours; stopped without measuring');
    await sleep(30_000);
  }
}

/** Holds this process, and what it starts afterwards, to `mask`. */
async function pinSelf(mask: number): Promise<string> {
  if (process.platform !== 'win32') return 'the whole machine (affinity is set on Windows only)';
  return `0x${Number(await powershell(`$p = Get-Process -Id ${process.pid}; $p.ProcessorAffinity = ${mask}; [int64]$p.ProcessorAffinity`)).toString(16)}`;
}
/** Holds a browser and every process under it to `mask`, those it started since included; answers the masks read back. */
async function pinTree(root: number, mask: number): Promise<string> {
  if (process.platform !== 'win32') return '-';
  const script = `$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId; $set = @{ ${root} = 1 }; do { $grew = $false; foreach ($p in $all) { if ($set.ContainsKey([int]$p.ParentProcessId) -and -not $set.ContainsKey([int]$p.ProcessId)) { $set[[int]$p.ProcessId] = 1; $grew = $true } } } while ($grew); $masks = @{}; foreach ($k in $set.Keys) { try { $proc = Get-Process -Id $k -ErrorAction Stop; if ([int64]$proc.ProcessorAffinity -ne ${mask}) { $proc.ProcessorAffinity = ${mask} }; $masks['0x' + ([int64]$proc.ProcessorAffinity).ToString('x')] = 1 } catch {} }; "$($set.Count) processes, " + (($masks.Keys | Sort-Object) -join ',')`;
  return powershell(script);
}

interface Proc { pid: number; parent: number; cpu: number; mib: number; type: string }
/** Every process: processor seconds, working set, and the Chromium process type (`main` for a browser's first process). */
async function processes(): Promise<Proc[]> {
  const typeOf = (command: string) => {
    const type = /--type=([a-z-]+)/.exec(command)?.[1] ?? 'main', sub = /--utility-sub-type=([A-Za-z_]+)/.exec(command)?.[1];
    return sub ? `${type}:${sub}` : type;
  };
  if (process.platform === 'linux') {
    const rows: Proc[] = [];
    for (const name of readdirSync('/proc')) {
      if (!/^\d+$/.test(name)) continue;
      try {
        const raw = readFileSync(`/proc/${name}/stat`, 'utf8'), f = raw.slice(raw.lastIndexOf(')') + 2).split(' ');
        rows.push({ pid: Number(name), parent: Number(f[1]), cpu: (Number(f[11]) + Number(f[12])) / 100, mib: Number(f[21]) * 4096 / 1048576, type: typeOf(readFileSync(`/proc/${name}/cmdline`, 'utf8')) });
      } catch { /* gone */ }
    }
    return rows;
  }
  const listed = await powershell(`Get-CimInstance Win32_Process | ForEach-Object { $c = [string]$_.CommandLine; $t = 'main'; if ($c -match '--type=([a-z-]+)') { $t = $matches[1] }; if ($c -match '--utility-sub-type=([A-Za-z_]+)') { $t = $t + ':' + $matches[1] }; "$($_.ProcessId) $($_.ParentProcessId) $($_.KernelModeTime + $_.UserModeTime) $($_.WorkingSetSize) $t" }`);
  return listed.split(/\r?\n/).map(line => line.trim().split(' ')).filter(row => row.length === 5)
    .map(([pid, parent, time, set, type]) => ({ pid: Number(pid), parent: Number(parent), cpu: Number(time) / 1e7, mib: Number(set) / 1048576, type: type! }));
}
interface Use { cpu: number; mib: number; count: number; types: Record<string, number> }
interface Sample { at: number; trees: Record<string, Use> }
/** Processor seconds and working sets of each named process tree, at the middle of the reading. */
async function sample(roots: Record<string, number>): Promise<Sample> {
  const before = performance.now(), rows = await processes(), at = (before + performance.now()) / 2;
  const trees: Record<string, Use> = {};
  for (const [name, root] of Object.entries(roots)) {
    const set = new Set([root]);
    for (let grew = true; grew;) { grew = false; for (const row of rows) if (set.has(row.parent) && !set.has(row.pid)) { set.add(row.pid); grew = true; } }
    const use: Use = { cpu: 0, mib: 0, count: 0, types: {} };
    for (const row of rows) if (set.has(row.pid)) { use.cpu += row.cpu; use.mib += row.mib; use.count++; use.types[row.type] = (use.types[row.type] ?? 0) + row.cpu; }
    trees[name] = use;
  }
  return { at, trees };
}
/** % of one core over the two samples, by tree and by process type; working sets at the end. */
function usage(a: Sample, b: Sample) {
  const s = (b.at - a.at) / 1000, share = (x = 0, y = 0) => Math.round((y - x) / s * 100);
  return Object.fromEntries(Object.keys(b.trees).map(name => {
    const x = a.trees[name]!, y = b.trees[name]!;
    const types = Object.fromEntries([...new Set([...Object.keys(x.types), ...Object.keys(y.types)])].map(type => [type, share(x.types[type], y.types[type])]).filter(([, v]) => v !== 0));
    return [name, { cpu: share(x.cpu, y.cpu), mib: Math.round(y.mib), processes: y.count, types }];
  }));
}

// ---------------------------------------------------------------- browsers

interface Browser { proc: Subprocess; cdp: Cdp; profile: string }
interface Tab { targetId: string; session: string }

async function launch(path: string, args: (profile: string) => string[]): Promise<Browser> {
  const profile = mkdtempSync(join(tmpdir(), 'boite-video-bench-'));
  const proc = Bun.spawn([path, ...args(profile)], { stdout: 'ignore', stderr: 'ignore', windowsHide: true });
  try {
    const cdp = await Cdp.connect(await waitForEndpoint(profile, proc.exited));
    await cdp.send('Browser.getVersion');
    return { proc, cdp, profile };
  } catch (error) {
    if (proc.exitCode === null) killProcessTree(proc.pid);
    throw error;
  }
}
/** A clean close first; the tree of a browser that stays is killed by the PID this bench started. */
async function close(browser: Browser): Promise<void> {
  await browser.cdp.send('Browser.close', {}, undefined, 3000).catch(() => {});
  await Promise.race([browser.proc.exited, sleep(5000)]);
  if (browser.proc.exitCode === null) { killProcessTree(browser.proc.pid); await Promise.race([browser.proc.exited, sleep(10_000)]); }
  browser.cdp.close();
  await removeDirectory(browser.profile);
}
async function openTab(browser: Browser, url: string): Promise<Tab> {
  const { targetId } = await browser.cdp.send<{ targetId: string }>('Target.createTarget', { url });
  const { sessionId } = await browser.cdp.send<{ sessionId: string }>('Target.attachToTarget', { targetId, flatten: true });
  await browser.cdp.send('Page.enable', {}, sessionId);
  // As the core keeps its tabs: shown, never throttled as a background one.
  await browser.cdp.send('Emulation.setFocusEmulationEnabled', { enabled: true }, sessionId);
  return { targetId, session: sessionId };
}
async function evaluate<T>(browser: Browser, tab: Tab, expression: string, userGesture = false): Promise<T> {
  const answer = await browser.cdp.send<{ result: { value?: unknown }; exceptionDetails?: { text?: string; exception?: { description?: string } } }>('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture }, tab.session, 60_000);
  if (answer.exceptionDetails) throw new Error(`${expression.slice(0, 60)}: ${(answer.exceptionDetails.exception?.description ?? answer.exceptionDetails.text ?? 'failed').split('\n')[0]}`);
  return answer.result.value as T;
}
async function waitFor(browser: Browser, tab: Tab, expression: string, timeoutMs = 20_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await evaluate<boolean>(browser, tab, `!!(${expression})`).catch(() => false))) {
    if (Date.now() > deadline) throw new Error(`${expression} stayed false for ${timeoutMs / 1000} s`);
    await sleep(100);
  }
}

// ---------------------------------------------------------------- the relay

type Role = 'enc' | 'view';
const relay: { enc: ServerWebSocket<Role> | null; view: ServerWebSocket<Role> | null; viewerAck: (() => void) | null; encoderAck: (() => void) | null } = { enc: null, view: null, viewerAck: null, encoderAck: null };
/** The viewer's header, then the payload. */
function toViewer(kind: number, ts: number, srcAt: number, inputAt: number, encodedAt: number, payload: Uint8Array): Uint8Array {
  const out = new Uint8Array(48 + payload.byteLength), view = new DataView(out.buffer);
  [kind, ts, srcAt, inputAt, encodedAt, Date.now()].forEach((value, i) => view.setFloat64(i * 8, value, true));
  out.set(payload, 48);
  return out;
}
const html = (body: string) => new Response(body, { headers: { 'content-type': 'text/html;charset=utf-8' } });
const site = Bun.serve<Role>({
  hostname: '127.0.0.1', port: 0,
  fetch(request, server) {
    const path = new URL(request.url).pathname.slice(1);
    if (path === 'enc' || path === 'view') return server.upgrade(request, { data: path }) ? undefined : new Response('not a websocket', { status: 400 });
    if (path === 'encoder') return html(ENCODER_HTML);
    if (path === 'viewer') return html(VIEWER_HTML);
    const page = PAGE_HTML[path as PageName];
    return page ? html(page) : new Response('not found', { status: 404 });
  },
  websocket: {
    perMessageDeflate: false,
    open(socket) { relay[socket.data] = socket; },
    close(socket) { if (relay[socket.data] === socket) relay[socket.data] = null; },
    message(socket, message) {
      if (typeof message === 'string') { (socket.data === 'view' ? relay.viewerAck : relay.encoderAck)?.(); return; }
      if (socket.data !== 'enc' || message.byteLength < 40) return;
      const head = new DataView(message.buffer, message.byteOffset, 40), at = (i: number) => head.getFloat64(i * 8, true);
      relay.view?.send(toViewer(at(4) === 1 ? 1 : 2, at(0), at(1), at(2), at(3), message.subarray(40)));
    },
  },
});
const pageUrl = (name: string) => `${site.url.href}${name}`;

// ---------------------------------------------------------------- the run

interface Row { kind: number; ts: number; srcAt: number; inputAt: number; encodedAt: number; relayAt: number; arrivedAt: number; bytes: number; decodedAt: number; w: number; width: number; height: number }
interface Collected { rows: Row[]; arrivals: { at: number; bytes: number; kind: number }[]; errors: string[]; queue: number }
interface EncoderStats { frames: number; dropped: number; read: number; skipped: number; gaps: [number, number][]; chunks: number; bytes: number; keys: number; keyBytes: number; encodeMs: number[]; errors: string[]; configured: Record<string, unknown> | null; capture: Record<string, unknown> | null }

/**
 * The delay of each picture that first shows a frame of the page, by the
 * witness squares it reads: the latest frame of the page with that count, no
 * later than the picture, after the previous picture's and within two seconds.
 * A picture whose squares read otherwise is counted as unread.
 */
function delays(rows: Row[], ticks: [number, number][], feed: Feed | null) {
  const byWitness = new Map<number, { index: number; at: number }[]>();
  ticks.forEach(([w, at], index) => { let list = byWitness.get(w); if (!list) byWitness.set(w, list = []); list.push({ index, at }); });
  const total: number[] = [], steps: Record<string, number[]> = { capture: [], toEncoder: [], encode: [], relay: [], decode: [] };
  let last = -1, previous = -1, unread = 0;
  const slow: [number, number][] = [];
  for (const row of [...rows].sort((a, b) => a.decodedAt - b.decodedAt)) {
    if (row.w === previous) continue;
    previous = row.w;
    const list = byWitness.get(row.w) ?? [];
    let hit: { index: number; at: number } | undefined;
    for (let i = list.length - 1; i >= 0; i--) if (list[i]!.at <= row.decodedAt) { hit = list[i]; break; }
    if (!hit || hit.index <= last || row.decodedAt - hit.at > 2000) { unread++; continue; }
    last = hit.index;
    total.push(row.decodedAt - hit.at);
    if (row.decodedAt - hit.at > 300 && slow.length < 12) slow.push([hit.at, Math.round(row.decodedAt - hit.at)]);
    steps.capture!.push((feed === 'tab' ? row.inputAt : row.srcAt) - hit.at);
    if (feed === 'screencast') steps.toEncoder!.push(row.inputAt - row.srcAt);
    if (feed) steps.encode!.push(row.encodedAt - row.inputAt);
    steps.relay!.push(row.arrivedAt - (feed ? row.encodedAt : row.srcAt));
    steps.decode!.push(row.decodedAt - row.arrivedAt);
  }
  return { n: total.length, unread, slow, median: round(median(total)), p90: round(pct(total, 0.9)), steps: Object.fromEntries(Object.entries(steps).filter(([, v]) => v.length).map(([k, v]) => [k, round(median(v))])) };
}

function encoderConfig(codec: Codec, width: number, height: number, kbps: number): Record<string, unknown> {
  return {
    codec: CODECS[codec], width, height, bitrate: kbps * 1000, bitrateMode: 'variable', framerate: FPS, latencyMode: 'realtime', hardwareAcceleration: HW,
    ...(HINT !== 'none' ? { contentHint: HINT } : {}),
    // AV1's screen tools (palette, intra block copy), as WebRTC uses them for a shared screen.
    ...(codec === 'av1' && HINT !== 'none' ? { av1: { forceScreenContentTools: true } } : {}),
    ...(codec === 'h264' ? { avc: { format: 'annexb' } } : codec === 'hevc' ? { hevc: { format: 'annexb' } } : {}),
  };
}

const capturesDir = values.captures ?? null;
if (capturesDir) mkdirSync(capturesDir, { recursive: true });
const browsers: Browser[] = [];
const results: Record<string, unknown>[] = [];
const write = (row: Record<string, unknown>) => { results.push(row); if (values.json) appendFileSync(values.json, `${JSON.stringify(row)}\n`); };

try {
  await waitForQuiet();
  const affinity = await pinSelf(MASK);
  const found = findChromium();
  if (found.path === null) throw new Error(found.reason);
  const gpu = gpuArgs(process.platform, GPU ? {} : { BOITE_BROWSER_GPU: 'off' });
  const quiet = '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1';
  // The core's arguments, on a loopback port everywhere (the bench cannot open the browser's descriptors 3 and 4).
  // The core's scale, or `--scale`'s with the screen `chromiumArgs` gives at it (Chrome divides `--screen-info` by the scale twice).
  const scale = values.scale === 'core' ? Number(/--force-device-scale-factor=(\d+)/.exec(chromiumArgs('', 'win32', undefined, gpu).join(' '))?.[1] ?? 1) : Number(values.scale);
  const scaled = (args: string[]) => values.scale === 'core' ? args : args.map(arg => arg.startsWith('--force-device-scale-factor=') ? `--force-device-scale-factor=${scale}` : arg.startsWith('--screen-info=') ? `--screen-info={${1920 * scale ** 2}x${1080 * scale ** 2}}` : arg);
  const server = await launch(found.path, profile => [...scaled(chromiumArgs(profile, 'win32', undefined, gpu)), `--auto-select-tab-capture-source-by-title=${SOURCE_TITLE}`, quiet]);
  browsers.push(server);
  // The viewer: a hidden Chrome as a client with a GPU runs one (`BrowserPage.launch`), at a density of 1.
  const viewerGpu = process.platform === 'win32' ? ['--use-gl=angle', '--use-angle=d3d11'] : process.platform === 'linux' ? ['--enable-gpu', '--use-gl=angle', '--use-angle=gl-egl', '--disable-software-rasterizer'] : [];
  const viewer = await launch(found.path, profile => ['--headless=new', ...viewerGpu, '--mute-audio', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update',
    '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows', '--disable-renderer-backgrounding', '--hide-scrollbars', '--force-device-scale-factor=1',
    '--window-size=1960,1160', `--user-data-dir=${profile}`, '--remote-debugging-port=0', quiet, 'about:blank']);
  browsers.push(viewer);
  const roots = { chromium: server.proc.pid, viewer: viewer.proc.pid };

  const content = await openTab(server, pageUrl('anim'));
  const encoder = await openTab(server, pageUrl('encoder'));
  const view = await openTab(viewer, pageUrl('viewer'));
  await viewer.cdp.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] }, view.session);
  await waitFor(server, encoder, `typeof __enc === 'object'`);
  await waitFor(viewer, view, `typeof __view === 'object'`);
  await evaluate(server, encoder, '__enc.open()');
  await evaluate(viewer, view, '__view.open()');

  const version = await server.cdp.send<{ product: string }>('Browser.getVersion');
  const renderer = await evaluate<string>(server, content, `(() => { const gl = document.createElement('canvas').getContext('webgl'); return gl ? gl.getParameter(gl.getExtension('WEBGL_debug_renderer_info')?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER) : 'no WebGL' })()`);
  const encoders = await evaluate<{ codec: string; hw: string; supported: boolean; read?: string[]; error?: string }[]>(server, encoder,
    `__enc.supported(${JSON.stringify((Object.keys(CODECS) as Codec[]).flatMap(codec => ['prefer-software', 'prefer-hardware'].map(hw => ({ ...encoderConfig(codec, 1280, 800, 2000), hardwareAcceleration: hw }))))})`);
  const decoders = await evaluate<{ codec: string; hw: string; supported: boolean }[]>(viewer, view,
    `__view.supported(${JSON.stringify(Object.values(CODECS).flatMap(codec => ['prefer-software', 'prefer-hardware'].map(hw => ({ codec, hardwareAcceleration: hw }))))})`);
  // What Chromium's GPU process says it can encode and decode in hardware, as `chrome://gpu` lists it.
  type Accel = { profile: string; maxResolution?: { width: number; height: number } };
  const accelerated = async (browser: Browser) => {
    let error: string | null = null;
    const info = await browser.cdp.send<{ gpu?: { videoEncoding?: Accel[]; videoDecoding?: Accel[]; featureStatus?: Record<string, string> } }>('SystemInfo.getInfo')
      .catch((e: unknown) => { error = e instanceof Error ? e.message : String(e); return null; });
    const list = (entries: Accel[] = []) => [...new Set(entries.map(e => `${e.profile}${e.maxResolution ? ` ${e.maxResolution.width}x${e.maxResolution.height}` : ''}`))];
    return { encoding: list(info?.gpu?.videoEncoding), decoding: list(info?.gpu?.videoDecoding), features: info?.gpu?.featureStatus ?? null, error };
  };
  const header = { header: true, at: new Date().toISOString(), label: values.label, platform: process.platform, bun: Bun.version, browser: version.product, mode: values.mode, renderer, scale, hw: HW, decoder: DECODER, hint: HINT,
    keySeconds: KEY_MS / 1000, fps: FPS, seconds: SECONDS, affinity, pinned: { chromium: await pinTree(server.proc.pid, MASK), viewer: await pinTree(viewer.proc.pid, MASK) }, encoders, decoders,
    accelerated: { chromium: await accelerated(server), viewer: await accelerated(viewer) } };
  write(header);
  console.log(`server-browser-video ${header.at} ${values.label} ${process.platform} ${version.product}, Chromium ${GPU ? 'on the GPU' : 'drawing in software'} (${renderer}) at a scale of ${scale}, encoders ${HW}, bench ${affinity}, Chromium ${header.pinned.chromium}, viewer ${header.pinned.viewer}`);
  const supportedEncoders = new Set(encoders.filter(e => e.supported && e.hw === HW).map(e => e.codec));
  console.log(`encoders (${HW}): ${encoders.filter(e => e.hw === HW).map(e => `${e.codec} ${e.supported ? 'yes' : 'no'}${e.read && !e.read.includes('contentHint') ? ' (contentHint not read)' : ''}`).join(', ')}`);
  console.log(`viewer decoders: ${decoders.map(d => `${d.codec} ${d.hw} ${d.supported ? 'yes' : 'no'}`).join(', ')}`);
  console.log(`Chromium's hardware encoders: ${header.accelerated.chromium.encoding.join(', ') || 'none'}`);

  /** The page at a width, its frames counted and, for `text`, scrolled; titled so a tab capture picks it. */
  async function showPage(page: PageName, width: number, height: number): Promise<void> {
    // The window the size of the view: the core's 1280x800 window shows a wider view smaller, and a tab capture takes the whole window.
    const { windowId } = await server.cdp.send<{ windowId: number }>('Browser.getWindowForTarget', { targetId: content.targetId });
    await server.cdp.send('Browser.setWindowBounds', { windowId, bounds: { width, height } });
    await server.cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false }, content.session);
    const url = pageUrl(page);
    await server.cdp.send('Page.navigate', { url }, content.session);
    await waitFor(server, content, `location.href === ${JSON.stringify(url)} && document.readyState === 'complete' && window.__ev`);
    await evaluate(server, content, `(() => { document.title = ${JSON.stringify(SOURCE_TITLE)}; window.__tick = true; return true; })()`);
    if (values.theme === 'dark') await evaluate(server, content, `(() => { const s = document.createElement('style'); s.textContent = ${JSON.stringify(DARK)}; document.head.append(s); return true; })()`);
    if (page === 'text') await evaluate(server, content, SCROLL);
  }

  async function run(page: PageName, width: number, path: Path): Promise<Record<string, unknown>> {
    const height = heightOf(width), kbps = path.codec ? kbpsOf(width) : null;
    const base = { mode: values.mode, label: values.label, page, width, height, path: path.name, codec: path.codec, feed: path.feed, kbps };
    if (path.codec && !supportedEncoders.has(CODECS[path.codec])) return { ...base, skipped: `${CODECS[path.codec]} is not supported with ${HW}` };
    await showPage(page, width, height);
    await evaluate(viewer, view, `__view.configure(${JSON.stringify(path.codec ? { mode: 'video', codec: CODECS[path.codec], hw: DECODER } : { mode: 'jpeg' })})`);
    let stream: PushStream | null = null, wire: StreamWire | null = null, stats: EncoderStats | null = null, seq = 0;
    const arrived = new WeakMap<Picture, number>();
    const started = Date.now();
    try {
      if (path.codec) await evaluate(server, encoder, `__enc.start(${JSON.stringify(encoderConfig(path.codec, width, height, kbps!))}, ${KEY_MS})`);
      if (path.feed === 'tab') await evaluate(server, encoder, `__enc.capture(${width}, ${height}, ${FPS})`, true);
      else {
        const direct = path.codec === null;
        const sent = new StreamWire(picture => {
          const srcAt = arrived.get(picture) ?? Date.now();
          seq++;
          if (direct) { relay.view?.send(toViewer(0, seq, srcAt, 0, 0, picture.jpeg)); return; }
          const out = new Uint8Array(16 + picture.jpeg.byteLength), head = new DataView(out.buffer);
          head.setFloat64(0, srcAt, true); head.setFloat64(8, seq, true); out.set(picture.jpeg, 16);
          relay.enc?.send(out);
        });
        wire = sent;
        if (direct) relay.viewerAck = () => sent.acked(); else relay.encoderAck = () => sent.acked();
        stream = new PushStream(server.cdp, content.targetId, { maxWidth: width, quality: 70 }, capture => capture());
        stream.attach(picture => { arrived.set(picture, Date.now()); sent.offer(picture); });
        await stream.start();
      }
      // The first picture drawn (a hardware decoder can take a second to start), then the warm-up.
      await waitFor(viewer, view, '__view.rows.length > 0');
      const firstPictureMs = Math.round(await evaluate<number>(viewer, view, '__view.rows[0].decodedAt') - started);
      await sleep(WARMUP_MS);
      await pinTree(server.proc.pid, MASK); await pinTree(viewer.proc.pid, MASK);
      const s0 = await sample(roots), c0 = process.cpuUsage(), t0 = Date.now();
      await sleep(SECONDS * 1000);
      const t1 = Date.now(), c1 = process.cpuUsage(c0), s1 = await sample(roots);
      let png: string | null = null;
      if (capturesDir && CAPTURE_PAGES.has(page)) {
        const data = await evaluate<string>(viewer, view, '__view.png()');
        png = join(capturesDir, `${values.mode}-${page}-${width}-${path.name}.png`);
        writeFileSync(png, Buffer.from(data.slice(data.indexOf(',') + 1), 'base64'));
      }
      const got = await evaluate<Collected>(viewer, view, `__view.collect(${t0}, ${t1})`);
      const ticks = await evaluate<[number, number][]>(server, content, `window.__ev.filter(e => e.type === 'tick').map(e => [e.w, e.at])`);
      if (path.codec) stats = await evaluate<EncoderStats>(server, encoder, '__enc.stop()');
      const span = (t1 - t0) / 1000, bytes = got.arrivals.reduce((sum, a) => sum + a.bytes, 0);
      const cpu = usage(s0, s1);
      return {
        ...base, seconds: round(span, 1), firstPictureMs, fps: round(got.rows.length / span, 1), sentFps: round(got.arrivals.length / span, 1),
        kibPerSecond: round(bytes / 1024 / span), kibPerPicture: round(bytes / 1024 / Math.max(1, got.arrivals.length), 1),
        delay: delays(got.rows, ticks, path.feed), chromium: cpu.chromium, viewer: cpu.viewer,
        bench: Math.round((c1.user + c1.system) / 1000 / (t1 - t0) * 100),
        picture: got.rows.at(-1) ? [got.rows.at(-1)!.width, got.rows.at(-1)!.height] : null,
        encoder: stats && { frames: stats.frames, dropped: stats.dropped, read: stats.read, skipped: stats.skipped, gaps: stats.gaps, chunks: stats.chunks, keys: stats.keys, keyKiB: stats.keys ? round(stats.keyBytes / stats.keys / 1024, 1) : null,
          encodeMs: round(median(stats.encodeMs)), encodeP90: round(pct(stats.encodeMs, 0.9)), configured: stats.configured, capture: stats.capture, errors: stats.errors },
        viewerErrors: got.errors, decodeQueue: got.queue, png, witnesses: got.rows.slice(0, 12).map(r => r.w), ticks: ticks.slice(-6),
      };
    } catch (error) {
      return { ...base, error: error instanceof Error ? error.message : String(error) };
    } finally {
      stream?.close(); wire?.close();
      relay.viewerAck = null; relay.encoderAck = null;
      if (path.codec && !stats) await evaluate(server, encoder, '__enc.stop()').catch(() => {});
      await evaluate(viewer, view, '__view.reset()').catch(() => {});
    }
  }

  for (const page of PAGES) {
    for (const width of WIDTHS) {
      for (const path of PATHS) {
        // A run during which bench/server-browser.ts started is measured again once it ends.
        let row: Record<string, unknown>;
        for (;;) {
          await waitForQuiet();
          row = await run(page, width, path);
          if (!(await mainBenchRunning())) break;
          console.log(`${page} ${width} ${path.name}: bench/server-browser.ts started meanwhile, measuring again after it`);
        }
        write(row);
        const r = row as { firstPictureMs?: number; fps?: number; kibPerSecond?: number; kibPerPicture?: number; delay?: { median: number; p90: number; n: number }; chromium?: { cpu: number }; viewer?: { cpu: number }; error?: string; skipped?: string };
        console.log(`${page} ${width} ${path.name}: ${r.error ?? r.skipped ?? `${r.fps} fps, ${r.kibPerSecond} KiB/s, ${r.kibPerPicture} KiB/picture, delay ${r.delay?.median}/${r.delay?.p90} ms (n ${r.delay?.n}), first picture ${r.firstPictureMs} ms, Chromium ${r.chromium?.cpu} %, viewer ${r.viewer?.cpu} %`}`);
      }
    }
  }
} finally {
  for (const browser of browsers.reverse()) await close(browser).catch((error: unknown) => console.warn(`closing a browser: ${String(error)}`));
  site.stop(true);
}

// ---------------------------------------------------------------- the table

type Done = { page: string; width: number; path: string; firstPictureMs: number; fps: number; sentFps: number; kibPerSecond: number; kibPerPicture: number; delay: { median: number; p90: number; steps: Record<string, number> };
  chromium: { cpu: number; mib: number }; viewer: { cpu: number; mib: number }; encoder: { dropped: number; frames: number; keyKiB: number | null } | null; error?: string; skipped?: string };
const done = results.filter(row => !row.header) as unknown as Done[];
console.log(`\n| page | width | path | fps (sent) | KiB/s | KiB/picture | delay median / p90 ms | capture / to enc / encode / relay / decode | first picture ms | Chromium % | viewer % | Chromium MiB | viewer MiB | dropped |`);
console.log('|---|---|---|---|---|---|---|---|---|---|---|---|---|---|');
for (const row of done) {
  if (row.error || row.skipped) { console.log(`| ${row.page} | ${row.width} | ${row.path} | ${row.error ?? row.skipped} |`); continue; }
  const s = row.delay.steps, step = (k: string) => s[k] ?? '–';
  console.log(`| ${row.page} | ${row.width} | ${row.path} | ${row.fps} (${row.sentFps}) | ${row.kibPerSecond} | ${row.kibPerPicture} | ${row.delay.median} / ${row.delay.p90} | ${step('capture')} / ${step('toEncoder')} / ${step('encode')} / ${step('relay')} / ${step('decode')} | ${row.firstPictureMs} | ${row.chromium.cpu} | ${row.viewer.cpu} | ${row.chromium.mib} | ${row.viewer.mib} | ${row.encoder ? `${row.encoder.dropped}/${row.encoder.frames}` : '–'} |`);
}
