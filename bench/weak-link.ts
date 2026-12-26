/**
 * What a person with a phone on a weak network waits for: the built page in a Chrome with no window, 390x844 and a
 * processor four times slower, on a real core across a road that the kernel makes slow (`lib/road.ts`).
 *
 *   BOITE_CORE_PROFILE=quick bun run stage:core && bun run build:ui
 *   bun bench/weak-link.ts <core>[,<ui folder>] [<core>[,<ui folder>]] [--road 150/1/0] [--runs 5] [--cases cold,again]
 *     [--cpu 4] [--away 60,90] [--size 390x844] [--shots <folder>] [--trace] [--json out.json]
 *
 * A core is a program, or `ts` for the sources of the TypeScript one. A road is milliseconds both ways, Mbit/s each way
 * (0 for no limit) and how many packets in a hundred are lost and sent again.
 *
 * cold      a phone that never saw this machine opens its link
 * again     the app is opened again
 * first     a tap on a conversation of twelve messages that the phone never had
 * pictures  the same, with four pictures of a megabyte
 * long      the same, 200 messages and 3000 tools
 * hurry     a tap on a long one by mistake, then the right one: from the second tap
 * send      a message, from the tap to the end of its answer
 * stream    an answer of 120 words, one each 40 ms
 * tunnel    the network goes for 5 s in the middle of an answer: from its return
 * gap       the same where nothing tells the phone, for 4 s and half a second more in each run, up to 6; `longgap` from 41
 *           to 43: what asks again at its own times is found at another of them each time
 * offline   the app is opened without a network, on what this phone read last; `back` is from the network's return, and
 *           `moved` how many pixels the words went up or down for it
 * away      the phone was in a pocket, without a network, while an answer came: from its return
 * photo     a message with a photo of 4 MB
 * swap      the same, after another one that was taken out of the box a second after it was put in
 * torn      the same as `photo`, with a phone that changes its network a second after Send, which nothing says
 * busy      Stop, while a photo of 4 MB goes up
 * rest      a minute with nothing happening, right after a touch, and `Later` two that begin two minutes on; `radio` for
 *           how many seconds of it a phone's radio is up, ten after each frame
 *
 * seen      the first thing that says something; the list for `cold` and `again`, else the words of the conversation
 * whole     the last change on screen
 * trips     what `seen` waited for, one after the other, each at least half a trip long; `--trace` names them
 * up, down  bytes across the road until it was quiet, packet headers included
 */
