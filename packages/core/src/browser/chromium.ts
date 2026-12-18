/*
 * Finds a Chromium-based browser on this machine and starts it headless for
 * one profile folder. The core speaks the DevTools protocol to it; nothing of
 * it is shown on screen.
 */
import { accessSync, constants, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { cpus } from 'node:os';
import { join } from 'node:path';
import type { BrowserUserAgent } from '@boite/contracts';
import type { Cdp } from './cdp.ts';

/**
 * How many device pixels the agent's browser draws per CSS pixel. On a GPU,
 * two, as T3 Code's does: a screencast ignores an emulated scale, and a real
 * one keeps its frames sharp on a dense screen. Drawn in software (`gpu` turns
 * the GPU off), one: a page costs about a third of the processor (2026-12-07,
 * an animated page of 418 × 904 screencast without pause on 4 cores: 137 % of
 * a core at 2, 42 % at 1; 1264 × 705: 234 % and 85 %), the agent's
 * screenshots are given at the page's size either way, and a viewer at a
 * density of 1 is sent the same pictures. A denser screen shows them softer.
 */
export function renderScale(gpu: string[] = gpuArgs()): 1 | 2 {
  return gpu.includes('--disable-gpu') ? 1 : 2;
}

export interface ChromiumFound { path: string }
export interface ChromiumMissing { path: null; reason: string }

/** Chromium-based browsers by command name, the first found wins. */
const COMMANDS = ['google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser', 'microsoft-edge', 'microsoft-edge-stable', 'brave-browser'];

/**
 * Where Google's packages install Chrome on Linux, stable first. They come
 * before any command on `PATH`: a `google-chrome` there can be Chrome for
 * Testing, whose brand list says "Chromium" and whose build never updates,
 * two things a site reads. The stable channel says "Google Chrome" and
 * follows the releases a site sees from everyone else.
 */
const LINUX_CANDIDATES = ['/opt/google/chrome/chrome', '/opt/google/chrome-beta/chrome', '/opt/google/chrome-unstable/chrome'];

function windowsCandidates(env: Record<string, string | undefined>): string[] {
  const roots = [env.ProgramFiles, env['ProgramFiles(x86)'], env.LOCALAPPDATA].filter((root): root is string => !!root);
  return roots.flatMap(root => [
    join(root, 'Google', 'Chrome', 'Application', 'chrome.exe'),
    join(root, 'Microsoft', 'Edge', 'Application', 'msedge.exe'),
    join(root, 'Chromium', 'Application', 'chrome.exe'),
    join(root, 'BraveSoftware', 'Brave-Browser', 'Application', 'brave.exe'),
  ]);
}

const MAC_CANDIDATES = [
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
  '/Applications/Brave Browser.app/Contents/MacOS/Brave Browser',
];

/**
 * `BOITE_BROWSER` names the executable when set, and is the only place looked
 * at then. Otherwise Chrome, Chromium, Edge or Brave, where each installs.
 * `exists` is a test seam.
 */
export function findChromium(env: Record<string, string | undefined> = process.env, platform = process.platform, which: (name: string) => string | null = name => Bun.which(name), exists: (path: string) => boolean = existsSync): ChromiumFound | ChromiumMissing {
  const wanted = env.BOITE_BROWSER?.trim();
  if (wanted) return exists(wanted) ? { path: wanted } : { path: null, reason: `BOITE_BROWSER names ${wanted}, which does not exist` };
  const candidates = platform === 'win32' ? windowsCandidates(env) : platform === 'darwin' ? MAC_CANDIDATES : platform === 'linux' ? LINUX_CANDIDATES : [];
  for (const candidate of candidates) if (exists(candidate)) return { path: candidate };
  for (const name of COMMANDS) {
    const found = which(name);
    if (found) return { path: found };
  }
  return { path: null, reason: 'no Chromium-based browser (Chrome, Chromium, Edge or Brave) was found on this machine; install one or set BOITE_BROWSER to its executable' };
}

const DISK_CACHE_BYTES = 64 * 1024 * 1024;

/**
 * What a profile made before `--disable-component-update` downloaded or
 * cached for the browser itself: components, provenance models and the two
 * caches. Never cookies, logins or `Local State`.
 */
const PROFILE_LEFTOVERS = [
  'component_crx_cache', 'ProvenanceData', 'ProvenanceDataAllowList', 'ProvenanceDataTensors',
  'Edge Wallet', 'Edge Entity Extraction', 'Edge Shopping', join('Default', 'Cache'), join('Default', 'Code Cache'),
];
const TRIMMED = 'boite-trimmed';

/**
 * Removes those folders from a profile once, before its browser starts. The
 * mark stays only when every one went, so a folder still held is tried again
 * at the next start.
 */
export function trimProfile(profileDir: string): void {
  const mark = join(profileDir, TRIMMED);
  if (existsSync(mark)) return;
  let complete = true;
  for (const name of PROFILE_LEFTOVERS) {
    try { rmSync(join(profileDir, name), { recursive: true, force: true }); } catch { complete = false; }
  }
  if (complete) writeFileSync(mark, '');
}

/** What `gpuArgs` reads of the machine; a test seam. */
export interface GpuProbe {
  /** Linux: a DRM render node this account may open for reading and writing. */
  renderNode(): boolean;
  /** Linux: a Vulkan driver is installed (a manifest under `vulkan/icd.d`). */
  vulkanDriver(): boolean;
  /** macOS: the machine is a virtual one. */
  virtualMac(): boolean;
}

const VULKAN_ICD_DIRS = ['/usr/share/vulkan/icd.d', '/etc/vulkan/icd.d', '/usr/local/share/vulkan/icd.d'];

const MACHINE_GPU: GpuProbe = {
  renderNode: () => {
    try {
      return readdirSync('/dev/dri').some(name => {
        if (!name.startsWith('renderD')) return false;
        try { accessSync(join('/dev/dri', name), constants.R_OK | constants.W_OK); return true; } catch { return false; }
      });
    } catch { return false; }
  },
  vulkanDriver: () => VULKAN_ICD_DIRS.some(dir => { try { return readdirSync(dir).some(name => name.endsWith('.json')); } catch { return false; } }),
  // Apple's hypervisor names its processor "Apple M1 (Virtual)"; an Intel guest is not told apart and sets BOITE_BROWSER_GPU=off.
  virtualMac: () => /virtual/i.test(cpus()[0]?.model ?? ''),
};

/**
 * The options that decide where pages and WebGL are drawn. A desktop Chrome
 * has WebGL on the machine's GPU, and a page that finds none takes the
 * browser for a headless one, so the GPU is on wherever one is usable:
 *
 * - Windows: Chrome's own choice (Direct3D 11 through ANGLE).
 * - macOS: Chrome's own choice (Metal), except in a virtual machine, where
 *   Chrome's GPU process lost its Metal device on the paravirtual GPU and no
 *   DevTools command was answered for 10 to 30 seconds (2026-10-20).
 * - Linux: only with a render node under `/dev/dri` this account may open.
 *   ANGLE then goes over Vulkan when a Vulkan driver is installed, which
 *   needs no system libEGL or display; otherwise over Chrome's default (EGL).
 *
 * Software WebGL is off everywhere (`--disable-software-rasterizer`): where
 * the GPU does not start, a page gets no WebGL rather than SwiftShader, whose
 * renderer string names it and which takes every core. Without that option
 * Chrome 157 fell back to SwiftShader on Linux by itself (2026-11-14).
 * `BOITE_BROWSER_GPU=off` turns the GPU off on a machine where it misbehaves.
 */
export function gpuArgs(platform = process.platform, env: Record<string, string | undefined> = process.env, probe: GpuProbe = MACHINE_GPU): string[] {
  const off = ['--disable-gpu', '--disable-software-rasterizer'];
  if (/^(off|0|false)$/i.test(env.BOITE_BROWSER_GPU?.trim() ?? '')) return off;
  if (platform === 'win32') return ['--disable-software-rasterizer'];
  if (platform === 'darwin') return probe.virtualMac() ? off : ['--disable-software-rasterizer'];
  if (!probe.renderNode()) return off;
  return [...(probe.vulkanDriver() ? ['--use-angle=vulkan'] : []), '--disable-software-rasterizer'];
}

/**
 * Headless, muted, no first-run page, no sync or background downloads. The
 * window size is the page's viewport until a viewer or the agent sets one.
 * `--password-store=basic` and `--use-mock-keychain` keep Chromium from
 * asking the desktop's keyring for a password, which would open a dialog.
 *
 * A page on a GPU is drawn at twice its CSS size, as T3 Code's browser does
 * (https://github.com/pingdotgg/t3code, MIT License), and the frames a viewer
 * is sent follow its method (`push-stream.ts`). A screencast ignores the
 * device scale DevTools emulates, so only a real factor of 2 gives sharp
 * frames; in software a page is drawn at its size (`renderScale`).
 * `gpu` is where pages and WebGL are drawn (`gpuArgs`):
 * on the machine's GPU when it has a usable one, on the CPU and without
 * WebGL otherwise.
 *
 * Sites turn away a browser that says it is automated, so it says what the
 * same browser says with a window. `userAgent` replaces the one that names
 * `HeadlessChrome`, in every request, page, worker and popup.
 * `AutomationControlled` off leaves `navigator.webdriver` false; `--test-type`
 * keeps Chrome from showing a bar about that flag, which took 56 pixels of the
 * page. The screen is 1920 × 1080 CSS pixels rather than headless Chrome's
 * 800 × 600, smaller than its own window: `--screen-info` is given 7680 × 4320
 * at a scale of 2, as Chrome 157 divides it by the forced scale twice (3840 × 2160 gave a page
 * a screen of 960 × 540).
 */
export function chromiumArgs(profileDir: string, platform = process.platform, userAgent?: string, gpu: string[] = gpuArgs(platform)): string[] {
  return [
    ...gpu,
    `--force-device-scale-factor=${renderScale(gpu)}`,
    // Every tab of the agent counts as shown: none is throttled for being in the background.
    '--disable-background-timer-throttling',
    '--disable-renderer-backgrounding',
    '--disable-backgrounding-occluded-windows',
    '--headless=new',
    // The DevTools protocol runs over descriptors 3 and 4, never a port another process could reach.
    // Bun cannot open those descriptors on Windows: there it is a random loopback port.
    ...(pipesDevTools(platform) ? ['--remote-debugging-pipe'] : ['--remote-debugging-port=0', '--remote-debugging-address=127.0.0.1']),
    `--user-data-dir=${profileDir}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--mute-audio',
    '--hide-scrollbars',
    '--window-size=1280,800',
    '--disable-background-networking',
    // No component downloads (Edge fetched about 400 MB of them into a profile), and a 64 MiB HTTP cache.
    '--disable-component-update',
    `--disk-cache-size=${DISK_CACHE_BYTES}`,
    '--disable-sync',
    // No back-forward cache: a page that history brings back loads again, so the DevTools runtime
    // is off before its scripts run when it is public (`page-runtime.ts`), instead of resuming under it.
    '--disable-features=Translate,MediaRouter,OptimizationHints,BackForwardCache',
    '--password-store=basic',
    '--use-mock-keychain',
    '--disable-blink-features=AutomationControlled',
    // A window a page opens from a script the agent ran, not a click, becomes a tab as in the desktop app's webviews,
    // which have no popup blocker: the conversation's tab limit is the bound (`#adopt` in `browser.ts`).
    '--disable-popup-blocking',
    '--test-type',
    // 1920 × 1080 CSS pixels: Chrome 157 and 158 divide the size by the forced scale twice.
    `--screen-info={${1920 * renderScale(gpu) ** 2}x${1080 * renderScale(gpu) ** 2}}`,
    ...(userAgent ? [`--user-agent=${userAgent}`] : []),
    'about:blank',
  ];
}

/**
 * What a browser says it is when it runs with a window: its user agent and
 * the client hints a page or a server can ask for, in the form
 * `Emulation.setUserAgentOverride` takes them.
 */
export interface BrowserIdentity { userAgent: string; metadata: Record<string, unknown> }

/**
 * Makes a page session, its workers and its requests show `identity`; a
 * session already gone ignores it. Null keeps Chrome's own.
 */
export function showIdentity(cdp: Pick<Cdp, 'send'>, identity: BrowserIdentity | null, sessionId: string): Promise<unknown> {
  if (!identity) return Promise.resolve();
  return cdp.send('Emulation.setUserAgentOverride', { userAgent: identity.userAgent, userAgentMetadata: identity.metadata }, sessionId).catch(() => {});
}

/** Empty preserves the native identity byte for byte; client hints still describe the real engine. */
export function profileIdentity(identity: BrowserIdentity, setting?: BrowserUserAgent): BrowserIdentity {
  if (!setting?.value.trim()) return identity;
  const value = setting.value.trim();
  return { ...identity, userAgent: setting.mode === 'suffix' ? `${identity.userAgent} ${value}` : value };
}

/** The brand Chrome adds to its list so that no site matches it exactly: "Not.A/Brand", "Not:A-Brand"… */
const GREASE_BRAND = /not.?a.?brand/i;

/**
 * The browser its client hints name: "Google Chrome", "Microsoft Edge"… and
 * its full version. `vendor` is false for one that names only "Chromium", as
 * Chrome for Testing and Chromium builds do: some sites refuse those. Null when
 * the identity names no brand.
 */
export function browserBrand(identity: BrowserIdentity): { name: string; version: string; vendor: boolean } | null {
  const listed = (key: string) => (Array.isArray(identity.metadata[key]) ? identity.metadata[key] as unknown[] : [])
    .filter((entry): entry is { brand: string; version: string } => typeof (entry as { brand?: unknown })?.brand === 'string' && typeof (entry as { version?: unknown }).version === 'string')
    .filter(entry => !GREASE_BRAND.test(entry.brand));
  const brands = [...listed('fullVersionList'), ...listed('brands')];
  const named = brands.find(entry => entry.brand !== 'Chromium') ?? brands[0];
  return named ? { name: named.brand, version: named.version, vendor: named.brand !== 'Chromium' } : null;
}

/** What the agent hears when a site refused a browser that names no vendor, and what the owner can do. */
export function vendorlessAdvice(brand: { name: string; version: string }): string {
  return `this machine's browser is ${brand.name} ${brand.version}, which names no vendor, as Chrome for Testing does, and some sites refuse it: once Google Chrome stable is installed there, Boite uses it unless BOITE_BROWSER names another`;
}

/**
 * Read in a page of the browser itself, without `--user-agent`: that flag
 * alone empties the high-entropy client hints (`fullVersionList`, the
 * platform's version). Client hints exist only in a secure context, which a
 * `file:` page is and `about:blank` is not. Null when the browser has none.
 */
export const IDENTITY_SCRIPT = `(async () => {
  if (location.protocol !== 'file:' || document.readyState === 'loading') return 'wait';
  const data = navigator.userAgentData;
  if (!data) return null;
  const high = await data.getHighEntropyValues(['architecture', 'bitness', 'formFactors', 'fullVersionList', 'model', 'platformVersion', 'wow64']);
  const metadata = {};
  for (const key of ['brands', 'fullVersionList', 'platform', 'platformVersion', 'architecture', 'model', 'mobile', 'bitness', 'wow64', 'formFactors']) if (high[key] !== undefined) metadata[key] = high[key];
  return { userAgent: navigator.userAgent, metadata };
})()`;

/** The user agent of the same browser with a window: headless Chrome names itself `HeadlessChrome`. */
export function windowedUserAgent(userAgent: string): string {
  return userAgent.replace(/\bHeadlessChrome\//, 'Chrome/');
}

/** A profile's cookies as the core saved them, beside the browser's own files. */
const COOKIE_FILE = 'boite-cookies.json';

/**
 * What the profile's browser held when it last closed, in the form
 * `Storage.setCookies` takes. An unreadable file reads as none.
 */
export function readSavedCookies(profileDir: string): Record<string, unknown>[] {
  try {
    const saved: unknown = JSON.parse(readFileSync(join(profileDir, COOKIE_FILE), 'utf8'));
    return Array.isArray(saved) ? saved.filter((cookie): cookie is Record<string, unknown> => !!cookie && typeof cookie === 'object') : [];
  } catch { return []; }
}

/**
 * Writes every cookie of a profile where only this account reads it, whole or
 * not at all. `cookies` are DevTools `Cookie` objects: the fields that only
 * describe them are dropped, and a session cookie keeps no expiry date.
 */
export function writeSavedCookies(profileDir: string, cookies: Record<string, unknown>[]): void {
  const kept = cookies.map(({ size: _size, session, expires, ...cookie }) => (session === true || typeof expires !== 'number' || expires <= 0 ? cookie : { ...cookie, expires }));
  const file = join(profileDir, COOKIE_FILE), partial = `${file}.part`;
  mkdirSync(profileDir, { recursive: true });
  writeFileSync(partial, JSON.stringify(kept), { mode: 0o600 });
  renameSync(partial, file);
}

/** Whether the DevTools protocol goes over the browser's own pipes on this OS, rather than a loopback port. */
export function pipesDevTools(platform = process.platform): boolean {
  return platform !== 'win32';
}

/** Where a fresh process writes its DevTools port: removed first, so a stale one is never read. */
export function clearActivePort(profileDir: string): void {
  rmSync(join(profileDir, 'DevToolsActivePort'), { force: true });
}

/** The browser endpoint once Chromium has written it: `ws://127.0.0.1:<port><path>`. */
export async function waitForEndpoint(profileDir: string, exited: Promise<unknown>, timeoutMs = 20_000): Promise<string> {
  const file = join(profileDir, 'DevToolsActivePort');
  let gone = false;
  void exited.then(() => { gone = true; });
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (gone) throw new Error('the browser exited while starting; another process may hold its profile folder');
    try {
      const [port, path] = readFileSync(file, 'utf8').split(/\r?\n/);
      if (port && /^\d+$/.test(port) && path?.startsWith('/devtools/browser/')) return `ws://127.0.0.1:${port}${path}`;
    } catch { /* not written yet */ }
    await Bun.sleep(50);
  }
  throw new Error(`the browser did not open its DevTools port within ${timeoutMs / 1000} seconds`);
}
