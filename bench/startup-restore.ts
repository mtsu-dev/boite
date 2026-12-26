/**
 * How long a launch takes to give back the conversation that was open last
 * time: from the start of the page's navigation to the transcript drawn, to the
 * composer taking a typed key, and to Send being live. `startup.ts` times a
 * first launch on an empty data directory; this is the launch people do every
 * day, on a device that already holds its copy of the conversation.
 *
 *   bun run build:ui
 *   bun run bench/startup-restore.ts [--runs 5] [--rtt 150] [--only desktop|phone] [--link loopback|slow] [--cpu 4] [--json out.json]
 *     [--profile launch.cpuprofile] [--agent echo|acp] [--against <interface>] [--folder <data folder>] [--shots <dir>]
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
 * phone's WebView, as `ui-latency.ts --cpu 4`); the desktop runs at full speed.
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
 *
 * `--against` names the built interface of another checkout (`tests/e2e/.artifacts/prod-ui` there): each run is then
 * done on it, then on this one, both on this checkout's core.
 *
 * `--folder` takes a copy of that data folder for each core instead, and restores the first conversation of its list: a
 * folder with thousands of conversations is a launch of its own.
 *
 * `--shots` first does each launch once more, not counted, and pictures it one frame after another, each named after its
 * milliseconds; a launch that never restores its conversation is pictured as it stands then.
 */
import { cpSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { mintPairing, pairingUrlOf, removeDirectory, startCore, type RunningCore } from '../tests/e2e/lib/core.ts';
import { startCoreWithLongThread } from '../tests/e2e/lib/long-thread.ts';
import { ensureProductionUi } from '../tests/e2e/lib/prod-ui.ts';
import { holds, KEY, keptOnDisk, PROBE, type Marks } from './lib/restore-probe.ts';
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
const SHOTS = flag('shots', '');
const CPU = Number(flag('cpu', '4'));
const AGAINST = flag('against', '');
const FOLDER = flag('folder', '');
const AGENT = flag('agent', 'echo');
if (AGENT !== 'echo' && AGENT !== 'acp') throw new Error(`--agent: expected echo or acp, got ${AGENT}`);
/** The model the ACP conversation runs, whose effort scale the composer draws. */
const ACP_MODEL = 'fake-smart';
const RETAP_MS = 1_000;

/** `taps`: the taps on the phone's field before it took the focus, 0 on desktop. */
interface Run extends Marks { kept: boolean; taps: number; /** The first input event in any field, kept or not. */ typedAny: number | null }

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

/** Pictures of `page` from now on, named after their milliseconds, until told to stop. */
function film(page: BrowserPage, name: string): () => Promise<void> {
  const start = performance.now();
  let going = true;
  const done = (async () => {
    while (going) await page.screenshot(join(SHOTS, `${name}-${String(Math.round(performance.now() - start)).padStart(5, '0')}.png`)).catch(() => sleep(20));
  })();
  return () => { going = false; return done; };
}

async function once(target: string, firstUrl: () => Promise<string>, long: string | null, device: Device, beforeLaunch: () => Promise<void>, filmed?: string): Promise<Run> {
  const profile = mkdtempSync(join(tmpdir(), 'boite-bench-restore-'));
  let longId: string;
  try {
    // The visit before: the long conversation opened, then kept on this device.
    let page = await browser(profile, device);
    try {
      await page.navigate(await firstUrl());
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"', 60_000);
      if (device === 'phone') {
        const row = long === null ? '[data-testid^="mobile-thread-thr_"]' : `[data-testid="mobile-thread-${long}"]`;
        await page.waitFor(`document.querySelector('${row}') || document.querySelector('[data-testid="mobile-back"]')`, 30_000);
        if (await page.evaluate<boolean>('!!document.querySelector(\'[data-testid="mobile-back"]\')')) {
          await page.click('[data-testid="mobile-back"]');
          await page.waitFor(`document.querySelector('${row}')`, 30_000);
        }
        await sleep(600);
        await page.click(row);
      } else {
        const row = long === null ? '[data-testid="thread-row"]' : `[data-testid="thread-row"][data-thread-id="${long}"]`;
        await page.waitFor(`document.querySelector('${row}')`, 30_000);
        await page.click(row);
      }
      if (long === null) await sleep(1_000);
      longId = long ?? await page.evaluate<string>(`document.querySelector('[data-testid="composer"]').dataset.composerThread`);
      await page.waitFor('document.querySelector(\'[data-testid="timeline"] [data-mid]\')', 60_000);
      await page.waitFor(holds(longId), 30_000);
      // The scale the agent names for this model alone, read before the copy is kept.
      if (AGENT === 'acp') await page.waitFor('!!document.querySelector(\'[data-testid="composer-effort"]\')?.checkVisibility()', 30_000);
      // The startup list is written when the page is idle: the launch waits for a kept copy that opens this conversation
      // (with the effort scale of its model for ACP), or it could start from one written before the open.
      await page.waitFor(`performance.getEntriesByName('boite:startup-list').some(entry => entry.detail?.open === '${longId}'${AGENT === 'acp' ? ` && entry.detail?.scaled.includes('${ACP_MODEL}')` : ''})`, 30_000);
      for (const by = Date.now() + 30_000; !keptOnDisk(profile); await sleep(100)) if (Date.now() > by) throw new Error('the browser never wrote the key of this device to its disk');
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
      const cut = filmed === undefined ? undefined : film(page, filmed);
      const deadline = Date.now() + 60_000;
      const taps = await typeWhenReady(page, device, longId, deadline);
      // A launch that never takes the key is a result, not a crash: its phases stay null and read "never".
      await page.waitFor('window.__restore.transcript !== null && window.__restore.send !== null && window.__restore.ready !== null', Math.max(1, deadline - Date.now()))
        .catch(async () => {
          // What the person was left with says more than "never".
          console.log(`left with: ${JSON.stringify(await page.evaluate<string>('document.body.innerText.replace(/\\s+/g, " ").slice(0, 600)'))}`);
          console.log(`marks: ${JSON.stringify(await page.evaluate<unknown>('({ marks: window.__restore, url: location.href, keys: Object.keys(localStorage) })'))}`);
          if (SHOTS !== '') await page.screenshot(join(SHOTS, `${device}-${Date.now()}.png`));
        });
      // Long enough for a late page or reconnect to replace the field, and for the list to be written again.
      await sleep(3_000);
      await cut?.();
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

const PHASES: [Exclude<keyof Marks, 'jump' | 'missed' | 'chip' | 'typedOn' | 'held' | 'heldLate'>, string][] = [
  ['fcp', 'first contentful paint'],
  ['socket', 'socket open'],
  ['hello', 'first frame from the machine'],
  ['rows', 'list drawn'],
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

/** A core that holds the long conversation and serves one of the interfaces compared, with an address per link. */
interface Tree { tree: string; core: RunningCore; /** The conversation restored; null for the first one listed. */ long: string | null; messages: number; bases: Record<'loopback' | 'slow', string>; wire: Wire; beforeLaunch(): Promise<void> }

/** A core on a copy of `--folder`. */
async function startCoreOnCopy(env: Record<string, string>): Promise<RunningCore> {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-bench-restore-folder-'));
  // Not what the core of before left to say where it was: its address, its lock and its host's socket.
  cpSync(FOLDER, dataDir, { recursive: true, filter: (path) => !/(core\.json|\.lock|\.sock)$/.test(path) });
  return startCore({ dataDir, env });
}

async function plant(tree: string, env: Record<string, string>, directory: string): Promise<Tree> {
  const { core, long, messages, bytes } = FOLDER !== '' ? { core: await startCoreOnCopy(env), long: null, messages: 0, bytes: 0 } : await startCoreWithLongThread({ env }, directory, undefined,
    AGENT === 'acp' ? { providerId: 'bench-acp', model: ACP_MODEL, effort: 'high', prepare: dataDir => describeAcp(dataDir, 0) } : undefined);
  console.log(`fixture: ${messages} messages, ${(bytes / 1048576).toFixed(1)} MB of parts`);
  // One address per link for the whole series: what the first visit stored is where the launch goes.
  const wire = startWire(core.port, RTT_MS / 2);
  const asOwner = async (act: (owner: Awaited<ReturnType<typeof connect>>) => Promise<unknown>) => {
    const owner = await connect(core.url, core.token, { client: { name: 'bench', version: '0' } });
    try { await act(owner); } finally { owner.close(); }
  };
  // The relay's address is another origin to the core: allowed the way an owner allows a page served elsewhere.
  await asOwner(owner => owner.call('settings.set', { browserOrigins: [wire.url] }));
  let launches = 0;
  return {
    tree, core, long, messages, wire, bases: { loopback: core.url, slow: wire.url },
    async beforeLaunch() {
      if (AGENT !== 'acp') return;
      // Changed and back: the machine forgets the lists it read, as after a restart, and the agent is the same one.
      await asOwner(async owner => {
        describeAcp(core.dataDir, ++launches);
        await owner.call('providers.reload', {});
        describeAcp(core.dataDir, 0);
        await owner.call('providers.reload', {});
      });
    },
  };
}

async function main(): Promise<void> {
  ensureProductionUi();
  const directory = mkdtempSync(join(tmpdir(), 'boite-bench-restore-project-'));
  const trees: Tree[] = [];
  const results: { device: Device; link: string; tree: string; runs: Run[] }[] = [];
  try {
    if (AGAINST !== '') trees.push(await plant('before', { BOITE_UI_DIR: resolve(AGAINST) }, directory));
    trees.push(await plant('after', {}, directory));
    for (const link of ['loopback', 'slow'] as const) {
      if (LINK !== '' && LINK !== link) continue;
      for (const device of ['desktop', 'phone'] as const) {
        if (ONLY !== '' && ONLY !== device) continue;
        const rows = trees.map(({ tree }) => ({ device, link, tree, runs: [] as Run[] }));
        results.push(...rows);
        for (let index = SHOTS === '' ? 0 : -1; index < RUNS; index += 1) {
          for (const [at, { tree, core, long, bases, beforeLaunch }] of trees.entries()) {
            const firstUrl = async () => {
              const url = new URL(device === 'phone' ? await mintPairing(core) : pairingUrlOf(core));
              url.host = new URL(bases[link]).host;
              return url.toString();
            };
            const run = await once(`${bases[link]}/`, firstUrl, long, device, beforeLaunch, index < 0 ? `${device}-${link}-${tree}` : undefined);
            if (index < 0) continue;
            rows[at]!.runs.push(run);
            const ms = (value: number | null) => value === null ? 'never' : `${Math.round(value)}`;
            console.log(`${device} ${link} ${tree} run ${index + 1}: ${PHASES.map(([key]) => `${key} ${ms(run[key])}`).join(', ')}${device === 'phone' ? `, taps ${run.taps}` : ''}, held ${Math.round(run.held)} then ${Math.round(run.heldLate)}, jump ${run.jump}, chip ${run.chip === null ? 'never' : run.chip ? 'drawn' : 'missing'}${run.missed === null ? '' : `, missed on ${run.missed}`}${run.kept ? '' : `, TYPED KEY LOST (input at ${ms(run.typedAny)})`}`);
          }
        }
      }
    }
  } catch (error) {
    for (const { tree, core } of trees) console.error(`${tree}, core output:\n${core.output().slice(-4000)}`);
    throw error;
  } finally {
    for (const { wire, core } of trees) { wire.stop(); await core.stop(); }
    await removeDirectory(directory);
  }

  const label = (link: string) => link === 'slow' ? `+${RTT_MS} ms RTT` : 'loopback';
  // Shared machines skew every phase: the load says how far.
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} runs each, medians (worst) in ms from navigation start, ${FOLDER === '' ? `${trees[0]!.messages}-message conversation` : `first conversation of ${FOLDER}`} restored on ${AGENT === 'acp' ? 'a cold ACP agent' : 'Echo'}, phone CPU slowed ${CPU}x${PROFILE_OUT === '' ? '' : ', PROFILED: not comparable'}, load ${loadavg().map((value) => value.toFixed(1)).join(' ')} on ${availableParallelism()} threads`);
  console.log(`| phase | ${results.map((result) => `${result.device}, ${label(result.link)}${AGAINST === '' ? '' : `, ${result.tree}`}`).join(' | ')} |`);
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
  for (const [key, name] of [['held', 'longest the page was held'], ['heldLate', 'longest it was held once Send was live'], ['jump', 'field moved after it was drawn, px']] as const) {
    console.log(`| ${name} | ${results.map((result) => {
      const values = result.runs.map((run) => Math.round(run[key]));
      return `${median(values)} (${Math.max(...values)})`;
    }).join(' | ')} |`);
  }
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