import assert from 'node:assert/strict';
import { cpSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { Database } from 'bun:sqlite';
import { connect, type CoreClient } from '../packages/core/src/client.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { CORE_SOURCE_COMMAND, removeDirectory, startCore, type RunningCore } from '../tests/e2e/lib/core.ts';
import { fixtureMessage, fixtureTurn, png, prose, seedLongThread } from '../tests/e2e/lib/long-thread.ts';
import { screensSettled, toMobileList } from '../tests/e2e/lib/mobile.ts';
import { median } from './lib/report.ts';
import { ACROSS, Link, type Road } from './lib/road.ts';

const { values: options, positionals: cores } = parseArgs({
  allowPositionals: true,
  options: {
    road: { type: 'string', default: '150/1/0' }, runs: { type: 'string', default: '5' }, cpu: { type: 'string', default: '4' },
    cases: { type: 'string', default: 'cold,again,first,pictures,long,hurry,send,stream,tunnel,photo,busy' }, away: { type: 'string', default: '60' },
    size: { type: 'string', default: '390x844' }, shots: { type: 'string' }, trace: { type: 'boolean', default: false }, json: { type: 'string' },
  },
});
assert(cores.length > 0, 'give the path of a core');
assert(options.cases.split(',').indexOf('cold') < 1, 'cold comes first: the others need a phone that knows the machine');
const [rtt, mbit, late] = options.road.split('/').map(Number) as [number, number, number];
const road: Road = { rtt, mbit, late: late ?? 0 };
const [width, height] = options.size.split('x').map(Number) as [number, number];
/** A wide window keeps its list beside the conversation. */
const isPhone = width < 720;
const PORT = 8123;
const HOME = `http://${ACROSS}:${PORT}`;
/** The road is quiet when it carries less than this in a second. */
const QUIET = 600;
/** What a finger says before it leaves the glass counts too. */
const PRESS = 250;
/** The conversations that are opened once each. */
const PLAIN = ['first', 'right', 'talk'] as const;
const id = (name: string): string => `[data-testid="${name}"]`;

interface Frame { at: number; state: string; rows: number; words: string[]; mine: string; line: string; pictures: number; text: string; bars: string }
interface Wait { what: string; from: number; to: number; size: number }
interface Seen { frames: Frame[]; waits: Wait[]; held: number }
type Watch = { arm(selector: string): void; start(): void; read(): Seen; hide(hidden: boolean): void };
declare global { interface Window { __road: Watch; __photo: File; __right: File } }

/** Runs in the page, before its own scripts. It notes each frame that shows something else, and everything the page waits for. */
function install(): void {
  let start = 0, held = 0, last = 0, before = '';
  let frames: Frame[] = [];
  const waits: Wait[] = [];
  const Native = WebSocket;
  window.WebSocket = class extends Native {
    constructor(url: string | URL, protocols?: string | string[]) {
      super(url, protocols);
      const from = performance.now();
      const asked = new Map<number, Wait>();
      this.addEventListener('open', () => waits.push({ what: 'socket', from, to: performance.now(), size: 0 }));
      this.addEventListener('message', ({ data }) => {
        const text = String(data), found = /"id":(\d+)/.exec(text.slice(0, 120));
        const wait = found && !text.startsWith('{"jsonrpc":"2.0","method"') ? asked.get(Number(found[1])) : undefined;
        if (wait) { wait.to = performance.now(); wait.size += text.length; }
        else waits.push({ what: `(${/"method":"([^"]+)"/.exec(text)?.[1] ?? '?'})`, from: performance.now(), to: performance.now(), size: text.length });
      });
      const send = this.send.bind(this);
      this.send = (data) => {
        const text = String(data), found = /"id":(\d+)/.exec(text.slice(0, 120)) ?? /"id":(\d+)[^"]*$/.exec(text.slice(-40));
        const wait = { what: /"method":"([^"]+)"/.exec(text)?.[1] ?? '?', from: performance.now(), to: Infinity, size: 0 };
        if (found) { asked.set(Number(found[1]), wait); waits.push(wait); }
        send(data);
      };
    }
  };
  const visible = (row: Element): boolean => row.checkVisibility({ contentVisibilityAuto: true, opacityProperty: true, visibilityProperty: true });
  const says = (selector: string): string => { const found = [...document.querySelectorAll(selector)].at(-1); return found && visible(found) ? found.textContent?.trim() ?? '' : ''; };
  function look(): Frame {
    const rows = [...document.querySelectorAll('[data-testid=timeline] [data-mid]')].filter((row) => visible(row));
    const said = (role: string): string => { const row = rows.at(-1); return (row as HTMLElement | undefined)?.dataset.role === role ? row!.textContent ?? '' : ''; };
    const answer = said('assistant');
    return {
      at: performance.now() - start,
      state: document.querySelector<HTMLElement>('[data-testid=status-connection]')?.dataset.state ?? '',
      rows: [...document.querySelectorAll('[data-testid^=mobile-thread-], [data-testid=thread-row]')].filter(visible).length,
      words: rows.filter((row) => (row.textContent?.trim().length ?? 0) > 0).map((row) => (row as HTMLElement).dataset.mid ?? ''),
      mine: rows.findLast((row) => (row as HTMLElement).dataset.role === 'user')?.textContent?.match(/ask-\w+/)?.[0] ?? '',
      line: says('[data-testid=turn-elapsed]') + (document.querySelector('[data-testid=turn-summary]:last-of-type')?.getAttribute('data-status') ?? ''),
      pictures: [...document.querySelectorAll<HTMLImageElement>('[data-testid=timeline] [data-testid=image-part]')].filter((one) => one.complete && one.naturalWidth > 0).length,
      text: answer === '' ? '' : `${answer.match(/ask-\w+/)?.[0] ?? ''} ${answer.match(/w\d+/g)?.length ?? 0}`,
      bars: says('[data-testid=thread-loading]') || says('[data-testid=machine-notice]') || says('#boot-status'),
    };
  }
  function follow(): void {
    const now = performance.now();
    if (frames.length > 0) held = Math.max(held, now - last);
    last = now;
    if (document.body) {
      const frame = look(), shown = JSON.stringify({ ...frame, at: 0 });
      if (shown !== before) frames.push(frame);
      before = shown;
    }
    requestAnimationFrame(follow);
  }
  requestAnimationFrame(follow);
  const reset = (at: number): void => { start = at; frames = []; before = ''; held = 0; };
  window.__road = {
    start: () => reset(performance.now()),
    arm(selector) {
      const heard = (event: Event): void => {
        if (!(event.target instanceof Element) || !event.target.closest(selector)) return;
        document.removeEventListener('click', heard, true);
        reset(event.timeStamp);
      };
      document.addEventListener('click', heard, true);
    },
    read() {
      const files = (performance.getEntriesByType('resource') as PerformanceResourceTiming[]).concat(performance.getEntriesByType('navigation') as PerformanceResourceTiming[])
        .filter((one) => one.transferSize > 0).map((one) => ({ what: new URL(one.name).pathname.replace(/^\/assets\//, '').slice(0, 24), from: one.startTime, to: one.responseEnd, size: one.transferSize }));
      return { frames, held, waits: [...waits, ...files].filter((one) => one.to > start).map((one) => ({ ...one, from: one.from - start, to: one.to - start })) };
    },
    hide(hidden) {
      if (hidden) Object.defineProperty(Document.prototype, 'visibilityState', { configurable: true, get: () => 'hidden' });
      else Object.defineProperty(Document.prototype, 'visibilityState', { configurable: true, get: () => 'visible' });
      Object.defineProperty(Document.prototype, 'hidden', { configurable: true, get: () => hidden });
      document.dispatchEvent(new Event('visibilitychange'));
    },
  };
}

/** What the moment `seen` waited for, last first: each began when the one before it ended. */
function chain({ waits }: Seen, seen: number): Wait[] {
  const found: Wait[] = [];
  for (let cursor = seen; ;) {
    const before = waits.filter((one) => one.to <= cursor && one.to - one.from >= Math.max(5, road.rtt / 2) && one.from >= -PRESS).sort((a, b) => b.to - a.to)[0];
    if (!before) return found.reverse();
    found.push(before);
    cursor = before.from;
  }
}

type Times = Record<string, number | string>;
const NOTES = /^(steps|says|calls|waits)/;
class Stage {
  asked = 0;
  constructor(readonly page: BrowserPage, readonly link: Link, readonly client: CoreClient, readonly threads: Record<string, string>, readonly shots: string | null, readonly isRust: boolean, readonly run: number) {}

  /** A finger that stays a moment, as fingers do. */
  async tap(selector: string): Promise<void> {
    await this.page.waitFor(`document.querySelector('${selector}')`);
    const at = await this.page.evaluate<{ x: number; y: number }>(`(() => { const found = document.querySelector('${selector}'); found.scrollIntoViewIfNeeded?.(); const box = found.getBoundingClientRect(); return { x: box.x + box.width / 2, y: box.y + box.height / 2 }; })()`);
    await this.page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [at] });
    await Bun.sleep(70);
    await this.page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  }

  /** The list, at rest: what the page does on its own is over before a case begins. */
  async list(): Promise<void> {
    if (isPhone) await toMobileList(this.page);
    await this.page.waitFor(screensSettled);
    await this.quiet();
    this.link.reset();
  }

  async quiet(limit = 60_000): Promise<void> {
    const end = performance.now() + limit;
    for (let before = this.link.read(), calm = 0; calm < 4 && performance.now() < end;) {
      await Bun.sleep(250);
      const now = this.link.read();
      calm = now.up + now.down - before.up - before.down < QUIET / 4 ? calm + 1 : 0;
      before = now;
    }
  }

  async until(check: string, limit = 90_000): Promise<Seen> {
    await this.page.waitFor(`(() => { const all = window.__road?.read().frames ?? [], now = all.at(-1); return now && (${check}); })()`, limit);
    await this.quiet();
    return this.page.evaluate<Seen>('window.__road.read()');
  }

  async open(name: string): Promise<void> {
    const row = isPhone ? id(`mobile-thread-${this.threads[name]}`) : `[data-testid=thread-row][data-thread-id="${this.threads[name]}"]`;
    await this.page.waitFor(`document.querySelector('${row}')`);
    await this.page.evaluate(`window.__road.arm('${row}')`);
    await this.tap(row);
  }

  /** What makes the test agent of each core say some words, one after each pause. */
  asks(name: string, count: number, pause: number): string {
    const all = [name, ...Array.from({ length: count }, (_, at) => `w${at}`)];
    return this.isRust ? `/slow ${pause}\n${all.join(' ')}` : all.join(` [sleep:${pause}] `);
  }

  /** Writes a message for the test agent and taps Send. */
  async send(words: number, pause: number): Promise<string> {
    this.asked += 1;
    const name = `ask-${this.asked}x`;
    await this.page.type(id('composer-input'), this.asks(name, words, pause));
    await this.page.waitFor(`document.querySelector('${id('composer-send')}')?.disabled === false`);
    await Bun.sleep(400);
    this.link.reset();
    await this.page.evaluate(`window.__road.arm('${id('composer-send')}')`);
    await this.tap(id('composer-send'));
    return name;
  }

  async photo(seed = 7): Promise<void> {
    await this.page.evaluate(`(async () => {
      const canvas = new OffscreenCanvas(3400, 2550), draw = canvas.getContext('2d'), data = draw.createImageData(3400, 2550);
      let state = ${seed};
      for (let at = 0; at < data.data.length; at += 1) { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; data.data[at] = at % 4 === 3 ? 255 : 90 + (at >> 14) % 80 + (state >>> 26); }
      draw.putImageData(data, 0, 0);
      window.__photo = new File([await canvas.convertToBlob({ type: 'image/jpeg', quality: 0.9 })], 'photo.jpg', { type: 'image/jpeg' });
      return window.__photo.size;
    })()`, 60_000).then((size) => assert(Number(size) > 3e6 && Number(size) < 6e6, `the photo has ${size} bytes`));
  }
  async attach(): Promise<void> {
    await this.page.evaluate(`(() => { const transfer = new DataTransfer(); transfer.items.add(window.__photo); document.querySelector('${id('composer-input')}').dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: transfer })); })()`);
    await this.page.waitFor(`document.querySelector('${id('composer-attachment')}:not([data-loading])')`, 30_000);
  }

  times(seen: Seen, first: Frame | undefined, more: Times = {}): Times {
    const steps = first ? chain(seen, first.at) : [];
    const { up, down } = this.link.read();
    const bars = seen.frames.filter((frame, at, all) => frame.bars !== '' && frame.at < (first?.at ?? Infinity) && frame.bars !== all[at - 1]?.bars).map((frame) => `${Math.round(frame.at)} ${frame.bars.slice(0, 90)}`);
    return {
      seen: first?.at ?? -1, whole: seen.frames.at(-1)?.at ?? -1, ...more, trips: steps.length, up, down, held: seen.held,
      waits: options.trace ? seen.waits.filter((one) => !one.what.startsWith('(')).map((one) => `${one.what} ${Math.round(one.from)}..${Math.round(one.to)} ${one.size}`).join('\n') : '',
      steps: steps.map((one) => `${one.what} ${Math.round(one.from)}..${Math.round(one.to)}`).join(' > '), says: bars.join(' | '),
    };
  }
}

const words = (seen: Seen): Frame | undefined => seen.frames.find((frame) => frame.words.length > 0);
const shows = (name: string, count: number): string => `now.text === '${name} ${count}'`;
const CASES: Record<string, (stage: Stage) => Promise<Times>> = {
  async cold(stage) {
    const { url } = await stage.client.call('pairing.grant', {});
    await stage.quiet();
    stage.link.reset();
    await stage.page.navigate(`${HOME}/${new URL(url).search}`);
    const seen = await stage.until(`now.state === 'ready' && now.rows > 5`);
    await stage.page.waitFor('navigator.serviceWorker.controller !== null', 60_000);
    await stage.quiet();
    return stage.times(seen, seen.frames.find((frame) => frame.rows > 0), { ready: seen.frames.find((frame) => frame.state === 'ready')?.at ?? -1, drawn: await drawn(stage.page) });
  },
  async again(stage) {
    await stage.quiet();
    await stage.page.navigate('about:blank');
    await Bun.sleep(1_000);
    stage.link.reset();
    await stage.page.navigate(`${HOME}/`);
    const seen = await stage.until(`now.state === 'ready' && now.rows > 5`);
    return stage.times(seen, seen.frames.find((frame) => frame.rows > 0), { ready: seen.frames.find((frame) => frame.state === 'ready')?.at ?? -1, drawn: await drawn(stage.page) });
  },
  async first(stage) { return opened(stage, 'first'); },
  async pictures(stage) { return opened(stage, 'pictures', 'now.pictures > 0', (seen) => ({ picture: seen.frames.find((frame) => frame.pictures > 0)?.at ?? -1 })); },
  async long(stage) { return opened(stage, 'long'); },
  async hurry(stage) {
    await stage.list();
    await stage.open('wrong');
    await Bun.sleep(500);
    await stage.page.click(id('mobile-back'));
    await Bun.sleep(500);
    await stage.open('right');
    const seen = await stage.until('now.words.some((one) => one.startsWith("msg_right"))');
    return stage.times(seen, seen.frames.find((frame) => frame.words.some((one) => one.startsWith('msg_right'))));
  },
  async send(stage) {
    await talk(stage);
    const name = await stage.send(5, 100);
    const seen = await stage.until(`${shows(name, 5)} && now.line.endsWith('done')`);
    return stage.times(seen, seen.frames.find((frame) => frame.mine === name), {
      line: seen.frames.find((frame) => frame.mine === name && frame.line !== '')?.at ?? -1, word: seen.frames.find((frame) => frame.text.startsWith(`${name} `) && !frame.text.endsWith(' 0'))?.at ?? -1,
    });
  },
  async stream(stage) {
    await talk(stage);
    const name = await stage.send(120, 40);
    const seen = await stage.until(shows(name, 120));
    const moves = seen.frames.filter((frame, at) => frame.text.startsWith(name) && frame.text !== seen.frames[at - 1]?.text);
    const gaps = moves.slice(1).map((frame, at) => frame.at - moves[at]!.at);
    return stage.times(seen, moves[0], { last: moves.at(-1)?.at ?? -1, pictures: moves.length, gap: Math.max(...gaps) });
  },
  /** Five seconds without a network, which the phone knows. */
  async tunnel(stage) { return cut(stage, 5, true); },
  /** The same, where it only hears nothing any more, and one of more than forty seconds. */
  async gap(stage) { return cut(stage, 4 + (stage.run % 5) / 2, false); },
  async longgap(stage) { return cut(stage, 41 + (stage.run % 5) / 2, false); },
  async offline(stage) {
    await opened(stage, 'first');
    await stage.list();
    // The copy is written once the page is at rest.
    await Bun.sleep(4_000);
    await stage.page.navigate('about:blank');
    stage.link.shape(null);
    await stage.page.navigate(`${HOME}/`);
    await stage.page.waitFor('window.__road.read().frames.at(-1)?.rows > 5', 30_000);
    const list = await stage.page.evaluate<Seen>('window.__road.read()');
    await stage.open('first');
    const seen = await stage.until('now.words.length > 0');
    // The notice comes once the machine did not answer for a while.
    await Bun.sleep(3_000);
    if (stage.shots) await stage.page.screenshot(join(stage.shots, 'copy.png'));
    const top = `document.querySelector('[data-testid=timeline] [data-mid]')?.getBoundingClientRect().top`;
    const before = await stage.page.evaluate<number>(top);
    stage.link.shape(road);
    await stage.page.evaluate('window.__road.start()');
    const back = await stage.until(`now.state === 'ready'`);
    return { ...stage.times(seen, words(seen)), list: list.frames.find((frame) => frame.rows > 0)?.at ?? -1, back: back.frames.find((frame) => frame.state === 'ready')?.at ?? -1, moved: Math.abs(await stage.page.evaluate<number>(top) - before) };
  },
  async away(stage) {
    const result: Times = {};
    for (const seconds of options.away.split(',').map(Number)) {
      await talk(stage);
      await stage.page.evaluate('window.__road.hide(true)');
      await Bun.sleep(1_000);
      stage.link.shape(null);
      // As a phone stops the page that it does not show. Chrome's own freeze leaves it hidden for good.
      await stage.page.send('Debugger.enable', {});
      await stage.page.send('Debugger.pause', {});
      const left = performance.now();
      stage.asked += 1;
      const name = `ask-${stage.asked}x`;
      await stage.client.call('turns.start', { threadId: stage.threads['talk']!, prompt: stage.asks(name, 3, 20) });
      await Bun.sleep(seconds * 1_000 - (performance.now() - left));
      stage.link.shape(road);
      stage.link.reset();
      // Refused where nothing of the page wanted to run meanwhile.
      await stage.page.send('Debugger.resume', {}).catch(() => undefined);
      await stage.page.send('Debugger.disable', {});
      await stage.page.evaluate('(window.__road.start(), window.__road.hide(false))');
      const seen = await stage.until(shows(name, 3));
      for (const [what, value] of Object.entries(stage.times(seen, seen.frames.find((frame) => frame.text === `${name} 3`)))) result[`${what}${seconds}`] = value;
    }
    return result;
  },
  async photo(stage) {
    await talk(stage);
    await stage.photo();
    await stage.attach();
    if (stage.shots) await stage.page.screenshot(join(stage.shots, 'photo-box.png'));
    const name = await stage.send(3, 50);
    if (stage.shots) await Bun.sleep(1_500).then(() => stage.page.screenshot(join(stage.shots!, 'photo-sent.png')));
    return ended(stage, name);
  },
  /** The wrong photo, taken out of the box again after a second, then the right one. */
  async swap(stage) {
    await talk(stage);
    await stage.photo(8);
    await stage.page.evaluate('window.__right = window.__photo, 0');
    await stage.photo();
    await stage.attach();
    await Bun.sleep(1_000);
    await stage.page.click(id('composer-attachment-remove'));
    await stage.page.waitFor(`document.querySelector('${id('composer-attachment')}') === null`);
    await stage.page.evaluate('window.__photo = window.__right, 0');
    await stage.attach();
    return ended(stage, await stage.send(3, 50));
  },
  async torn(stage) {
    await talk(stage);
    await stage.photo();
    await stage.attach();
    const name = await stage.send(3, 50);
    await Bun.sleep(1_000);
    stage.link.move();
    return ended(stage, name);
  },
  async busy(stage) {
    await talk(stage);
    await stage.photo();
    let ended = 0;
    const off = stage.client.on('turn.finished' as never, (() => { ended ||= performance.now(); }) as never);
    const name = await stage.send(600, 100);
    await stage.page.waitFor(`/ [1-9]/.test(window.__road.read().frames.at(-1)?.text ?? '')`);
    await stage.attach();
    await Bun.sleep(1_000);
    // With a photo in the box its button sends, and Stop is over it.
    await stage.page.evaluate(`window.__road.arm('${id('agent-dock-stop')}')`);
    await stage.tap(id('agent-dock-stop'));
    const tapped = performance.now();
    const seen = await stage.until(`now.mine === '${name}' && !now.line.endsWith('running')`, 180_000);
    (off as unknown as (() => void) | undefined)?.();
    await stage.page.click(id('composer-attachment-remove'));
    return stage.times(seen, seen.frames.find((frame) => frame.line.startsWith('Stopping') || !frame.line.endsWith('running')), { heard: ended === 0 ? -1 : ended - tapped });
  },
  async rest(stage) {
    await talk(stage);
    await stage.quiet();
    const watched = async (minutes: number): Promise<Times> => {
      stage.link.reset();
      await stage.page.evaluate('window.__road.start()');
      let [bytes, radio, rests] = [0, 0, 0];
      const began = performance.now();
      for (let at = began; at < began + minutes * 60_000;) {
        await Bun.sleep(250);
        const [now, { up, down }] = [performance.now(), stage.link.read()];
        if (up + down > bytes) [bytes, rests] = [up + down, now + 10_000];
        if (now < rests) radio += (now - at) / 1_000;
        at = now;
      }
      const { waits } = await stage.page.evaluate<Seen>('window.__road.read()');
      return { asked: waits.length, ...stage.link.read(), radio: Math.round(radio), calls: waits.map((one) => one.what).join(' ') };
    };
    await stage.page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: width / 2, y: height / 2 }] });
    await stage.page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    const soon = await watched(1);
    await Bun.sleep(65_000);
    return { ...soon, ...Object.fromEntries(Object.entries(await watched(2)).map(([what, value]) => [`${what}Later`, value])) };
  },
};

