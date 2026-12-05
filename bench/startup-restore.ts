/**
 * How long a launch takes to give back the conversation that was open last
 * time: from the start of the page's navigation to the transcript drawn, to the
 * composer taking a typed key, and to Send being live. `startup.ts` times a
 * first launch on an empty data directory; this is the launch people do every
 * day, on a device that already holds its copy of the conversation.
 *
 *   bun run build:ui
 *   bun run bench/startup-restore.ts [--runs 5] [--rtt 150] [--only desktop|phone] [--link loopback|slow] [--json out.json]
 *     [--profile launch.cpuprofile]
 *
 * The core holds the long conversation of `tests/e2e/lib/long-thread.ts` (200
 * messages, about 48 MB of parts) and a short one. Each run is a new browser
 * profile that first opens the long conversation and waits until this device
 * keeps its encrypted copy (`lib/thread-snapshots.ts`), then a second browser
 * on that profile, as the app starts again, measured:
 * - desktop: 1280x900, the owner's token stored by the first visit; the
 *   desktop app takes keys in the conversation without a click, so keys are
 *   sent as soon as the composer holds the focus;
 * - phone: 390x844 with touch metrics, paired through a one-time grant, so the
 *   page signs with its device key; a phone user taps the field, so the field
 *   is tapped as soon as it is drawn, then the key sent.
 * Each on loopback and through a relay that holds each direction for half of
 * `--rtt` (the static files cross it too, as for a phone on 4G or a desktop
 * opening another machine). The relay does not delay the TCP handshake.
 *
 * Times come from the page's clock (`performance.now()`, zero at navigation
 * start), read by a DOM observer: headless Chrome without a compositor runs no
 * animation frame, so "drawn" means in the document, the frame after.
 * The browser process start is not counted; `startup.ts` measures the shell.
 * `--profile` writes the CPU profile of the last measured launch, for Chrome
 * DevTools; build the UI with `bunx vite build --sourcemap` in `packages/ui`
 * to read it in source names.
 */
import { mkdtempSync, writeFileSync } from 'node:fs';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { join } from 'node:path';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { mintPairing, pairingUrlOf, removeDirectory } from '../tests/e2e/lib/core.ts';
import { startCoreWithLongThread } from '../tests/e2e/lib/long-thread.ts';
import { ensureProductionUi } from '../tests/e2e/lib/prod-ui.ts';
import { startWire, type Wire } from './lib/wire.ts';

function flag(name: string, fallback: string): string {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? fallback : (process.argv[at + 1] ?? fallback);
}

const RUNS = Number(flag('runs', '5'));
const RTT_MS = Number(flag('rtt', '150'));
const ONLY = flag('only', '');
const LINK = flag('link', '');
const JSON_OUT = flag('json', '');
const PROFILE_OUT = flag('profile', '');
const KEY = 'h';
const RETAP_MS = 1_000;

/** Milliseconds from navigation start, null when it never happened within the run. */
interface Marks {
  fcp: number | null;
  /** The first socket opened, and its first frame back: the hello's answer. */
  socket: number | null;
  hello: number | null;
  /** A message of the long conversation in the timeline. */
  transcript: number | null;
  /** Phone only: the launch drew the list, not the conversation, and the conversation's row was tapped. */
  list: number | null;
  /** The composer's field on screen and reachable: its centre in the viewport and not under another layer. */
  composer: number | null;
  /** The field took the focus: by itself on desktop, from the tap on a phone. */
  focus: number | null;
  /** The typed key's `input` event on the field. */
  typed: number | null;
  /** Send enabled with the typed key in the field: the machine's own page replaced the copy. */
  send: number | null;
  /** The store's `boite:ready` mark. */
  ready: number | null;
}
interface Run extends Marks { kept: boolean }

