import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { newMobileThread, toMobileList } from './lib/mobile';
import { startDevUi } from './lib/ui';

const id = (name: string) => `[data-testid="${name}"]`;
const CANVAS = `document.querySelector('${id('draft-backdrop')}')`;
const shot = (name: string) => join(import.meta.dir, '.artifacts', `backdrop-${name}.png`);
const SCENES = ['neon', 'lake', 'park', 'silk', 'dial', 'swell', 'chrome', 'minidisc', 'aqua', 'memory', 'riviera', 'echoes'] as const;

interface Pace { rate: number; cost: number }

/** Frames a second and the page's own time in a frame, read from the renderer over a second and a half. */
const PACE = `import('/src/lib/backdrop/engine.ts').then(async ({ stats }) => {
  const from = stats.frames, began = performance.now();
  let cost = 0, samples = 0;
  await new Promise((done) => {
    const timer = setInterval(() => { cost += stats.milliseconds; samples++; }, 16);
    setTimeout(() => { clearInterval(timer); done(null); }, 1500);
  });
  return { rate: ((stats.frames - from) / (performance.now() - began)) * 1000, cost: cost / samples };
})`;

async function settings(page: BrowserPage, tab: string, control: string) {
  await page.click(id('nav-settings'));
  await page.click(id(`settings-tab-${tab}`));
  await page.click(id(control));
  await page.click(id('settings-back'));
  await page.waitFor(`document.querySelector('${id('draft-empty')}')`);
}

let server: Awaited<ReturnType<typeof startDevUi>>;
let url: string;

// Warm the source modules once, outside the time allowed for browser interactions.
beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  url = `http://127.0.0.1:${port}/?fake=1&contactNotice=0`;
}, 60_000);
afterAll(async () => { await server?.close(); }, 30_000);

// Windows runners can request reduced motion. Clearing the override restores
// that preference, so select both states explicitly, including on resume.
async function setMotion(page: BrowserPage, value: 'no-preference' | 'reduce') {
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value }] });
  await page.waitFor(`matchMedia('(prefers-reduced-motion: ${value})').matches`);
}

async function focusDraft(page: BrowserPage) {
  // A headless window may start unfocused, which correctly puts the app at rest.
  await page.send('Emulation.setFocusEmulationEnabled', { enabled: true });
  await setMotion(page, 'no-preference');
  await page.waitFor(`document.querySelector('${id('draft-empty')}')`);
}