const drawn = (page: BrowserPage): Promise<number> => page.evaluate<number>(`performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? -1`);
async function opened(stage: Stage, name: string, more = 'true', also: (seen: Seen) => Times = () => ({})): Promise<Times> {
  await stage.list();
  await stage.open(name);
  const seen = await stage.until(`now.words.some((one) => one.startsWith('msg_${name}')) && ${more}`);
  return stage.times(seen, words(seen), also(seen));
}
/** The road carries nothing for a while in the middle of an answer. Counted from when it does again. */
async function cut(stage: Stage, seconds: number, said: boolean): Promise<Times> {
  await talk(stage);
  const count = seconds * 10 + 50;
  const name = await stage.send(count, 100);
  await stage.page.waitFor(`/ [1-9]/.test(window.__road.read().frames.at(-1)?.text ?? '')`);
  await Bun.sleep(1_000);
  stage.link.shape(null);
  if (said) await stage.page.evaluate(`dispatchEvent(new Event('offline'))`);
  await Bun.sleep(seconds * 1_000);
  if (stage.shots) await stage.page.screenshot(join(stage.shots, `cut-${Math.floor(seconds)}.png`));
  stage.link.shape(road);
  await stage.page.evaluate(`(window.__road.start(), ${said} && dispatchEvent(new Event('online')))`);
  const seen = await stage.until(shows(name, count));
  return stage.times(seen, seen.frames.find((frame) => frame.text !== seen.frames[0]?.text));
}
/** From the tap on Send to the end of the three words that answer it. */
async function ended(stage: Stage, name: string): Promise<Times> {
  const seen = await stage.until(shows(name, 3), 180_000);
  return stage.times(seen, seen.frames.find((frame) => frame.mine === name), { word: seen.frames.find((frame) => frame.text.startsWith(`${name} `))?.at ?? -1 });
}

