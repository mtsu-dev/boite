import { join } from 'node:path';
import { freePort } from '../../tests/e2e/lib/cdp.ts';
import type { FrameSample } from './probe.ts';
import { Bench, launch } from './run.ts';
import { profiled } from './trace.ts';
import { COMPOSER, runSides, SCREENS, strike, tap, type Columns, type Screen, type SideOptions } from './sides.ts';

/** Times in ms. */
interface Sample {
  /** The act the case is named for, to the first frame that shows it. */
  act: number[];
  /** Every key typed after it, to its frame. */
  keys: number[];
  /** Longest wait between two frames, and longest task of the page's thread (0 when none reached 50 ms), from the act until the draft is kept. */
  gap: number;
  held: number;
}

const CASES = ['long', 'line', 'middle', 'paste', 'paste-line', 'paste-1mb', 'pictures', 'mention', 'undo'];
/** Characters. */
const PASTES: Record<string, number> = { paste: 100_000, 'paste-line': 100_000, 'paste-1mb': 1_000_000 };
const KEYS = 'one more thing to say here'.split(''), LONG = 20_000, PICTURES = 10;
/** The frames are watched this long: the keys take 1.3 s, and the draft is kept a moment after the last one. */
const WATCH_MS = 4500;
/** A page that is held longer than this is given up. */
const HOLD_MS = 90_000;
const SENTENCE = 'The list keeps its place while a long answer is written, and `a file` or @src/lib/store.ts stays a word. ';
/** Paragraphs of six sentences; the `line` cases have no break, as a minified file or a text dictated in one go. */
const words = (length: number, name: string) => {
  const piece = name.endsWith('line') ? SENTENCE : SENTENCE.repeat(6).trimEnd() + '\\n';
  return `'${piece}'.repeat(${Math.ceil(length / (piece.length - 1))}).slice(0, ${length})`;
};
const write = (length: number, name: string) => `(${COMPOSER}.focus(), document.execCommand('insertText', false, ${words(length, name)}))`;
/** Resolves with the ms from now to the first frame where `shown` holds. */
const until = (act: string, shown: string) => `(async () => {
  const from = performance.now();
  ${act};
  do await __latency.afterPaint(); while (!(${shown}) && performance.now() - from < 20_000);
  if (!(${shown})) throw new Error('Never shown');
  return performance.now() - from;
})()`;