/** Installed before the page's own scripts on every document of the measured launch. */
const PROBE = `(() => {
  const marks = window.__restore = { list: null, fcp: null, socket: null, hello: null, transcript: null, composer: null, focus: null, typed: null, send: null, ready: null };
  const Native = WebSocket;
  window.WebSocket = class extends Native {
    constructor(...args) {
      super(...args);
      this.addEventListener('open', () => { marks.socket ??= performance.now(); });
      this.addEventListener('message', () => { marks.hello ??= performance.now(); });
    }
  };
  const field = () => document.querySelector('[data-testid="composer-input"]');
  document.addEventListener('input', (event) => { if (event.target === field()) marks.typed ??= performance.now(); }, true);
  document.addEventListener('focusin', (event) => { if (event.target === field()) { look(); marks.focus ??= performance.now(); } }, true);
  // A message of the long conversation the user can see: on a phone, not the one kept hidden under the list.
  const shown = () => [...document.querySelectorAll('[data-testid="timeline"] [data-mid^="msg_fixture"]')].some(node => {
    if (!node.checkVisibility({ visibilityProperty: true })) return false;
    const box = node.getBoundingClientRect();
    return box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth;
  });
  // On a phone the conversation's field is built under the list, and slides in from the side once a row is tapped.
  const reachable = (node) => {
    if (!node?.checkVisibility({ visibilityProperty: true })) return false;
    const box = node.getBoundingClientRect();
    const x = box.left + box.width / 2, y = box.top + box.height / 2;
    return x > 0 && x < innerWidth && y > 0 && y < innerHeight && node.contains(document.elementFromPoint(x, y));
  };
  const look = () => {
    const now = performance.now();
    if (marks.transcript === null && shown()) marks.transcript = now;
    if (marks.composer === null && reachable(field())) marks.composer = now;
    if (marks.focus === null && field() && document.activeElement === field()) marks.focus = now;
    const send = document.querySelector('[data-testid="composer-send"]');
    if (marks.typed !== null && marks.send === null && send && !send.disabled && field()?.value) marks.send = now;
    const ready = performance.getEntriesByName('boite:ready')[0];
    if (marks.ready === null && ready) marks.ready = ready.startTime;
    const paint = performance.getEntriesByName('first-contentful-paint')[0];
    if (marks.fcp === null && paint) marks.fcp = paint.startTime;
  };
  new MutationObserver(look).observe(document, { childList: true, subtree: true, attributes: true, characterData: true });
  setInterval(look, 50);
})()`;

/** Whether this device holds an encrypted page of `threadId` and a startup list (`lib/thread-snapshots.ts`). */
const holds = (threadId: string) => `new Promise(resolve => {
  const request = indexedDB.open('boite-thread-snapshots-v1');
  request.onerror = () => resolve(false);
  request.onsuccess = () => {
    const db = request.result;
    if (!db.objectStoreNames.contains('meta')) { db.close(); resolve(false); return; }
    const keys = db.transaction('meta').objectStore('meta').getAllKeys();
    keys.onerror = () => { db.close(); resolve(false); };
    keys.onsuccess = () => {
      db.close();
      const names = keys.result.map(([, key]) => key);
      resolve(names.some(key => key.startsWith('transcript:') && key.endsWith(':${threadId}')) && names.some(key => key.startsWith('startup-list:')));
    };
  };
})`;

const VIEWPORTS = { desktop: { width: 1280, height: 900, mobile: false }, phone: { width: 390, height: 844, mobile: true } } as const;
type Device = keyof typeof VIEWPORTS;

async function browser(profile: string, device: Device): Promise<BrowserPage> {
  const { width, height, mobile } = VIEWPORTS[device];
  const page = await BrowserPage.launch({ url: 'about:blank', userDataDir: profile, windowSize: { width, height } });
  await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 3 : 1, mobile });
  if (mobile) await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
  return page;
}

const sleep = (ms: number) => Bun.sleep(ms);

/**
 * Sends the key once the field can take it, as the user would: straight in on desktop, after a tap on a phone. A phone
 * that opens on its list (`placeStartupList`, when the saved list is drawn before the machine answers) gets a tap on
 * the conversation's row first.
 */
