import { expect, test } from 'bun:test';
import { BrowserPage } from './lib/cdp.ts';
import { thrown } from '../../packages/core/test/settle.ts';

test('a browser that exits before opening CDP reports its exit and stderr promptly', async () => {
  const started = performance.now();
  // Bun rejects Chromium's switches and exits without opening the debugging port.
  expect(await thrown(BrowserPage.launch({ executable: process.execPath, url: 'about:blank' })))
    .toThrow(/browser exited.*code 1[\s\S]*stderr:/);
  expect(performance.now() - started).toBeLessThan(5_000);
}, 45_000);

test('browser waits for asynchronous conditions and the requested navigation', async () => {
  const server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/next') await Bun.sleep(150);
      return new Response(`<title>${path}</title><main>${path}</main>`, {
        headers: { 'content-type': 'text/html' },
      });
    },
  });
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `${server.url}first`, windowSize: { width: 1310, height: 820 } });
    expect(await page.evaluate('[innerWidth, innerHeight]')).toEqual([1310, 820]);
    if (process.env.CI === 'true') {
      // CPU compositing must still paint while software GL stays unavailable.
      expect(await page.evaluate(`(() => {
        const canvas = document.createElement('canvas');
        const context = canvas.getContext('2d');
        context.fillStyle = 'rgb(19, 43, 71)';
        context.fillRect(0, 0, 1, 1);
        return { pixel: Array.from(context.getImageData(0, 0, 1, 1).data), webgl: document.createElement('canvas').getContext('webgl') !== null };
      })()`)).toEqual({ pixel: [19, 43, 71, 255], webgl: false });
    }
    expect(await thrown(page.waitFor('Promise.resolve(false)', 100))).toThrow('waitFor timed out');
    await page.waitFor('Promise.resolve(true)', 100);
    await page.navigate(`${server.url}next`);
    expect(await page.evaluate('document.title')).toBe('/next');
    expect(await page.evaluate('[innerWidth, innerHeight]')).toEqual([1310, 820]);
  } finally {
    await page?.close();
    server.stop(true);
  }
}, 30_000);

test('settleAnimations shows a launched page hidden while it waits and still settles before its deadline', async () => {
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 800, height: 600 } });
  let other: string | undefined;
  try {
    await page.evaluate(`(() => {
      window.visibilityLog = [];
      window.frameRequests = 0;
      document.addEventListener('visibilitychange', () => visibilityLog.push(document.visibilityState));
      const request = requestAnimationFrame;
      window.requestAnimationFrame = (callback) => { frameRequests += 1; return request(callback); };
      const box = document.createElement('div');
      box.style.cssText = 'width: 40px; height: 40px; background: black';
      document.body.append(box);
      box.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 1_000 });
    })()`);
    const started = performance.now();
    const settled = page.settleAnimations();
    await page.waitFor('frameRequests > 0');
    // A foreground tab hides the page as the Windows runner's Chrome does after drag events.
    ({ targetId: other } = await page.send('Target.createTarget', { url: 'about:blank', background: false }) as { targetId: string });
    // The page can turn visible again before a read of its state, so the log is the witness.
    await page.waitFor(`visibilityLog.includes('hidden')`);
    await settled;
    expect(performance.now() - started).toBeLessThan(8_000);
    expect(await page.evaluate('[visibilityLog, document.visibilityState, document.getAnimations().length]'))
      .toEqual([['hidden', 'visible'], 'visible', 0]);
  } finally {
    if (other !== undefined) await page.send('Target.closeTarget', { targetId: other });
    await page.close();
  }
}, 30_000);

test('settleAnimations shows a launched page that turned hidden right after its visibility check', async () => {
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 800, height: 600 } });
  let other: string | undefined;
  try {
    await page.evaluate(`(() => {
      window.visibilityLog = [];
      document.addEventListener('visibilitychange', () => visibilityLog.push(document.visibilityState));
      const box = document.createElement('div');
      box.style.cssText = 'width: 40px; height: 40px; background: black';
      document.body.append(box);
      box.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 1_000 });
    })()`);
    ({ targetId: other } = await page.send('Target.createTarget', { url: 'about:blank', background: false }) as { targetId: string });
    await page.waitFor(`visibilityLog.includes('hidden')`);
    // The harness's check reads visible once: the page hides between that read and the wait's listener.
    await page.evaluate(`(() => {
      const state = Object.getOwnPropertyDescriptor(Document.prototype, 'visibilityState').get;
      let stale = 1;
      Object.defineProperty(document, 'visibilityState', { configurable: true, get() { return stale-- > 0 ? 'visible' : state.call(this); } });
    })()`);
    const started = performance.now();
    await page.settleAnimations();
    expect(performance.now() - started).toBeLessThan(8_000);
    expect(await page.evaluate('[visibilityLog, document.visibilityState, document.getAnimations().length]'))
      .toEqual([['hidden', 'visible'], 'visible', 0]);
  } finally {
    if (other !== undefined) await page.send('Target.closeTarget', { targetId: other });
    await page.close();
  }
}, 30_000);
