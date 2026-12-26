/**
 * What a person sees of a cut, and how long after it everything is whole again.
 *
 *   bun run stage:core && bun run build:ui
 *   bun run bench/cuts.ts [--runs 5] [--only <case>[,<case>]] [--device desktop|phone] [--windows 2] [--press] [--against <interface>] [--shots <dir>] [--say] [--json out.json]
 *
 * One page stands on the long conversation of `tests/e2e/lib/long-thread.ts`, scrolled up to an older message, with
 * words typed in the composer and the conversation's panel open on a desktop. Its core is real, behind a relay that can
 * drop every link, refuse new ones, or go silent the way a sleeping phone or a lost VPN does. Then, for each case:
 *
 * - `blink`: every link dropped, new ones taken at once;
 * - `short`: 600 ms with no way to the core;
 * - `long`: 5 s with none, and a message sent meanwhile;
 * - `twice`: a blink, and another as soon as the page is connected again;
 * - `crash`: the core killed, and another started at once on the same port and folder;
 * - `update`: the core asked to stop, and another started, an agent at work all along;
 * - `back`: the page hidden for 12 s, its link dead without a word, then shown again; meanwhile the conversation got a
 *   message from elsewhere.
 *
 * A cut comes at least 11 s after the page last connected, `twice` excepted: a link that drops sooner is one that flaps,
 * and the page waits longer on it. Milliseconds count from the moment the way is open again (connected, Send live, news
 * drawn), or from the cut (noticed). The core is at another loopback address, which the page holds for a remote
 * machine: one on 127.0.0.1 is only probed when the page comes back. The phone's processor is slowed 4 times.
 * `--against` names the built interface of another checkout (`tests/e2e/.artifacts/prod-ui` there): each run is then
 * done on it, then on this one, both on this checkout's core. `--windows 2` opens the same conversation in a second
 * window of the same browser, cut and joined again at the same moments. `changes` counts the changes of the page's own
 * elements from the cut to one second after the return: a cut nobody has to know about makes none. `moved` is the
 * farthest the message being read moved, in pixels.
 *
 * `--press` measures something else: each of six buttons (`done`, `restore`, `open`, `new`, `setting`, `dictation`, or
 * those `--only` names) pressed 100 ms into a cut of 600 ms, whether an error was shown, and how long after the press
 * what it asked for was there. The browser has a silent stand-in for a microphone, and both devices are the owner's.
 * With `--say`, what the page then sent its core, each with its time after the press.
 */
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { createServer, connect as tcpConnect, type Server, type Socket } from 'node:net';
import { availableParallelism, loadavg, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { killProcessTreeAsync } from '../tests/e2e/lib/cleanup.ts';
import { mintPairing, pairingUrlOf, removeDirectory, startCore, type RunningCore } from '../tests/e2e/lib/core.ts';
import { startCoreWithLongThread } from '../tests/e2e/lib/long-thread.ts';
import { ensureProductionUi } from '../tests/e2e/lib/prod-ui.ts';
import { WATCH, type Cut } from './lib/cut-probe.ts';
import { LISTEN, presses } from './lib/cut-presses.ts';

function flag(name: string, fallback: string): string {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? fallback : (process.argv[at + 1] ?? fallback);
}

const RUNS = Number(flag('runs', '5'));
const ONLY = flag('only', '').split(',').filter(Boolean);
const DEVICE = flag('device', '');
const SHOTS = flag('shots', '');
const JSON_OUT = flag('json', '');
const SAY = process.argv.includes('--say');
const PRESS = process.argv.includes('--press');
const AGAINST = flag('against', '');
const WINDOWS = Number(flag('windows', '1'));
/** What each run is done on, in turn: the interface its core serves. */
const TREES: { tree: string; env: Record<string, string> }[] = [
  ...(AGAINST === '' ? [] : [{ tree: 'before', env: { BOITE_UI_DIR: resolve(AGAINST) } }]), { tree: 'after', env: {} },
];
const VIEWPORTS = { desktop: { width: 1440, height: 900, mobile: false }, phone: { width: 390, height: 844, mobile: true } } as const;
type Device = keyof typeof VIEWPORTS;
const HOST = '127.0.0.2';
const id = (name: string) => `[data-testid="${name}"]`;

/** Between the page and its core: what a network does to a link. */
interface Way {
  url: string;
  to(port: number): void;
  /** Every link goes at once; with `shut`, new ones are refused until `open()`. */
  drop(shut?: boolean): void;
  /** The links there are carry nothing any more and say nothing of it; new ones pass. */
  deaden(): void;
  open(): void;
  close(): Promise<void>;
}

async function way(port: number): Promise<Way> {
  let target = port, shut = false;
  const pairs = new Set<{ client: Socket; core: Socket; dead: boolean }>();
  const server: Server = createServer((client) => {
    client.on('error', () => undefined);
    if (shut) { client.destroy(); return; }
    const pair = { client, core: tcpConnect(target, '127.0.0.1'), dead: false };
    pairs.add(pair);
    pair.core.on('error', () => undefined);
    client.on('close', () => { pair.core.destroy(); pairs.delete(pair); });
    pair.core.on('close', () => { if (!pair.dead) client.destroy(); });
    client.on('data', (bytes) => { if (!pair.dead) pair.core.write(bytes); });
    pair.core.on('data', (bytes) => { if (!pair.dead) client.write(bytes); });
  });
  await new Promise<void>((resolve) => server.listen(0, HOST, resolve));
  const drop = (stay = false): void => {
    shut = stay;
    for (const pair of pairs) { pair.client.destroy(); pair.core.destroy(); }
  };
  return {
    url: `http://${HOST}:${(server.address() as { port: number }).port}`,
    to: (next) => { target = next; },
    drop,
    deaden: () => { for (const pair of pairs) { pair.dead = true; pair.core.destroy(); } },
    open: () => { shut = false; },
    close: () => { drop(); return new Promise((resolve) => server.close(() => resolve())); },
  };
}

interface Run {
  /** From the cut to the first change the page showed of it, and what it said. */
  lost: number | null;
  ready: number | null; live: number | null; seen: number | null;
  changes: number; moved: number; longest: number;
  /** Whether the words typed before and during the cut are in the field, or the message sent meanwhile is in the conversation once. */
  kept: boolean; copies: number | null; said: string[];
}

interface Case {
  name: string;
  /** Opens the cut and closes it; resolves with the page's clock at the moment the way was open again. */
  cut(world: World): Promise<void>;
  /** Send is pressed this long after the cut. */
  send?: number;
  /** An agent works all along, for this long. */
  work?: number;
  /** Written from elsewhere while the page is away. */
  elsewhere?: boolean;
}

class World {
  constructor(public core: RunningCore, public way: Way, public page: BrowserPage, public thread: string, public device: Device, public tree: string, readonly env: Record<string, string>) {}
  opened = 0;
  /** When the page was last seen connected again. */
  steady = Date.now();
  now(): Promise<number> { return this.page.evaluate<number>('performance.now()'); }
  async open(): Promise<void> { this.opened = await this.now(); this.way.open(); }
  async again(crash: boolean): Promise<void> {
    const { port, dataDir, pid } = this.core;
    if (crash) await killProcessTreeAsync(pid); else await this.core.stop({ keepDataDir: true });
    await this.core.exited;
    this.core = await startCore({ port, dataDir, env: this.env });
    this.opened = await this.now();
  }
  client() { return connect(this.core.url, this.core.token, { client: { name: 'bench', version: '0' } }); }
}

const CASES: Case[] = [
  { name: 'blink', cut: async (world) => { world.way.drop(); world.opened = await world.now(); } },
  { name: 'short', cut: async (world) => { world.way.drop(true); await Bun.sleep(600); await world.open(); } },
  { name: 'long', send: 1_500, cut: async (world) => { world.way.drop(true); await Bun.sleep(5_000); await world.open(); } },
  {
    name: 'twice', cut: async (world) => {
      world.way.drop();
      await world.page.waitFor('window.__cut.ready !== null', 40_000);
      world.way.drop();
      world.opened = await world.now();
      await world.page.waitFor('window.__cut.ready === null', 5_000);
    },
  },
  { name: 'crash', cut: (world) => world.again(true) },
  { name: 'update', work: 12_000, cut: (world) => world.again(false) },
  {
    name: 'back', elsewhere: true, cut: async (world) => {
      const show = (state: string) => world.page.evaluate(`(() => {
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => '${state}' });
        Object.defineProperty(document, 'hidden', { configurable: true, get: () => ${state === 'hidden'} });
        document.dispatchEvent(new Event('visibilitychange'));
      })()`);
      await show('hidden');
      world.way.deaden();
      await Bun.sleep(12_000);
      world.opened = await world.now();
      await show('visible');
    },
  },
];

async function once(world: World, one: Case, run: number): Promise<Run> {
  const { page, thread, device, tree } = world;
  const words = `words of ${one.name} ${run}`, news = `news of ${one.name} ${run}`;
  if (one.work !== undefined) {
    const client = await world.client();
    try { await client.call('turns.start', { threadId: thread, prompt: `/slow ${one.work}` }); } finally { client.close(); }
    await Bun.sleep(1_500);
  }
  await page.type(id('composer-input'), words);
  if (one.send === undefined && !one.elsewhere) await page.evaluate(`document.querySelector('${id('timeline')}').scrollTop -= 900`);
  await Bun.sleep(Math.max(1_500, 11_000 - (Date.now() - world.steady)));
  const shot = async (when: string) => { if (SHOTS !== '' && run === 1) await page.screenshot(join(SHOTS, `${device}-${one.name}-${tree}-${when}.png`)); };
  await shot('0-before');
  await page.evaluate(WATCH);
  if (one.elsewhere) await page.evaluate(`window.__cut.wanted = ${JSON.stringify(news)}`);
  const cutting = one.cut(world);
  const during = (async () => {
    if (one.send !== undefined) { await Bun.sleep(one.send); await page.click(id('composer-send')); }
    else if (one.elsewhere !== true) await page.evaluate(`(() => { const el = document.querySelector('${id('composer-input')}'); el.value += ' and more'; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    if (one.elsewhere) {
      await Bun.sleep(2_000);
      const client = await world.client();
      try { await client.call('turns.start', { threadId: thread, prompt: `/say ${news}` }); } finally { client.close(); }
    }
    if (one.elsewhere !== true) { await Bun.sleep(Math.max(0, 250 - (one.send ?? 0))); await shot('1-during'); }
    if (one.send !== undefined) { await Bun.sleep(1_500); await shot('2-later'); }
  })();
  await Promise.all([cutting, during]);
  const whole = one.elsewhere ? 'window.__cut.seen !== null' : one.send === undefined ? 'window.__cut.live !== null' : 'window.__cut.ready !== null';
  await page.waitFor(whole, 40_000).catch(() => undefined);
  world.steady = Date.now();
  await Bun.sleep(1_000);
  await shot('3-after');
  const cut = await page.evaluate<Cut & { from: number }>('(() => { window.__cut.stop(); return window.__cut; })()');
  const value = await page.evaluate<string>(`document.querySelector('${id('composer-input')}')?.value ?? ''`);
  let copies: number | null = null;
  if (one.send !== undefined) {
    await Bun.sleep(1_500);
    const client = await world.client();
    try {
      const read = await client.call('threads.get', { threadId: thread, limit: 40 });
      copies = read.messages.filter((message) => (message as { role: string }).role === 'user' && JSON.stringify(message).includes(words)).length;
    } finally { client.close(); }
  }
  const since = (at: number | null) => at === null ? null : Math.round(at - world.opened);
  const result: Run = {
    lost: cut.lost === null ? null : Math.round(cut.lost - cut.from), ready: since(cut.ready), live: since(cut.live), seen: since(cut.seen),
    changes: cut.changes, moved: cut.moved, longest: cut.longest, copies, said: cut.said,
    kept: one.send === undefined ? value === (one.elsewhere ? words : `${words} and more`) : copies === 1 && value === '',
  };
  // Back to an empty field at the end of the conversation for the next run.
  await page.evaluate(`(() => { const el = document.querySelector('${id('composer-input')}'); if (!el) return; el.value = ''; el.dispatchEvent(new Event('input', { bubbles: true })); const box = document.querySelector('${id('timeline')}'); box.scrollTop = box.scrollHeight; })()`);
  await Bun.sleep(one.work === undefined ? 1_500 : one.work);
  return result;
}

const median = (values: (number | null)[]): string => {
  const known = values.filter((value): value is number => value !== null).sort((a, b) => a - b);
  if (known.length === 0) return '-';
  const missing = values.length - known.length;
  return `${known[Math.floor(known.length / 2)]} (${known.at(-1)})${missing > 0 ? `, never in ${missing}` : ''}`;
};

/** The page standing on the long conversation of a core of its own, as the person who is about to lose the link has it. */
async function stand(device: Device, { tree, env }: (typeof TREES)[number], directory: string): Promise<World> {
  const { core, long } = await startCoreWithLongThread({ env }, directory);
  const link = await way(core.port);
  const owner = await connect(core.url, core.token, { client: { name: 'bench', version: '0' } });
  try { await owner.call('settings.set', { browserOrigins: [link.url] }); } finally { owner.close(); }
  const { width, height, mobile } = VIEWPORTS[device];
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width, height }, args: ['--disable-popup-blocking', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE 127.0.0.2'] });
  const world = new World(core, link, page, long, device, tree, env);
  try {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
    // The conversations marked done are listed too, to be taken back from there.
    if (PRESS) await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `try { localStorage.setItem('boite.done.v1', '1'); } catch {} ${LISTEN}` });
    const first = new URL(mobile && !PRESS ? await mintPairing(core) : pairingUrlOf(core));
    first.host = new URL(link.url).host;
    await page.navigate(first.toString());
    const row = mobile ? id(`mobile-thread-${long}`) : `${id('thread-row')}[data-thread-id="${long}"]`;
    if (mobile) {
      await page.waitFor(`document.querySelector('${row}') || document.querySelector('${id('mobile-back')}')`, 30_000);
      if (await page.evaluate<boolean>(`!!document.querySelector('${id('mobile-back')}')`)) await page.click(id('mobile-back'));
    }
    await page.waitFor(`document.querySelector('${row}')`, 30_000);
    await Bun.sleep(600);
    await page.click(row);
    await page.waitFor(`document.querySelector('${id('timeline')} [data-mid^="msg_fixture"]')`, 60_000);
    for (let more = 1; more < WINDOWS; more += 1) if (!await page.evaluate<boolean>(`window.open(location.href, '_blank', 'popup') !== null`)) throw new Error('the browser refused another window');
    await Bun.sleep(3_000);
    if (mobile) await page.send('Emulation.setCPUThrottlingRate', { rate: 4 });
    return world;
  } catch (error) {
    await leave(world);
    throw error;
  }
}

async function leave(world: World): Promise<void> {
  await world.page.close();
  await world.way.close();
  await world.core.stop();
}

async function main(): Promise<void> {
  ensureProductionUi();
  if (SHOTS !== '') mkdirSync(SHOTS, { recursive: true });
  const directory = mkdtempSync(join(tmpdir(), 'boite-bench-cuts-'));
  const table: { device: Device; tree: string; name: string; runs: Run[] }[] = [];
  const worlds: World[] = [];
  const pressed: string[] = [];
  try {
    for (const device of ['desktop', 'phone'] as const) {
      if (DEVICE !== '' && DEVICE !== device) continue;
      for (const tree of TREES) worlds.push(await stand(device, tree, directory));
      if (PRESS) pressed.push(...await presses(worlds, RUNS, ONLY, SHOTS, SAY));
      for (const one of PRESS ? [] : CASES) {
        if (ONLY.length > 0 && !ONLY.includes(one.name)) continue;
        const rows = worlds.map(({ tree }) => ({ device, tree, name: one.name, runs: [] as Run[] }));
        table.push(...rows);
        for (let run = 1; run <= RUNS; run += 1) {
          for (const [index, world] of worlds.entries()) {
            const result = await once(world, one, run);
            rows[index]!.runs.push(result);
            const { said, ...numbers } = result;
            console.log(`${device} ${one.name} ${world.tree} ${run}: ${JSON.stringify(numbers)}`);
            // The message being read gone, with nothing sent: what took it away.
            if (SAY && (run === 1 || result.moved === 9999 && one.send === undefined)) for (const line of said) console.log(`    ${line}`);
          }
        }
      }
      for (const world of worlds.splice(0)) await leave(world);
    }
  } catch (error) {
    for (const world of worlds) console.error(`${world.tree}, core output:\n${world.core.output().slice(-4000)}`);
    throw error;
  } finally {
    for (const world of worlds) await leave(world);
    await removeDirectory(directory);
  }
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${RUNS} runs each, medians (worst) in ms, load ${loadavg().map((value) => value.toFixed(1)).join(' ')} on ${availableParallelism()} threads`);
  if (PRESS) {
    console.log('| pressed | error shown | came | after the press | what the error said |\n| --- | ---: | ---: | ---: | --- |');
    for (const line of pressed) console.log(line);
    return;
  }
  console.log('| cut | noticed after | connected | Send live | news drawn | changes | moved, px | longest task | words kept |');
  console.log('| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |');
  for (const { device, tree, name, runs } of table) {
    console.log(`| ${device}, ${name}${AGAINST === '' ? '' : `, ${tree}`} | ${(['lost', 'ready', 'live', 'seen', 'changes', 'moved', 'longest'] as const).map((key) => median(runs.map((run) => run[key]))).join(' | ')} | ${runs.filter((run) => run.kept).length}/${runs.length} |`);
  }
  if (JSON_OUT !== '') writeFileSync(JSON_OUT, JSON.stringify(table, null, 2));
}

await main();
