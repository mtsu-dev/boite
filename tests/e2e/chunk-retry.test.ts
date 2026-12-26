import { afterAll, beforeAll, expect, test } from 'bun:test';
import { BrowserPage } from './lib/cdp.ts';
import { pairingUrlOf, startCore, type RunningCore } from './lib/core.ts';

// A chunk that failed to load comes back through its Retry button in a real
// browser. Chromium keeps a failed `import()` for the life of the page, so
// asking for the same file again never reaches the network: the retry has to
// load a fresh page once the core answers (`packages/ui/src/lib/retry-load.ts`).
const TIMEOUT = 90_000;

let core: RunningCore;

beforeAll(async () => {
  core = await startCore();
}, TIMEOUT);

afterAll(async () => {
  await core?.stop();
}, 30_000);

async function blockedPage(pattern: string, width: number, height: number): Promise<BrowserPage> {
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width, height } });
  await page.send('Network.setBlockedURLs', { urls: [pattern] });
  await page.navigate(pairingUrlOf(core));
  return page;
}

test('a catalogue that did not load leaves a notice whose retry boots the app', async () => {
  const page = await blockedPage('*/assets/strings.*', 1280, 800);
  try {
    await page.waitFor(`document.querySelector('[data-testid=boot-failure]') !== null`, 30_000);
    expect(await page.text('[data-testid=boot-failure]')).toContain('Boite could not load');
    expect(await page.evaluate<boolean>(`document.querySelector('.app') === null`)).toBe(true);

    await page.send('Network.setBlockedURLs', { urls: [] });
    await page.click('[data-testid=boot-failure] button');
    await page.waitFor(`document.querySelector('.app.ready') !== null`, 30_000);
    // One app: the failed boot mounted nothing, so the retry is the only mount.
    expect(await page.evaluate<number>(`document.querySelectorAll('.app').length`)).toBe(1);
    expect(page.errors()).toEqual([]);
  } finally {
    await page.close();
  }
}, TIMEOUT);

test("a phone whose navigation chunk did not load says so, and its retry brings the header", async () => {
  const page = await blockedPage('*/assets/MobileNavigation-*', 390, 844);
  try {
    await page.waitFor(`document.querySelector('.app.ready [data-testid=mobile-navigation-failed]') !== null`, 30_000);
    expect(await page.text('[data-testid=mobile-navigation-failed]')).toContain('The navigation did not load.');
    expect(await page.evaluate<boolean>(`document.querySelector('[data-testid=mobile-header]') === null`)).toBe(true);

    await page.send('Network.setBlockedURLs', { urls: [] });
    await page.click('[data-testid=mobile-navigation-retry]');
    await page.waitFor(`document.querySelector('[data-testid=mobile-header]') !== null`, 30_000);
    expect(await page.evaluate<boolean>(`document.querySelector('[data-testid=mobile-navigation-failed]') === null`)).toBe(true);
  } finally {
    await page.close();
  }
}, TIMEOUT);

// The first Ctrl+K of a page asks for the palette's code. What stands in for it dims the app as the palette does, then
// says it loads: an opaque cover painted the whole window for a moment. On a phone the palette is a card on the scrim too.
test.each([['a wide window', 1280, 800], ['a phone', 390, 844]] as const)('the palette on its way dims %s', async (_what, width, height) => {
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width, height } });
  try {
    // What the page's service worker answers never reaches the hold below.
    await page.send('Network.setBypassServiceWorker', { bypass: true });
    await page.send('Fetch.enable', { patterns: [{ urlPattern: '*/assets/CommandPalette-*' }] });
    await page.navigate(pairingUrlOf(core));
    await page.waitFor(`document.querySelector('.app.ready') !== null`, 30_000);
    const seen = await page.evaluate<{ cover: string; word: string }>(`new Promise((done) => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true }));
      requestAnimationFrame(() => {
        const cover = document.querySelector('.cold-overlay');
        done({ cover: getComputedStyle(cover).backgroundColor, word: getComputedStyle(cover.querySelector('.loading-notice')).visibility });
      });
    })`);
    const scrim = await page.evaluate<string>(`(() => { const probe = document.body.appendChild(document.createElement('i')); probe.style.color = 'var(--color-scrim)'; const read = getComputedStyle(probe).color; probe.remove(); return read; })()`);
    expect(seen).toEqual({ cover: scrim, word: 'hidden' });
    await page.waitFor(`getComputedStyle(document.querySelector('.cold-overlay .loading-notice')).visibility === 'visible'`, 5_000);

    // Letting go of the domain lets the held file go on.
    await page.send('Fetch.disable', {});
    await page.waitFor(`document.querySelector('[data-testid=palette]') !== null && document.querySelector('.cold-overlay') === null`, 30_000);
    expect(page.errors()).toEqual([]);
  } finally {
    await page.close();
  }
}, TIMEOUT);
