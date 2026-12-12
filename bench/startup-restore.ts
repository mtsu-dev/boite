/**
 * How long a launch takes to give back the conversation that was open last
 * time: from the start of the page's navigation to the transcript drawn, to the
 * composer taking a typed key, and to Send being live. `startup.ts` times a
 * first launch on an empty data directory; this is the launch people do every
 * day, on a device that already holds its copy of the conversation.
 *
 *   bun run build:ui
 *   bun run bench/startup-restore.ts [--runs 5] [--rtt 150] [--only desktop|phone] [--link loopback|slow] [--cpu 4] [--json out.json]
 *     [--profile launch.cpuprofile] [--agent echo|acp]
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
 *   is tapped once it is drawn and the slide that brings it in has ended, then
 *   the key sent.
 * The phone's CPU is slowed `--cpu` times (4 by default, about a mid-range
 * phone's WebView, as `mobile-navigation.ts`); the desktop runs at full speed.
 * Each on loopback and through a relay that holds each direction for half of
 * `--rtt`, as for a phone on 4G or a desktop opening another machine. The
 * entry page and the socket cross it; the service worker serves the cached
 * assets. The relay does not delay the TCP handshake, which a real link adds
 * to the socket: the slow link's times are a floor.
 *
 * "desktop" is a desktop browser on the core's address: the desktop app loads
 * its UI from the app itself, with no service worker and no entry page to
 * fetch, and the browser process start is not counted (`startup.ts` measures
 * the shell). Times come from the page's clock (`performance.now()`, zero at
 * navigation start); "drawn" is the start of the first animation frame
 * that shows it. Each cell is the median, the worst run in brackets.
 * `--profile` writes the CPU profile of the last measured launch, for Chrome
 * DevTools; build the UI with `bunx vite build --sourcemap` in `packages/ui`
 * to read it in source names. Its launches open the worker's own file first,
 * so the profiler runs in the page's process, and so start with the service
 * worker running: read their profile, not their times.
 *
 * `--agent acp` puts the long conversation on an ACP agent that names a model's scale only once a session is on it,
 * as OpenCode does (`packages/core/test/fixtures/acp-agent.ts`, on its `fake-smart` model at `high`): its general list
 * gives that model no scale, and a second read for the model alone does. Before each measured launch its descriptor
 * changes and comes back, so the machine forgets every list it read, as after a restart, and the agent stays the
 * same one: the device's plain models cache still matches it. The first visit waits for the effort chip, so the
 * device's copy and cache hold the scale.
 */
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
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
const CPU = Number(flag('cpu', '4'));
const AGENT = flag('agent', 'echo');
if (AGENT !== 'echo' && AGENT !== 'acp') throw new Error(`--agent: expected echo or acp, got ${AGENT}`);
const KEY = 'h';
/** The model the ACP conversation runs, whose effort scale the composer draws. */
const ACP_MODEL = 'fake-smart';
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
  /** Pixels, not a time: the farthest the field moved up or down after it was first reachable. */
  jump: number;
  /** Phone only: what the first tap aimed at the drawn field reached instead of it, by its test id. */
  missed: string | null;
  /** Whether the effort chip was on screen in the frame the field first was reachable; null when it never was. */
  chip: boolean | null;
  /** The conversation whose field the first input event left holding the key alone; null when it held more or none. */
  typedOn: string | null;
}
/** `taps`: the taps on the phone's field before it took the focus, 0 on desktop. */
interface Run extends Marks { kept: boolean; taps: number; /** The first input event in any field, kept or not. */ typedAny: number | null }

