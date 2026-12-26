/**
 * What the page shows from Enter to the end of an answer, frame by frame, and from Stop to its picture.
 *
 *   BOITE_CORE_PROFILE=quick bun run stage:core && bun run build:ui
 *   bun bench/send.ts <boite>[,<ui folder>] [<boite>[,<ui folder>]] [--runs 5] [--cases new,next,queued,stop]
 *     [--sizes 1440x900,390x844] [--cpu 1] [--rtt 0] [--files 3000] [--shots <folder>] [--json out.json]
 *     [--profile <folder>]
 *
 * The test agent of the core answers, one word each 100 ms. The page is the built one, in a Chrome with no window.
 *
 * new     the first message of a conversation
 * next    the next message, right after an answer
 * queued  a message sent while the agent answers another one
 * stop    an answer that is stopped after half a second
 * away    a long message sent from another device, whose answer begins at once
 *
 * mine    the person's own words are on screen
 * moved   how far they went after that, in pixels, until the agent's first word
 * went    the same, place by place: when, and how far from the top
 * line    the first line under them that says what happens, and what it says until the first word
 * word    the first word of the agent
 * done    from the agent's last word to a line that says so. After a stop: from the click
 * said    after a stop: the line says that it is being stopped, or that it is
 * after   the last word that came after the click on Stop
 * held    the longest time without a frame
 * left    how far the end of the conversation is out of view, in pixels, 3 seconds after a message of another device: the worst of four
 *
 * `--profile` keeps what the page's thread did in the first round, one file each case for the developer tools of Chrome.
 */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { connect } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { pairingUrlOf, removeDirectory, startCore } from '../tests/e2e/lib/core.ts';
import { newMobileThread } from '../tests/e2e/lib/mobile.ts';
import { median } from './lib/report.ts';
import { startWire } from './lib/wire.ts';

const { values: options, positionals: cores } = parseArgs({
  allowPositionals: true,
  options: {
    runs: { type: 'string', default: '5' }, cases: { type: 'string', default: 'new,next,queued,stop' },
    sizes: { type: 'string', default: '1440x900,390x844' }, cpu: { type: 'string', default: '1' }, rtt: { type: 'string', default: '0' },
    files: { type: 'string', default: '3000' }, shots: { type: 'string' }, json: { type: 'string' }, profile: { type: 'string' },
  },
});
assert(cores.length === 1 || cores.length === 2, 'give the path of one core or of two');
const PAUSE = 100;
const SHOTS = [30, 150, 400];
/** A person needs this from the last key to the button. A click before that waits for the keys (`send-after-keys.ts`). */
const REACH = 400;

interface Frame { at: number; mine: number | null; line: string; phase: string; words: number; queued: boolean; stop: boolean; ended: boolean }
interface Seen { frames: Frame[]; held: number }
type Watch = { arm(name: string, kind: string, selector: string): void; read(): Seen | null };
declare global { interface Window { __watch: Watch } }

/** Runs in the page, before its own scripts. It notes each frame that shows something else than the one before. */
function install(): void {
  let seen: Seen | null = null;
  const channel = new MessageChannel();
  const drawn: (() => void)[] = [];
  channel.port1.onmessage = () => drawn.shift()?.();
  const next = (): Promise<void> => new Promise((done) => requestAnimationFrame(() => { drawn.push(done); channel.port2.postMessage(0); }));
  const visible = (row: Element): boolean => row.checkVisibility({ contentVisibilityAuto: true, opacityProperty: true, visibilityProperty: true });

  function look(name: string, start: number): Frame {
    const rows = [...document.querySelectorAll('[data-testid=timeline] [data-mid]')];
    const own = rows.findLast((row) => row.textContent?.includes('/slow') && row.textContent.includes(`answer-${name} `));
    const answer = rows.findLast((row) => row.textContent?.includes(`answer-${name}`) && !row.textContent.includes('/slow'));
    const line = [...document.querySelectorAll<HTMLElement>('[data-testid=turn-summary]')].at(-1);
    const says = (id: string): string => line?.querySelector(`[data-testid=${id}]`)?.textContent?.trim() ?? '';
    return {
      at: performance.now() - start,
      mine: own && visible(own) ? Math.round(own.getBoundingClientRect().top) : null,
      line: line && visible(line) ? says('turn-elapsed') : '',
      phase: says('turn-progress'),
      words: answer?.textContent?.match(/w\d+/g)?.length ?? 0,
      queued: document.querySelector('[data-testid=composer-queued]')?.textContent?.includes(`answer-${name} `) ?? false,
      stop: !!document.querySelector('[data-testid=composer-stop]'),
      ended: line !== undefined && line.dataset.status !== 'running',
    };
  }

  async function follow(name: string, start: number): Promise<void> {
    const mine: Seen = { frames: [], held: 0 };
    seen = mine;
    let before = '', last = start;
    while (seen === mine && performance.now() - start < 30_000) {
      await next();
      const now = performance.now();
      mine.held = Math.max(mine.held, now - last);
      last = now;
      const frame = look(name, start);
      const shown = JSON.stringify({ ...frame, at: 0 });
      if (shown !== before) mine.frames.push(frame);
      before = shown;
    }
  }

  window.__watch = {
    arm(name, kind, selector) {
      const heard = (event: Event): void => {
        if (!(event.target instanceof Element) || !event.target.closest(selector) || (event instanceof KeyboardEvent && event.key !== 'Enter')) return;
        document.removeEventListener(kind, heard, true);
        void follow(name, event.timeStamp);
      };
      document.addEventListener(kind, heard, true);
    },
    read: () => seen,
  };
}