async function typeWhenReady(page: BrowserPage, device: Device, longId: string, deadline: number): Promise<void> {
  const row = `[data-testid="mobile-thread-${longId}"]`;
  // One tap on the row, as a person would: a second one mid-slide lands on whatever comes in under it.
  let rowTapped = false;
  // One tap on the field too, and another only if the first went nowhere: the composer can still move when the
  // machine's page lands, and a tap aimed at it then reaches the button now under that point.
  let fieldTapped = 0;
  while (Date.now() < deadline) {
    const state = await page.evaluate<{ typed: boolean; focused: boolean; box: { x: number; y: number } | null; row: { x: number; y: number } | null }>(`(() => {
      const centre = (node) => {
        const box = node?.checkVisibility() ? node.getBoundingClientRect() : null;
        if (!box || box.width === 0) return null;
        const point = { x: box.left + box.width / 2, y: box.top + box.height / 2 };
        return node.contains(document.elementFromPoint(point.x, point.y)) ? point : null;
      };
      const field = document.querySelector('[data-testid="composer-input"]');
      return { typed: window.__restore?.typed != null, focused: !!field && document.activeElement === field, box: centre(field), row: centre(document.querySelector(${JSON.stringify(row)})) };
    })()`).catch(() => ({ typed: false, focused: false, box: null, row: null }));
    if (state.typed) return;
    const tap = async (point: { x: number; y: number }) => {
      await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
      await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    };
    if (device === 'phone' && !state.focused && state.box && Date.now() - fieldTapped > RETAP_MS) {
      fieldTapped = Date.now();
      await tap(state.box);
    } else if (device === 'phone' && !state.box && state.row && !rowTapped) {
      rowTapped = true;
      await page.evaluate('window.__restore.list ??= performance.now()');
      await tap(state.row);
    } else if (state.focused) {
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: KEY, code: `Key${KEY.toUpperCase()}`, text: KEY, unmodifiedText: KEY });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: KEY, code: `Key${KEY.toUpperCase()}` });
      if (await page.evaluate<boolean>('window.__restore?.typed != null').catch(() => false)) return;
    }
    await sleep(5);
  }
}

async function once(target: string, firstUrl: () => Promise<string>, longId: string, device: Device): Promise<Run> {
  const profile = mkdtempSync(join(tmpdir(), 'boite-bench-restore-'));
  try {
    // The visit before: the long conversation opened, then kept on this device.
    let page = await browser(profile, device);
    try {
      await page.navigate(await firstUrl());
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"', 60_000);
      if (device === 'phone') {
        const row = `[data-testid="mobile-thread-${longId}"]`;
        await page.waitFor(`document.querySelector('${row}') || document.querySelector('[data-testid="mobile-back"]')`, 30_000);
        if (await page.evaluate<boolean>('!!document.querySelector(\'[data-testid="mobile-back"]\')')) {
          await page.click('[data-testid="mobile-back"]');
          await page.waitFor(`document.querySelector('${row}')`, 30_000);
        }
        await sleep(600);
        await page.click(row);
      } else {
        const row = `[data-testid="thread-row"][data-thread-id="${longId}"]`;
        await page.waitFor(`document.querySelector('${row}')`, 30_000);
        await page.click(row);
      }
      await page.waitFor('document.querySelector(\'[data-testid="timeline"] [data-mid^="msg_fixture"]\')', 60_000);
      await page.waitFor(holds(longId), 30_000);
      // The startup list is written when the page is idle: let the open land in it.
      await sleep(2_500);
    } finally {
      await page.close();
    }

    // The launch measured.
    page = await browser(profile, device);
    try {
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: PROBE });
      if (PROFILE_OUT !== '') {
        // A page of the same origin first, so the profiler is on before the measured navigation begins.
        await page.navigate(`${target}health`);
        await page.send('Profiler.enable', {});
        await page.send('Profiler.setSamplingInterval', { interval: 200 });
        await page.send('Profiler.start', {});
      }
      await page.send('Page.navigate', { url: target });
      const deadline = Date.now() + 60_000;
      await typeWhenReady(page, device, longId, deadline);
      await page.waitFor('window.__restore.transcript !== null && window.__restore.send !== null && window.__restore.ready !== null', Math.max(1, deadline - Date.now()));
      // Long enough for a late page or reconnect to replace the field.
      await sleep(1_000);
      const marks = await page.evaluate<Marks>('window.__restore');
      if (PROFILE_OUT !== '') writeFileSync(PROFILE_OUT, JSON.stringify(((await page.send('Profiler.stop', {})) as { profile: unknown }).profile));
      const kept = await page.evaluate<boolean>(`document.querySelector('[data-testid="composer-input"]')?.value === ${JSON.stringify(KEY)}`);
      // The machine keeps the conversation's draft: the next run starts from an empty field again.
      await page.evaluate(`(field => { field.value = ''; field.dispatchEvent(new Event('input', { bubbles: true })); })(document.querySelector('[data-testid="composer-input"]'))`);
      await sleep(1_500);
      return { ...marks, kept };
    } finally {
      await page.close();
    }
  } finally {
    await removeDirectory(profile);
  }
}