/** Installed before the page's own scripts on every document of the measured launch. */
const PROBE = `(() => {
  const marks = window.__restore = { list: null, fcp: null, socket: null, hello: null, transcript: null, composer: null, focus: null, typed: null, send: null, ready: null, jump: 0, missed: null, chip: null, typedOn: null };
  const Native = WebSocket;
  window.WebSocket = class extends Native {
    constructor(...args) {
      super(...args);
      this.addEventListener('open', () => { marks.socket ??= performance.now(); });
      this.addEventListener('message', () => { marks.hello ??= performance.now(); });
    }
  };
  const field = () => document.querySelector('[data-testid="composer-input"]');
  const threadOf = (node) => node?.closest('[data-testid="composer"]')?.dataset.composerThread ?? null;
  document.addEventListener('input', (event) => {
    if (event.target !== field() || marks.typed !== null) return;
    marks.typed = performance.now();
    // A prefilled draft or another conversation's field would not count the key as taken where it had to be. The field
    // may take it before the transcript is drawn: what counts is the conversation it belongs to.
    marks.typedOn = event.target.value === ${JSON.stringify(KEY)} ? threadOf(event.target) : null;
  }, true);
  document.addEventListener('focusin', (event) => { if (event.target === field()) marks.focus ??= performance.now(); }, true);
  document.addEventListener('pointerdown', (event) => {
    if (marks.composer === null || marks.focus !== null || event.target === field()) return;
    marks.missed ??= event.target.closest?.('[data-testid]')?.dataset.testid ?? event.target.nodeName;
  }, true);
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
  // Read in each animation frame, where the layout is due anyway, so the probe forces none of its own. A state counts
  // from the start of the first frame that shows it, a paint's few milliseconds before that frame is on screen: a
  // message posted from the frame to time its end waited behind the page's own tasks, 30 ms late on a desktop.
  let drawnAt = null;
  const frame = () => {
    const now = performance.now();
    if (marks.transcript === null && shown()) marks.transcript = now;
    if (marks.composer === null && reachable(field())) {
      marks.composer = now;
      marks.chip = !!document.querySelector('[data-testid="composer-effort"]')?.checkVisibility();
    }
    if (marks.focus === null && field() && document.activeElement === field()) marks.focus = now;
    const send = document.querySelector('[data-testid="composer-send"]');
    if (marks.typed !== null && marks.send === null && send && !send.disabled && field()?.value) marks.send = now;
    const ready = performance.getEntriesByName('boite:ready')[0];
    if (marks.ready === null && ready) marks.ready = ready.startTime;
    const paint = performance.getEntriesByName('first-contentful-paint')[0];
    if (marks.fcp === null && paint) marks.fcp = paint.startTime;
    // A field that moves once drawn takes a tap aimed at it somewhere else: the row under it changing height, say.
    if (marks.composer !== null) {
      const top = field()?.getBoundingClientRect().top;
      if (top !== undefined) { drawnAt ??= top; marks.jump = Math.max(marks.jump, Math.round(Math.abs(top - drawnAt))); }
    }
    // On to the end of the run, the second after the key included: a late page can still move the field.
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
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
async function typeWhenReady(page: BrowserPage, device: Device, longId: string, deadline: number): Promise<number> {
  const row = `[data-testid="mobile-thread-${longId}"]`;
  // One tap on the row, as a person would: a second one mid-slide lands on whatever comes in under it.
  let rowTapped = false;
  // One tap on the field too, and another only if the first went nowhere: the composer can still move when the
  // machine's page lands, and a tap aimed at it then reaches the button now under that point.
  let fieldTapped = 0;
  let taps = 0;
  while (Date.now() < deadline) {
    const state = await page.evaluate<{ typed: boolean; focused: boolean; box: { x: number; y: number } | null; row: { x: number; y: number } | null }>(`(() => {
      const centre = (node) => {
        const box = node?.checkVisibility() ? node.getBoundingClientRect() : null;
        if (!box || box.width === 0) return null;
        const point = { x: box.left + box.width / 2, y: box.top + box.height / 2 };
        return node.contains(document.elementFromPoint(point.x, point.y)) ? point : null;
      };
      // A node still sliding in: a point read now is somewhere else by the time the tap lands, so it counts once still.
      // A fade moves nothing: the app's 220 ms fade-in leaves its list where a tap finds it.
      const moves = (a) => a.effect.getKeyframes().some(frame => 'transform' in frame || 'translate' in frame || 'left' in frame || 'top' in frame);
      const still = (node) => node && !document.getAnimations().some(a => a.playState === 'running' && Number.isFinite(a.effect?.getComputedTiming().endTime) && a.effect.target instanceof Element && a.effect.target.contains(node) && moves(a)) ? centre(node) : null;
      const field = document.querySelector('[data-testid="composer-input"]');
      return { typed: window.__restore?.typed != null, focused: !!field && document.activeElement === field, box: still(field), row: still(document.querySelector(${JSON.stringify(row)})) };
    })()`).catch(() => ({ typed: false, focused: false, box: null, row: null }));
    if (state.typed) return taps;
    const tap = async (point: { x: number; y: number }) => {
      await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
      await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    };
    if (device === 'phone' && !state.focused && state.box && Date.now() - fieldTapped > RETAP_MS) {
      fieldTapped = Date.now();
      taps += 1;
      await tap(state.box);
    } else if (device === 'phone' && !state.box && state.row && !rowTapped) {
      rowTapped = true;
      await page.evaluate('window.__restore.list ??= performance.now()');
      await tap(state.row);
    } else if (state.focused) {
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: KEY, code: `Key${KEY.toUpperCase()}`, text: KEY, unmodifiedText: KEY });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: KEY, code: `Key${KEY.toUpperCase()}` });
      if (await page.evaluate<boolean>('window.__restore?.typed != null').catch(() => false)) return taps;
    }
    await sleep(5);
  }
  return taps;
}

async function once(target: string, firstUrl: () => Promise<string>, longId: string, device: Device, beforeLaunch: () => Promise<void>): Promise<Run> {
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
      // The scale the agent names for this model alone, read before the copy is kept.
      if (AGENT === 'acp') await page.waitFor('!!document.querySelector(\'[data-testid="composer-effort"]\')?.checkVisibility()', 30_000);
      // The startup list is written when the page is idle: the launch waits for a kept copy that opens this conversation
      // (with the effort scale of its model for ACP), or it could start from one written before the open.
      await page.waitFor(`performance.getEntriesByName('boite:startup-list').some(entry => entry.detail?.open === '${longId}'${AGENT === 'acp' ? ` && entry.detail?.scaled.includes('${ACP_MODEL}')` : ''})`, 30_000);
    } finally {
      await page.close();
    }

    await beforeLaunch();
    // The launch measured.
    page = await browser(profile, device);
    try {
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: PROBE });
      if (device === 'phone' && CPU > 1) await page.send('Emulation.setCPUThrottlingRate', { rate: CPU });
      if (PROFILE_OUT !== '') {
        // A page of the same origin first, so the profiler is on before the measured navigation begins: the worker's
        // file, which the worker lets through without keeping it as the app's page.
        await page.navigate(`${target}sw.js`);
        await page.send('Profiler.enable', {});
        await page.send('Profiler.setSamplingInterval', { interval: 200 });
        await page.send('Profiler.start', {});
      }
      await page.send('Page.navigate', { url: target });
      const deadline = Date.now() + 60_000;
      const taps = await typeWhenReady(page, device, longId, deadline);
      // A launch that never takes the key is a result, not a crash: its phases stay null and read "never".
      await page.waitFor('window.__restore.transcript !== null && window.__restore.send !== null && window.__restore.ready !== null', Math.max(1, deadline - Date.now()))
        .catch(() => undefined);
      // Long enough for a late page or reconnect to replace the field.
      await sleep(1_000);
      const marks = await page.evaluate<Marks>('window.__restore');
      if (PROFILE_OUT !== '') writeFileSync(PROFILE_OUT, JSON.stringify(((await page.send('Profiler.stop', {})) as { profile: unknown }).profile));
      // A key typed into some field counts only in the conversation the launch had to restore: its first input event left
      // that conversation's empty field holding the key, and at the end the same conversation's field still holds it
      // alone. A run whose transcript never came failed to restore, whatever its field holds.
      const end = await page.evaluate<{ value: string | null; thread: string | null }>(`(field => ({ value: field?.value ?? null,
        thread: field?.closest('[data-testid="composer"]')?.dataset.composerThread ?? null }))(document.querySelector('[data-testid="composer-input"]'))`);
      const kept = marks.transcript !== null && marks.typedOn === longId && end.value === KEY && end.thread === longId;
      // The machine keeps the conversation's draft: the next run starts from an empty field again.
      await page.evaluate(`(field => { if (!field) return; field.value = ''; field.dispatchEvent(new Event('input', { bubbles: true })); })(document.querySelector('[data-testid="composer-input"]'))`);
      await sleep(1_500);
      // The typed phase counts a key that stayed in the restored conversation; the raw input time stays for diagnosis.
      return { ...marks, typed: kept ? marks.typed : null, typedAny: marks.typed, kept, taps };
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

const PHASES: [Exclude<keyof Marks, 'jump' | 'missed' | 'chip' | 'typedOn'>, string][] = [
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

/** The ACP agent of `--agent acp`; `run` changes its descriptor, so the machine forgets the lists it read. */
function describeAcp(dataDir: string, run: number): void {
  const profile = { detect: {}, executable: [{ kind: 'path', value: 'bun' }], isolation: {},
    launch: { args: [resolve('packages/core/test/fixtures/acp-agent.ts')] }, env: { BENCH_RUN: String(run) } };
  mkdirSync(join(dataDir, 'providers'), { recursive: true });
  writeFileSync(join(dataDir, 'providers', 'bench-acp.json'), JSON.stringify({
    id: 'bench-acp', schemaVersion: 1, name: 'Bench ACP', shortName: 'ACP', protocol: 'acp',
    roots: ['{isolationDir}'], profiles: { windows: profile, linux: profile, macos: profile },
    auth: { kind: 'none' }, models: [{ id: 'default', name: 'Agent default', default: true }],
    capabilities: { approvals: true, hooks: false, checkpoint: false, images: true, planMode: false, resume: true },
  }));
}

async function main(): Promise<void> {
  ensureProductionUi();
  const directory = mkdtempSync(join(tmpdir(), 'boite-bench-restore-project-'));
  const seeded = await startCoreWithLongThread({}, directory, undefined,
    AGENT === 'acp' ? { providerId: 'bench-acp', model: ACP_MODEL, effort: 'high', prepare: dataDir => describeAcp(dataDir, 0) } : undefined);
  const { core } = seeded;
  let launches = 0;
  const beforeLaunch = async () => {
    if (AGENT !== 'acp') return;
    const owner = await connect(core.url, core.token, { client: { name: 'bench', version: '0' } });
    try {
      // Changed and back: the machine forgets the lists it read, as after a restart, and the agent is the same one.
      describeAcp(core.dataDir, ++launches);
      await owner.call('providers.reload', {});
      describeAcp(core.dataDir, 0);
      await owner.call('providers.reload', {});
    } finally { owner.close(); }
  };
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
          const run = await once(`${base}/`, firstUrl, seeded.long, device, beforeLaunch);
          runs.push(run);
          const ms = (value: number | null) => value === null ? 'never' : `${Math.round(value)}`;
          console.log(`${device} ${link} run ${index + 1}: ${PHASES.map(([key]) => `${key} ${ms(run[key])}`).join(', ')}${device === 'phone' ? `, taps ${run.taps}` : ''}, jump ${run.jump}, chip ${run.chip === null ? 'never' : run.chip ? 'drawn' : 'missing'}${run.missed === null ? '' : `, missed on ${run.missed}`}${run.kept ? '' : `, TYPED KEY LOST (input at ${ms(run.typedAny)})`}`);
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
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} runs each, medians (worst) in ms from navigation start, ${seeded.messages}-message conversation restored on ${AGENT === 'acp' ? 'a cold ACP agent' : 'Echo'}, phone CPU slowed ${CPU}x${PROFILE_OUT === '' ? '' : ', PROFILED: not comparable'}, load ${loadavg().map((value) => value.toFixed(1)).join(' ')} on ${availableParallelism()} threads`);
  console.log(`| phase | ${results.map((result) => `${result.device}, ${label(result.link)}`).join(' | ')} |`);
  console.log(`| --- | ${results.map(() => '---:').join(' | ')} |`);
  for (const [key, name] of PHASES) {
    console.log(`| ${name} | ${results.map((result) => {
      const values = result.runs.map((run) => run[key]);
      const value = median(values);
      if (value === null) return 'never';
      const missing = values.filter((one) => one === null).length;
      const worst = Math.max(...values.filter((one): one is number => one !== null));
      return `${Math.round(value)} (${Math.round(worst)})${missing > 0 ? `, never in ${missing}` : ''}`;
    }).join(' | ')} |`);
  }
  console.log(`| field moved after it was drawn, px | ${results.map((result) => {
    const values = result.runs.map((run) => run.jump);
    return `${median(values)} (${Math.max(...values)})`;
  }).join(' | ')} |`);
  console.log(`| first tap on the field took it | ${results.map((result) => {
    if (result.device !== 'phone') return '-';
    const missed = [...new Set(result.runs.flatMap((run) => run.missed === null ? [] : [run.missed]))];
    // Taken means one tap and the field's focus seen, not only no other control reached.
    return `${result.runs.filter((run) => run.taps === 1 && run.missed === null && run.focus !== null).length}/${result.runs.length}${missed.length > 0 ? `, others reached ${missed.join(', ')}` : ''}`;
  }).join(' | ')} |`);
  console.log(`| effort chip drawn with the field | ${results.map((result) => `${result.runs.filter((run) => run.chip === true).length}/${result.runs.length}`).join(' | ')} |`);
  console.log(`| typed key kept | ${results.map((result) => `${result.runs.filter((run) => run.kept).length}/${result.runs.length}`).join(' | ')} |`);
  if (JSON_OUT !== '') writeFileSync(JSON_OUT, `${JSON.stringify({ date: new Date().toISOString(), agent: AGENT, runs: RUNS, rttMs: RTT_MS, results }, null, 2)}\n`);
}

await main();