type Times = Record<string, number | string>;
type Client = Awaited<ReturnType<typeof connect>>;
const LONG = Array.from({ length: 300 }, (_, line) => `Paragraph ${line + 1}: a few words so that it holds a line, and ends.`).join('\n\n');
const INPUT = '[data-testid=composer-input]', SEND = '[data-testid=composer-send]', STOP = '[data-testid=composer-stop]';

class Stage {
  asked = 0;
  constructor(readonly page: BrowserPage, readonly phone: boolean, readonly shots: string | null, readonly profiles: string | null, readonly elsewhere: Client) {}

  /** Writes a message and sends it as a person does: Enter at a desk, the button on a phone. */
  async send(words: number, pause = PAUSE): Promise<string> {
    this.asked += 1;
    const name = `${this.asked}`;
    const answer = [`answer-${name}`, ...Array.from({ length: words }, (_, at) => `w${at}`)].join(' ');
    await this.page.type(INPUT, `/slow ${pause}\n${answer}`);
    await this.page.waitFor(`document.querySelector('${SEND}')?.disabled === false`);
    await Bun.sleep(REACH);
    if (this.profiles !== null) await this.page.send('Profiler.start', {});
    await this.page.evaluate(`window.__watch.arm('${name}', '${this.phone ? 'click' : 'keydown'}', '${this.phone ? SEND : INPUT}')`);
    if (this.phone) await this.press(SEND);
    else for (const type of ['keyDown', 'keyUp']) await this.page.send('Input.dispatchKeyEvent', { type, key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13, ...(type === 'keyDown' ? { text: '\r' } : {}) });
    return name;
  }

  async press(selector: string): Promise<void> {
    const at = await this.page.evaluate<{ x: number; y: number }>(`(() => { const box = document.querySelector('${selector}').getBoundingClientRect(); return { x: box.x + box.width / 2, y: box.y + box.height / 2 }; })()`);
    for (const type of ['mousePressed', 'mouseReleased']) await this.page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
  }

  async until(check: string): Promise<Seen> {
    await this.page.waitFor(`(() => { const frame = window.__watch.read()?.frames.at(-1); return frame && (${check}); })()`, 30_000);
    // What moves after the last word is part of the answer too.
    await Bun.sleep(150);
    return this.page.evaluate<Seen>('window.__watch.read()');
  }

  async profile(name: string): Promise<void> {
    if (this.profiles === null) return;
    const { profile } = await this.page.send('Profiler.stop', {}) as { profile: object };
    writeFileSync(join(this.profiles, `${name}.cpuprofile`), JSON.stringify(profile));
  }

  async pictures(name: string): Promise<void> {
    if (this.shots === null) return;
    const from = performance.now();
    for (const at of SHOTS) {
      await Bun.sleep(Math.max(0, at - (performance.now() - from)));
      await this.page.screenshot(join(this.shots, `${name}-${at}.png`));
    }
  }
}