function median(values: (number | null)[]): number | null {
  const present = values.filter((value): value is number => value !== null).sort((a, b) => a - b);
  if (present.length === 0) return null;
  const middle = Math.floor(present.length / 2);
  return present.length % 2 === 1 ? present[middle]! : (present[middle - 1]! + present[middle]!) / 2;
}

const PHASES: [keyof Marks, string][] = [
  ['fcp', 'first contentful paint'],
  ['socket', 'socket open'],
  ['hello', 'first frame from the machine'],
  ['list', 'phone on its list: row tapped'],
  ['transcript', 'transcript drawn'],
  ['composer', 'composer drawn'],
  ['focus', 'composer focused (phone: tapped)'],
  ['typed', 'typed key in the composer'],
  ['ready', 'store ready (`boite:ready`)'],
  ['send', 'Send live with the key typed'],
];

async function main(): Promise<void> {
  ensureProductionUi();
  const directory = mkdtempSync(join(tmpdir(), 'boite-bench-restore-project-'));
  const seeded = await startCoreWithLongThread({}, directory);
  const { core } = seeded;
  const wires: Wire[] = [];
  const results: { device: Device; link: string; runs: Run[] }[] = [];
  try {
    console.log(`fixture: ${seeded.messages} messages, ${(seeded.bytes / 1048576).toFixed(1)} MB of parts`);
    for (const link of ['loopback', 'slow'] as const) {
      if (LINK !== '' && LINK !== link) continue;
      // One address per link for the whole series: what the first visit stored is where the launch goes.
      const wire = link === 'slow' ? startWire(core.port, RTT_MS / 2) : null;
      if (wire) {
        wires.push(wire);
        // The relay's address is another origin to the core: allowed the way an owner allows a page served elsewhere.
        const owner = await connect(core.url, core.token, { client: { name: 'bench', version: '0' } });
        try { await owner.call('settings.set', { browserOrigins: [wire.url] }); } finally { owner.close(); }
      }
      const base = wire?.url ?? core.url;
      for (const device of ['desktop', 'phone'] as const) {
        if (ONLY !== '' && ONLY !== device) continue;
        const firstUrl = async () => {
          const url = new URL(device === 'phone' ? await mintPairing(core) : pairingUrlOf(core));
          const at = new URL(base);
          url.host = at.host;
          return url.toString();
        };
        const runs: Run[] = [];
        for (let index = 0; index < RUNS; index += 1) {
          const run = await once(`${base}/`, firstUrl, seeded.long, device);
          runs.push(run);
          const ms = (value: number | null) => value === null ? 'never' : `${Math.round(value)}`;
          console.log(`${device} ${link} run ${index + 1}: ${PHASES.map(([key]) => `${key} ${ms(run[key])}`).join(', ')}${run.kept ? '' : ', TYPED KEY LOST'}`);
        }
        results.push({ device, link, runs });
      }
    }
  } catch (error) {
    console.error(`core output:\n${core.output().slice(-4000)}`);
    throw error;
  } finally {
    for (const wire of wires) wire.stop();
    await core.stop();
    await removeDirectory(directory);
  }

  const label = (link: string) => link === 'slow' ? `+${RTT_MS} ms RTT` : 'loopback';
  // Shared machines skew every phase: the load says how far.
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} runs each, medians in ms from navigation start, ${seeded.messages}-message conversation restored, load ${loadavg().map((value) => value.toFixed(1)).join(' ')} on ${availableParallelism()} threads`);
  console.log(`| phase | ${results.map((result) => `${result.device}, ${label(result.link)}`).join(' | ')} |`);
  console.log(`| --- | ${results.map(() => '---:').join(' | ')} |`);
  for (const [key, name] of PHASES) {
    console.log(`| ${name} | ${results.map((result) => {
      const value = median(result.runs.map((run) => run[key]));
      return value === null ? 'never' : String(Math.round(value));
    }).join(' | ')} |`);
  }
  console.log(`| typed key kept | ${results.map((result) => `${result.runs.filter((run) => run.kept).length}/${result.runs.length}`).join(' | ')} |`);
  if (JSON_OUT !== '') writeFileSync(JSON_OUT, `${JSON.stringify({ date: new Date().toISOString(), runs: RUNS, rttMs: RTT_MS, results }, null, 2)}\n`);
}

await main();