async function take(origin: string, screen: Screen, name: string, options: SideOptions, trace: string | undefined): Promise<Sample> {
  const phone = screen === 'phone', port = await freePort(), page = await launch(origin, SCREENS[screen], options.browser, phone, port);
  const chord = async (key: string, commands: string[] = []) => {
    await page.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key, code: `Key${key.toUpperCase()}`, windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0), modifiers: 2, commands }, HOLD_MS);
    await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key, code: `Key${key.toUpperCase()}`, modifiers: 2 });
  };
  try {
    const bench = new Bench(page, origin, undefined);
    await page.navigate(`${origin}/?fake=1&work=answer`);
    await page.waitFor(`globalThis.__bench?.store.booted && globalThis.__work`, 30_000);
    if (phone) await bench.press(await bench.pointer('[data-testid=mobile-thread-t-work]'));
    else await page.evaluate(`void __bench.store.open('t-work')`);
    await page.waitFor(`__bench.store.openThread?.id === 't-work' && ${COMPOSER}`, 6000);
    await tap(bench, phone, '[data-testid=composer-input]');
    await page.waitFor(`document.activeElement === ${COMPOSER}`, 5000);
    const pasted = PASTES[name];
    if (pasted) {
      await page.send('Browser.grantPermissions', { origin, permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] });
      await page.evaluate(`navigator.clipboard.writeText(${words(pasted, name)})`);
    } else if (name === 'pictures') {
      await page.evaluate(`(async () => {
        globalThis.__photos = new DataTransfer();
        for (let at = 0; at < ${PICTURES}; at++) {
          const canvas = Object.assign(document.createElement('canvas'), { width: 4000, height: 3000 }), paint = canvas.getContext('2d');
          for (let spot = 0; spot < 400; spot++) { paint.fillStyle = 'hsl(' + (spot * 37 + at * 60) % 360 + ' 60% 50%)'; paint.fillRect(spot * 97 % 4000, spot * 61 % 3000, 300, 200); }
          __photos.items.add(new File([await new Promise(done => canvas.toBlob(done, 'image/jpeg', 0.9))], 'photo-' + at + '.jpg', { type: 'image/jpeg' }));
        }
      })()`, HOLD_MS);
    } else if (name !== 'mention') await page.evaluate(write(LONG, name), HOLD_MS);
    if (name === 'middle') await page.evaluate(`${COMPOSER}.setSelectionRange(${LONG / 2}, ${LONG / 2})`);
    await Bun.sleep(2500);
    await page.send('Emulation.setCPUThrottlingRate', { rate: options.cpu });
    return await profiled(page, trace, `${screen}-${name}`, async () => {
      const length = await page.evaluate<number>(`(__latency.inputMs.length = 0, ${COMPOSER}.value.length)`);
      const watched = page.evaluate<FrameSample>(`__latency.frames(${WATCH_MS}, 'compose')`, HOLD_MS);
      let act: number[] = [], typed = KEYS;
      if (pasted) {
        // Awaited before the key is sent: a key overtakes what the page is asked to run.
        await page.evaluate(`void (globalThis.__pasted = new Promise(done => addEventListener('keydown', async function pasted(event) {
          if (event.key !== 'v') return;
          removeEventListener('keydown', pasted, true);
          do await __latency.afterPaint(); while (${COMPOSER}.value.length === ${length} && !document.querySelector('[data-testid=composer-attachment]'));
          done(performance.now() - event.timeStamp);
        }, true)))`);
        await chord('v', ['paste']);
        act = [await page.evaluate<number>('__pasted', HOLD_MS)];
        await page.evaluate(`__latency.afterPaint().then(() => { __latency.inputMs.length = 0; })`);
      } else if (name === 'pictures') act = [await page.evaluate<number>(until(`${COMPOSER}.dispatchEvent(new ClipboardEvent('paste', { clipboardData: __photos, bubbles: true, cancelable: true }))`,
        `document.querySelector('[data-testid=composer-attachment]')`), HOLD_MS)];
      else if (name === 'mention') {
        await strike(page, ['@']);
        act = [await page.evaluate<number>(until('', `document.querySelector('[data-testid=mention-row]')`), HOLD_MS)];
        typed = 'src/comp'.split('');
      }
      await strike(page, typed);
      await page.evaluate('__latency.afterPaint()');
      const { added, keys } = await page.evaluate<{ added: number; keys: number[] }>(`({ added: ${COMPOSER}.value.length - ${length}, keys: [...__latency.inputMs] })`, HOLD_MS);
      if (keys.length < typed.length || added < typed.length) throw new Error(`${keys.length} keys seen, ${added} characters added`);
      if (name === 'undo') {
        await page.evaluate(`(globalThis.__undone = [], addEventListener('keydown', event => { const from = event.timeStamp; if (event.key === 'z') void __latency.afterPaint().then(() => __undone.push(performance.now() - from)); }, true))`);
        for (let at = 0; at < 6; at++) { await chord('z'); await Bun.sleep(60); }
        await page.evaluate('__latency.afterPaint()');
        const undone = await page.evaluate<{ length: number; ms: number[] }>(`({ length: ${COMPOSER}.value.length, ms: __undone })`);
        if (undone.length >= length + added) throw new Error('Nothing was undone');
        act = undone.ms;
      }
      const { gaps, longTasks } = await watched, wrong = page.errors();
      if (wrong.length) throw new Error(wrong[0]);
      return { act, keys, gap: Math.max(...gaps), held: Math.max(0, ...longTasks.map(task => task.duration)) };
    });
  } finally {
    if (trace) await page.screenshot(join(trace, `${screen}-${name}.png`)).catch(() => undefined);
    await page.close();
  }
}

const COLUMNS: Columns<Sample> = [
  ['the act', sample => sample.act], ['key', sample => sample.keys], ['longest wait', sample => [sample.gap]], ['longest task', sample => [sample.held]],
];

export async function runCompose(options: SideOptions): Promise<void> {
  await runSides('in the composer', CASES, options, take, COLUMNS, 1);
}