function read(seen: Seen): Times {
  const first = (check: (frame: Frame) => boolean): Frame | undefined => seen.frames.find(check);
  const mine = first((frame) => frame.mine !== null);
  const word = first((frame) => frame.words > 0);
  const still = seen.frames.filter((frame) => frame.mine !== null && frame.at < (word?.at ?? Infinity)), quiet = still.map((frame) => frame.mine as number);
  const said = seen.frames.filter((frame) => frame.at <= (word?.at ?? Infinity) && frame.line !== '');
  const most = Math.max(...seen.frames.map((frame) => frame.words));
  const last = first((frame) => frame.words === most);
  const ended = seen.frames.findLast((frame, at) => frame.ended && !seen.frames[at - 1]?.ended);
  return {
    mine: mine?.at ?? -1, moved: quiet.length === 0 ? 0 : Math.max(...quiet) - Math.min(...quiet), line: said[0]?.at ?? -1,
    word: word?.at ?? -1, done: ended && last ? ended.at - last.at : -1, held: seen.held,
    went: still.filter((frame, at) => frame.mine !== still[at - 1]?.mine).map((frame) => `${Math.round(frame.at)} ${frame.mine}${frame.queued ? ' (waits too)' : ''}`).join('; '),
    says: said.map((frame) => `${Math.round(frame.at)} ${frame.line.replace(/ · 0s$/, '')}${frame.phase === '' ? '' : ` (${frame.phase})`}`).filter((text, at, all) => text.replace(/^\d+ /, '') !== all[at - 1]?.replace(/^\d+ /, '')).join('; '),
  };
}

const CASES: Record<string, (stage: Stage, name: string) => Promise<Times>> = {
  async new(stage, name) { return CASES.next!(stage, name); },
  async next(stage, name) {
    await stage.send(5);
    await stage.pictures(name);
    return read(await stage.until('frame.ended && frame.words === 5'));
  },
  async queued(stage, name) {
    await stage.send(12);
    await stage.page.waitFor('window.__watch.read()?.frames.at(-1)?.words > 2');
    await stage.send(5);
    await stage.pictures(name);
    const seen = await stage.until('frame.ended && frame.words === 5');
    const waits = seen.frames.find((frame) => frame.queued);
    return { ...read(seen), queued: waits?.at ?? -1 };
  },
  async stop(stage, name) {
    const asked = await stage.send(400, 20);
    await stage.page.waitFor('window.__watch.read()?.frames.at(-1)?.words > 10');
    await stage.page.evaluate(`window.__watch.arm('${asked}', 'click', '${STOP}')`);
    await stage.press(STOP);
    await stage.pictures(name);
    const { frames, held } = await stage.until('frame.ended');
    const most = Math.max(...frames.map((frame) => frame.words));
    return {
      said: frames.find((frame) => frame.line.startsWith('Stopping') || frame.ended)?.at ?? -1,
      done: frames.find((frame) => frame.ended)?.at ?? -1, after: (frames[0]?.words ?? 0) === most ? 0 : frames.find((frame) => frame.words === most)?.at ?? -1,
      button: frames.find((frame) => !frame.stop)?.at ?? -1, held,
    };
  },
  async away(stage) {
    const [thread] = (await stage.elsewhere.call('threads.list', {})).toSorted((one, other) => other.updatedAt - one.updatedAt);
    let left = 0;
    for (let turn = 0; turn < 4; turn += 1) {
      await stage.elsewhere.call('turns.start', { threadId: thread!.id, prompt: `/slow 25\n${LONG}` });
      await Bun.sleep(3_000);
      const now = await stage.page.evaluate<{ left: number; whole: number }>(`(() => { const box = document.querySelector('[data-testid=timeline]'); return { left: box.scrollHeight - box.scrollTop - box.clientHeight, whole: box.scrollHeight }; })()`);
      assert(now.whole > 2_000, `the long message is not on the page: ${now.whole} px`);
      left = Math.max(left, now.left);
      await stage.elsewhere.call('turns.stop', { threadId: thread!.id });
      await Bun.sleep(700);
    }
    return { left };
  },
};