/** The conversation that messages are sent in, at rest. */
async function talk(stage: Stage): Promise<void> {
  const here = `document.querySelector('[data-testid=timeline] [data-mid^=msg_talk]')`;
  if (!(await stage.page.evaluate<boolean>(`!!${here}`))) {
    await stage.list();
    await stage.open('talk');
    await stage.page.waitFor(here, 60_000);
  }
  await stage.quiet();
  // A conversation that was just opened makes its agent ready.
  await Bun.sleep(1_500);
}

/** A folder of data with the conversations of a person: a TypeScript journal, which each core takes over in its own way. */
async function fixture(dir: string): Promise<{ data: string; threads: Record<string, string> }> {
  const work = join(dir, 'work'), data = join(dir, 'made');
  mkdirSync(work, { recursive: true });
  const core = await startCore({ dataDir: data, command: CORE_SOURCE_COMMAND });
  const client = await connect(core.url, core.token, { client: { name: 'bench', version: '2.0.0-beta.1' }, timeoutMs: 30_000 });
  const threads: Record<string, string> = {};
  const account = (await client.call('accounts.list', {})).find((one) => one.providerId === 'echo')!;
  const add = async (name: string, titles: Record<string, string>): Promise<void> => {
    mkdirSync(join(work, name));
    const project = await client.call('projects.add', { path: join(work, name), name });
    for (const [key, title] of Object.entries(titles)) threads[key] = (await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title })).id;
  };
  for (const [at, name] of ['north', 'south', 'east', 'west', 'home'].entries()) await add(name, Object.fromEntries(Array.from({ length: 12 }, (_, own) => [`other-${at}-${own}`, `Another conversation about ${prose(30)}`])));
  for (const [name, own] of Object.entries({ large: ['long', 'wrong', 'pictures'], small: PLAIN })) await add(name, Object.fromEntries(own.map((one) => [one, `The one called ${one}`])));
  client.close();
  await core.stop({ keepDataDir: true });
  await Bun.sleep(500);
  for (const name of ['long', 'wrong']) seedLongThread(data, threads[name]!, name);
  const db = new Database(join(data, 'journal.db'));
  // A list shows the last three of a project, and first the projects that were used last: those that a case opens.
  db.query(`UPDATE threads SET created_at = created_at - 86400000, updated_at = updated_at - 86400000 WHERE title LIKE 'Another%'`).run();
  const turn = db.prepare('INSERT INTO turns (id, thread_id, status, queued_at, started_at, finished_at, usage, error) VALUES (?, ?, ?, ?, ?, ?, NULL, NULL)');
  const message = db.prepare('INSERT INTO messages (id, thread_id, turn_id, role, parts, state, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)');
  for (const name of [...PLAIN, 'pictures']) for (let index = 0; index < 6; index += 1) {
    const at = Date.now() - (6 - index) * 60_000, own = fixtureTurn(index, name);
    turn.run(own, threads[name]!, 'done', at, at, at + 30_000);
    const asked: unknown[] = [{ type: 'text', text: prose(200) }];
    if (name === 'pictures' && index > 1) asked.push({ type: 'image', mimeType: 'image/png', alt: null, data: png(620, 560) });
    message.run(fixtureMessage(index, 'user', name), threads[name]!, own, 'user', JSON.stringify(asked), 'complete', at);
    message.run(fixtureMessage(index, 'assistant', name), threads[name]!, own, 'assistant', JSON.stringify([{ type: 'text', text: name === 'pictures' ? prose(90) : `${prose(900)}\n\n${prose(700)}` }]), 'complete', at + 1);
  }
  db.close();
  return { data, threads };
}