test('the experiment enables the gallery and backgrounds follow the theme and window material', async () => {
  const page = await BrowserPage.launch({ url });
  try {
    await focusDraft(page);
    expect(await page.evaluate(`${CANVAS} === null`)).toBe(true);
    await page.screenshot(shot('off-desktop'));

    await settings(page, 'experiments', 'experiment-draft-backdrop');
    // Nothing picked yet: one of the twelve, drawn for this screen.
    await page.waitFor(CANVAS);
    expect(SCENES as readonly string[]).toContain(await page.evaluate<string>(`${CANVAS}.dataset.scene`));

    // The global control height must not clip a thumbnail or let it cover the next row.
    await page.click(id('nav-settings'));
    await page.click(id('settings-tab-appearance'));
    await page.click(id('theme-dark'));
    for (const width of [1440, 390]) {
      if (width === 390) await page.click(id('theme-light'));
      await page.send('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: width === 390 });
      await page.waitFor(`document.querySelectorAll('#settings-backdrop canvas').length === ${SCENES.length}`);
      await page.evaluate(`document.getElementById('settings-backdrop').scrollIntoView({ block: 'center' })`);
      // Wait for the illustrations themselves, including a palette change on the same picker.
      await page.waitFor(`[...document.querySelectorAll('#settings-backdrop canvas')].every(tile => {
        const [r, , , alpha] = tile.getContext('2d').getImageData(tile.width / 2, tile.height / 2, 1, 1).data;
        return alpha === 255 && (r > 128) === ${width === 390};
      })`);
      expect(await page.evaluate(`new Set([...document.querySelectorAll('#settings-backdrop canvas')]
        .filter(tile => tile.width >= 256 && tile.height >= 174).map(tile => tile.toDataURL())).size`)).toBe(SCENES.length);
      await Bun.sleep(350);
      await page.screenshot(shot(`picker-${width}`));
      expect(await page.evaluate(`[...document.querySelectorAll('#settings-backdrop canvas')].every((tile) => {
        const button = tile.parentElement.getBoundingClientRect();
        const image = tile.getBoundingClientRect();
        const label = tile.nextElementSibling.getBoundingClientRect();
        return image.height > 0 && image.top >= button.top - 1 && label.bottom <= button.bottom + 1 &&
          image.bottom <= label.top && image.width <= button.width + 1;
      })`), `Swatches fit their buttons at ${width}px`).toBe(true);
    }
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.click(id('settings-back'));
    await page.waitFor(CANVAS);

    // A solid sky must still let Grain and the shell's window material show through.
    await settings(page, 'appearance', 'backdrop-neon');
    const opacity = async () => {
      await page.waitFor(`${CANVAS}?.hasAttribute('data-ready')`);
      return page.evaluate<number>(`(async () => {
        const canvas = ${CANVAS};
        await Promise.all(canvas.getAnimations().map(a => a.finished));
        return Number(getComputedStyle(canvas).opacity);
      })()`);
    };
    await settings(page, 'appearance', 'theme-grain');
    const grain = await opacity();
    await page.screenshot(shot('grain-desktop'));
    await settings(page, 'appearance', 'theme-light');
    expect(await opacity()).toBe(1);
    await page.evaluate("document.documentElement.setAttribute('data-glass', 'mica')");
    const glass = await opacity();
    await page.evaluate("document.documentElement.removeAttribute('data-glass')");
    for (const value of [grain, glass]) {
      expect(value).toBeGreaterThan(0);
      expect(value).toBeLessThan(1);
    }
  } finally {
    await page.close();
  }
}, 60_000);

describe('animated backgrounds', () => {
  let page: BrowserPage;
  beforeAll(async () => {
    page = await BrowserPage.launch({ url, experiments: ['draft-backdrop'] });
    await focusDraft(page);
    await settings(page, 'appearance', 'theme-light');
  }, 60_000);
  afterAll(async () => { await page?.close(); }, 60_000);

  for (const scene of SCENES) {
    test(`${scene} fits the draft and responds to time and the pointer`, async () => {
      await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
      await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
      await settings(page, 'appearance', `backdrop-${scene}`);
      await page.waitFor(`${CANVAS}?.dataset.scene === '${scene}' && ${CANVAS}.hasAttribute('data-ready')`);
      // Check hit testing once the desktop layout has settled after a phone capture.
      await page.settleAnimations();
      expect(await page.evaluate(`(() => {
        const canvas = ${CANVAS}.getBoundingClientRect(), chat = document.querySelector('${id('chat')}').getBoundingClientRect();
        const input = document.querySelector('${id('composer-input')}').getBoundingClientRect();
        const top = document.elementFromPoint(input.left + input.width / 2, input.top + input.height / 2);
        return canvas.width === chat.width && canvas.height === chat.height && !!top?.closest('.composer');
      })()`)).toBe(true);
      // Built around the heading and the composer together, which sit above the middle of the column: once the
      // screen's entrance has played, the scene's heart is the middle of that block.
      expect(await page.evaluate(`import('/src/lib/backdrop/engine.ts').then(async ({ stats }) => {
        const drawn = stats.frames;
        while (stats.frames < drawn + 2) await new Promise((next) => setTimeout(next, 30));
        const canvas = ${CANVAS}.getBoundingClientRect();
        const heading = document.querySelector('${id('draft-sentence')}').getBoundingClientRect(), composer = document.querySelector('${id('composer')}').getBoundingClientRect();
        const x = (Math.min(heading.left, composer.left) + Math.max(heading.right, composer.right)) / 2 - canvas.left;
        const y = (Math.min(heading.top, composer.top) + Math.max(heading.bottom, composer.bottom)) / 2 - canvas.top;
        return Math.abs(y - canvas.height / 2) > 8 && Math.hypot(stats.heart[0] - x, stats.heart[1] - y) < 1;
      })`)).toBe(true);
      const pace = await page.evaluate<Pace>(PACE);
      console.log(`backdrop ${scene}: ${pace.rate.toFixed(0)} frames a second, ${pace.cost.toFixed(2)} ms of the page's time each, canvas ${await page.evaluate<string>(`${CANVAS}.width + 'x' + ${CANVAS}.height`)}`);
      expect(pace.rate).toBeGreaterThan(10);
      await page.screenshot(shot(`${scene}-desktop`));
      // A ticking loop can still paint identical frames. Isolate time and input
      // at fixed instants in the same scene, including the water below the lake's shore.
      expect(await page.evaluate(`(async () => {
        const { scenes } = await import('/src/lib/backdrop/scenes.ts');
        const { neutral, layout, sheet } = await import('/src/lib/backdrop/drawing.ts');
        const { default: create } = await scenes['${scene}']();
        const page = layout(false);
        const draw = create({ ...page, dark: true, paper: [12,12,12], ink: [240,240,240], accent: [60,160,230] });
        const sample = sheet(180, 122);
        const ctx = sample.getContext('2d', { willReadFrequently: true });
        function snapshot(seconds, input) {
          ctx.save();
          ctx.clearRect(0, 0, sample.width, sample.height);
          ctx.scale(sample.width / page.w, sample.height / page.h);
          draw(ctx, seconds, input);
          ctx.restore();
          return ctx.getImageData(0, 0, sample.width, sample.height).data;
        }
        const start = snapshot(0, neutral(page));
        const later = snapshot(2, neutral(page));
        const moved = snapshot(2, { ...neutral(page), power: 1, x: page.w * 0.75, y: page.h * 0.91, dx: 0.5, dy: 0.82 });
        return [start, moved].map(pixels => pixels.some((channel, i) => channel !== later[i]));
      })()`), `${scene} changes with time and with the pointer`).toEqual([true, true]);
      await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
      await Bun.sleep(400);
      await page.screenshot(shot(`${scene}-phone`));
    }, 30_000);
  }
});

test('the background pauses under reduced motion and covers, follows the keyboard and density, and turns off', async () => {
  const page = await BrowserPage.launch({ url, experiments: ['draft-backdrop'] });
  try {
    await focusDraft(page);
    await settings(page, 'appearance', 'backdrop-echoes');
    await page.waitFor(`${CANVAS}?.dataset.scene === 'echoes' && ${CANVAS}.hasAttribute('data-ready')`);
    // The end of the draft's entrance repositions the illustration, even when paused.
    await page.settleAnimations();

    // A device that asks for reduced motion gets one still frame, and the motion back when it stops asking.
    const frames = () => page.evaluate<number>(`import('/src/lib/backdrop/engine.ts').then(({ stats }) => stats.frames)`);
    await setMotion(page, 'reduce');
    await page.settleAnimations();
    const held = await frames();
    await Bun.sleep(500);
    expect(await frames()).toBe(held);
    await setMotion(page, 'no-preference');
    await Bun.sleep(500);
    expect(await frames()).toBeGreaterThan(held);

    // A phone keeps the draft mounted under its list: nothing is drawn there, and the scene is back with the draft.
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await page.waitFor(`document.querySelector('${id('mobile-back')}')`);
    await toMobileList(page);
    // The cover skips the chat once its own exits have ended.
    await Bun.sleep(800);
    const covered = await frames();
    await Bun.sleep(500);
    expect(await frames()).toBe(covered);
    // Turned wide from the list, the phone shows the draft beside it again: the scene moves, and stops once turned back.
    await page.send('Emulation.setDeviceMetricsOverride', { width: 844, height: 390, deviceScaleFactor: 2, mobile: true });
    await page.waitFor(`${CANVAS}.checkVisibility({ visibilityProperty: true })`);
    await Bun.sleep(500);
    expect(await frames()).toBeGreaterThan(covered);
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await page.waitFor(`document.querySelector('${id('mobile-tabs')}')`);
    await Bun.sleep(800);
    const turned = await frames();
    await Bun.sleep(500);
    expect(await frames()).toBe(turned);
    await newMobileThread(page);
    await page.waitFor(`${CANVAS}?.hasAttribute('data-ready') && ${CANVAS}.checkVisibility({ visibilityProperty: true })`);
    await Bun.sleep(500);
    expect(await frames()).toBeGreaterThan(turned);
    // Under a keyboard the phone's screen is short and its words scroll: the scene's heart follows them.
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 370, deviceScaleFactor: 2, mobile: true });
    await Bun.sleep(400);
    expect(await page.evaluate(`import('/src/lib/backdrop/engine.ts').then(async ({ stats }) => {
      const words = [...document.querySelectorAll('[data-backdrop-calm]')].find((piece) => piece.offsetHeight > 0);
      let scroller = words.parentElement;
      while (scroller && scroller.scrollHeight <= scroller.clientHeight) scroller = scroller.parentElement;
      if (!scroller) return 'nothing scrolls';
      const before = words.getBoundingClientRect().top;
      scroller.scrollTop = 60;
      const drawn = stats.frames;
      while (stats.frames < drawn + 2) await new Promise((next) => setTimeout(next, 30));
      const canvas = ${CANVAS}.getBoundingClientRect(), text = words.getBoundingClientRect(), composer = document.querySelector('${id('composer')}').getBoundingClientRect();
      const y = (Math.min(text.top, composer.top) + Math.max(text.bottom, composer.bottom)) / 2 - canvas.top;
      return before - text.top > 20 && Math.abs(stats.heart[1] - y) < 1 || [before, text.top, y, stats.heart[1]].join(' ');
    })`)).toBe(true);
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.waitFor(`document.querySelector('${id('nav-settings')}')`);

    // A window dragged to a screen of another density keeps its size: the canvas follows the density alone.
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    await page.waitFor(`${CANVAS}.width === ${CANVAS}.clientWidth * 2`);
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.waitFor(`${CANVAS}.width === ${CANVAS}.clientWidth`);

    await settings(page, 'appearance', 'backdrop-off');
    expect(await page.evaluate(`${CANVAS} === null`)).toBe(true);
    await settings(page, 'appearance', 'backdrop-neon');
    await page.waitFor(CANVAS);
    await settings(page, 'experiments', 'experiment-draft-backdrop');
    expect(await page.evaluate(`${CANVAS} === null`)).toBe(true);
  } finally {
    await page.close();
  }
}, 60_000);