/** One core with one page of one size, through all cases. */
async function round(core: string, size: string, isFirst: boolean): Promise<Record<string, Times>> {
  const [program, ui] = core.split(',') as [string, string?];
  const [width, height] = size.split('x').map(Number) as [number, number];
  const phone = width < 700;
  const dir = mkdtempSync(join(tmpdir(), 'boite-bench-send-'));
  const work = join(dir, 'work');
  for (let at = 0; at < Number(options.files); at += 1) {
    const folder = join(work, `src${at % 40}`);
    if (at < 40) mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, `file${at}.txt`), `${at}\n`.repeat(40));
  }
  for (const args of [['init', '--quiet'], ['add', '.'], ['-c', 'user.name=a', '-c', 'user.email=a@b', 'commit', '--quiet', '-m', 'first']]) assert(Bun.spawnSync(['git', ...args], { cwd: work }).success);
  const live = await startCore({ dataDir: join(dir, 'data'), command: [resolve(program), 'core'], env: { BOITE_UI_DIR: resolve(ui ?? 'packages/ui/dist') } });
  const wire = Number(options.rtt) > 0 ? startWire(live.port, Number(options.rtt) / 2) : null;
  const client = await connect(live.url, live.token, { client: { name: 'bench', version: '2.0.0-beta.1' }, timeoutMs: 30_000 });
  let page: BrowserPage | undefined;
  try {
    await client.call('projects.add', { path: work, name: 'Work' });
    // The relay is another origin, which an owner has to allow.
    await client.call('settings.set', { titleModel: { providerId: 'echo', model: 'echo' }, ...(wire ? { browserOrigins: [wire.url] } : {}) });
    page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width, height } });
    if (phone) await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: true });
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${install.toString()})()` });
    await page.navigate(pairingUrlOf({ url: wire?.url ?? live.url, token: live.token }));
    await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"', 60_000);
    if (phone) await newMobileThread(page);
    else await page.click('[data-testid=new-thread]');
    await page.waitFor(`document.querySelector('${INPUT}')`);
    await page.settleAnimations();
    if (Number(options.cpu) > 1) await page.send('Emulation.setCPUThrottlingRate', { rate: Number(options.cpu) });
    const folder = (path: string | undefined): string | null => isFirst && path !== undefined ? resolve(path) : null;
    const stage = new Stage(page, phone, folder(options.shots), folder(options.profile), client);
    for (const made of [stage.shots, stage.profiles]) if (made !== null) mkdirSync(made, { recursive: true });
    if (stage.profiles !== null) await page.send('Profiler.enable', {});
    const result: Record<string, Times> = {};
    for (const name of options.cases.split(',')) {
      // A conversation that was just opened makes its agent ready.
      await Bun.sleep(1_500);
      result[name] = await CASES[name]!(stage, `${name}-${size}`);
      await stage.profile(`${name}-${size}`);
    }
    return result;
  } finally {
    await page?.close();
    client.close();
    wire?.stop();
    await live.stop({ keepDataDir: true });
    await removeDirectory(dir);
  }
}

async function main(): Promise<void> {
  const all: { core: number; size: string; name: string; times: Times }[] = [];
  for (let run = 0; run < Number(options.runs); run += 1) {
    for (const size of options.sizes.split(',')) {
      for (const core of run % 2 === 0 ? cores.keys() : [...cores.keys()].reverse()) {
        const result = await round(cores[core]!, size, run === 0 && core === cores.length - 1);
        for (const [name, times] of Object.entries(result)) {
          all.push({ core, size, name, times });
          console.log(`run ${run + 1} core ${core + 1} ${size} ${name}: ${Object.entries(times).map(([what, ms]) => `${what} ${typeof ms === 'number' ? Math.round(ms) : ms}`).join(', ')}`);
        }
      }
    }
  }
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${options.runs} runs, median [worst], ms; processor ${options.cpu}x slower, ${options.rtt} ms there and back\n`);
  console.log('| case | what |' + cores.map((_, core) => ` core ${core + 1} |`).join(''));
  console.log('| --- | --- |' + cores.map(() => ' ---: |').join(''));
  for (const size of options.sizes.split(',')) for (const name of options.cases.split(',')) {
    const of = (core: number): Times[] => all.filter((one) => one.core === core && one.size === size && one.name === name).map((one) => one.times);
    for (const what of Object.keys(of(0)[0] ?? {}).filter((key) => key !== 'says' && key !== 'went')) {
      const cells = cores.map((_, core) => { const values = of(core).map((times) => times[what] as number); return ` ${Math.round(median(values))} [${Math.round(Math.max(...values))}] |`; });
      console.log(`| ${size} ${name} | ${what} |${cells.join('')}`);
    }
  }
  if (options.json) writeFileSync(options.json, JSON.stringify(all, null, 1));
}

await main();