/** One core with one new phone, through all cases. */
async function round(core: string, made: Awaited<ReturnType<typeof fixture>>, link: Link, dir: string, shots: string | null, run: number): Promise<Record<string, Times>> {
  const [program, ui] = core.split(',') as [string, string?];
  const data = mkdtempSync(join(dir, 'data-'));
  cpSync(made.data, data, { recursive: true });
  const isRust = program !== 'ts';
  const live: RunningCore = await startCore({
    port: PORT, dataDir: data, command: isRust ? [resolve(program), 'core'] : CORE_SOURCE_COMMAND, args: ['--host', '0.0.0.0', ...(isRust ? ['--import', data] : [])],
    env: { BOITE_UI_DIR: resolve(ui ?? 'packages/ui/dist') },
  });
  let page: BrowserPage | undefined, client: CoreClient | undefined;
  try {
    for (const end = Date.now() + 60_000; isRust && !/import: \d+ conversations with/.test(live.output());) { assert(Date.now() < end, live.output()); await Bun.sleep(50); }
    client = await connect(`http://127.0.0.1:${PORT}`, live.token, { client: { name: 'bench', version: '2.0.0-beta.1' }, timeoutMs: 30_000 });
    await client.call('settings.set', { titleModel: { providerId: 'echo', model: 'echo' }, browserOrigins: [HOME] });
    page = await BrowserPage.launch({
      url: 'about:blank', windowSize: { width, height },
      args: [`--unsafely-treat-insecure-origin-as-secure=${HOME}`, `--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE localhost, EXCLUDE ${ACROSS}`],
    });
    await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: isPhone ? 2 : 1, mobile: isPhone });
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    // The harness says that a machine drives the page, which turns off what a finger's press begins.
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(Navigator.prototype, 'webdriver', { get: () => false, configurable: true });(${install.toString()})()` });
    await page.send('Emulation.setCPUThrottlingRate', { rate: Number(options.cpu) });
    const stage = new Stage(page, link, client, made.threads, shots, isRust, run);
    const result: Record<string, Times> = {};
    const names = options.cases.split(',');
    if (!names.includes('cold')) await CASES['cold']!(stage);
    link.shape(road);
    for (const name of names) {
      try {
        result[name] = await CASES[name]!(stage);
      } catch (error) {
        console.log(`${name} failed: ${error instanceof Error ? error.message.slice(0, 1500) : String(error)}`);
        await page.screenshot(join(shots ?? dir, `failed-${name}.png`)).catch(() => undefined);
      }
      if (shots) await page.screenshot(join(shots, `${name}.png`));
    }
    return result;
  } finally {
    await page?.close();
    client?.close();
    await live.stop({ keepDataDir: true });
    await removeDirectory(data);
  }
}

async function main(): Promise<void> {
  const dir = mkdtempSync(join(tmpdir(), 'boite-bench-road-'));
  const all: { core: number; name: string; times: Times }[] = [];
  const made = await fixture(dir);
  const link = new Link(PORT);
  try {
    for (let run = 0; run < Number(options.runs); run += 1) for (const core of run % 2 === 0 ? cores.keys() : [...cores.keys()].reverse()) {
      const shots = options.shots && run === 0 ? resolve(options.shots, `core-${core + 1}`) : null;
      if (shots) mkdirSync(shots, { recursive: true });
      for (const [name, times] of Object.entries(await round(cores[core]!, made, link, dir, shots, run))) {
        all.push({ core, name, times });
        console.log(`run ${run + 1} core ${core + 1} ${name}: ${Object.entries(times).filter(([what]) => options.trace || !NOTES.test(what)).filter(([what]) => !what.startsWith('waits')).map(([what, value]) => `${what} ${typeof value === 'number' ? Math.round(value) : value}`).join(', ')}`);
      }
    }
  } finally {
    link.close();
    await removeDirectory(dir);
  }
  console.log(`\n${new Date().toISOString().slice(0, 10)}, ${options.runs} runs, median [worst]; ${road.rtt} ms, ${road.mbit || 'any'} Mbit/s, ${road.late} % late, processor ${options.cpu}x slower\n`);
  console.log(`| case | what |${cores.map((_, core) => ` core ${core + 1} |`).join('')}`);
  console.log(`| --- | --- |${cores.map(() => ' ---: |').join('')}`);
  for (const name of options.cases.split(',')) {
    const of = (core: number): Times[] => all.filter((one) => one.core === core && one.name === name).map((one) => one.times);
    for (const what of Object.keys(cores.map((_, core) => of(core)[0]).find(Boolean) ?? {}).filter((key) => !NOTES.test(key))) {
      const cells = cores.map((_, core) => { const values = of(core).map((times) => times[what] as number); return values.length === 0 ? ' |' : ` ${Math.round(median(values))} [${Math.round(Math.max(...values))}] |`; });
      console.log(`| ${name} | ${what} |${cells.join('')}`);
    }
  }
  if (options.json) writeFileSync(options.json, JSON.stringify(all, null, 1));
}

await main();
