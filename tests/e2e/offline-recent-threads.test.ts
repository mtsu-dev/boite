import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { connect } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing, pairingUrlOf } from './lib/core.ts';
import { startCoreWithLongThread } from './lib/long-thread.ts';
import { screensSettled, toMobileList } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const message = '[data-testid="timeline"] [data-testid="message"]';
const ready = "performance.getEntriesByName('boite:ready').length > 0";
const kept = 'Kept on this device';
const title = `document.querySelector('[data-testid="thread-title"]')?.textContent ?? ''`;

/** Whether this device holds an encrypted page of `threadId` (`lib/thread-snapshots.ts`). */
const holds = (threadId: string) => `new Promise(resolve => {
  const request = indexedDB.open('boite-thread-snapshots-v1');
  request.onerror = () => resolve(false);
  request.onsuccess = () => {
    const db = request.result;
    if (!db.objectStoreNames.contains('meta')) { db.close(); resolve(false); return; }
    const keys = db.transaction('meta').objectStore('meta').getAllKeys();
    keys.onerror = () => { db.close(); resolve(false); };
    keys.onsuccess = () => { db.close(); resolve(keys.result.some(([, key]) => key.startsWith('transcript:') && key.endsWith(':${threadId}'))); };
  };
})`;

/**
 * Every socket the page opens goes to a closed port until `window.goOnline()`: the machine is switched off while the
 * page, the desktop shell's or the phone app's bundle, is still there. `window.sockets` counts the tries.
 */
const OFFLINE = `
  const Socket = WebSocket;
  window.online = false;
  window.sockets = 0;
  window.goOnline = () => { window.online = true; };
  window.WebSocket = class extends Socket {
    constructor(url, protocols) { window.sockets += 1; super(window.online ? url : 'ws://127.0.0.1:9/', protocols); }
  };
`;

test.each([false, true])('a machine off at launch shows its recent conversations from this device, read-only, and catches up when it answers (phone=%s)', async (phone) => {
  ensureProductionUi();
  // An invented machine name: the captures show no host of the machine the test runs on.
  const { core, long, short } = await startCoreWithLongThread({ env: { BOITE_MACHINE_NAME: 'Studio' } });
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
  const rowOf = (id: string) => phone ? `[data-testid="mobile-thread-${id}"]` : `[data-testid="thread-row"][data-thread-id="${id}"]`;
  const rpc = await connect(core.url, core.token, { client: { name: 'fixture', version: '0' } });
  try {
    // The echo answers with its whole prompt: without Boite's guide it is only the test's words.
    await rpc.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    await rpc.call('turns.start', { threadId: short, prompt: kept });
    for (let tries = 0; (await rpc.call('threads.get', { threadId: short })).messages.length < 2; tries++) {
      if (tries > 100) throw new Error('the echo turn never answered');
      await Bun.sleep(100);
    }
    if (phone) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await page.navigate(phone ? await mintPairing(core) : pairingUrlOf(core));
    // Both conversations are read once while the machine answers: this device keeps a page of each.
    for (const id of [short, long]) {
      if (phone) await toMobileList(page);
      await page.waitFor(`document.querySelector('${rowOf(id)}')`);
      await page.click(rowOf(id));
      await page.waitFor(`document.querySelector('${message}')`);
      await page.waitFor(holds(id), 10_000);
    }
    await page.navigate('about:blank');

    // The machine is off when the app starts again.
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: OFFLINE });
    await page.navigate(core.url);
    // The phone lands on a conversation or a draft over its list once the boot gives up on the machine.
    if (phone) {
      await page.waitFor(`document.querySelector('[data-testid="mobile-back"]')`, 10_000);
      await toMobileList(page);
    }
    await page.waitFor(`document.querySelector('${rowOf(short)}')?.checkVisibility()`, 5000);
    await page.waitFor('window.sockets > 0');
    expect(await page.evaluate(ready)).not.toBe(true);
    // The conversation the copy did not open itself: its page comes from this device too, not a bare row.
    if (phone) await page.waitFor(screensSettled);
    await page.click(rowOf(short));
    await page.waitFor(`[...document.querySelectorAll('${message}')].some(node => node.textContent.includes(${JSON.stringify(kept)}))`, 5000);
    // Said offline and read-only: the notice names the saved copy, and nothing can be sent.
    await page.waitFor(`document.querySelector('[data-testid="composer-offline"]')?.dataset.kind === 'copy'`, 15_000);
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-send"]')?.disabled`)).toBe(true);
    // A prompt written against the copy stays in the field: Enter neither sends it nor puts it in the outbox.
    const input = '[data-testid="composer-input"]';
    await page.type(input, 'Not against a stale page');
    await page.evaluate(`document.querySelector('${input}').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))`);
    await Bun.sleep(300);
    expect(await page.evaluate(`document.querySelector('${input}').value`)).toBe('Not against a stale page');
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-queued"]')`)).toBeNull();
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-send"]')?.disabled`)).toBe(true);
    await page.evaluate(`(field => { field.value = ''; field.dispatchEvent(new Event('input', { bubbles: true })); })(document.querySelector('${input}'))`);
    // The notice is the word for it: no error toast says the socket failed.
    expect(await page.evaluate(`document.querySelector('.toast')?.innerText ?? null`)).toBeNull();
    await page.evaluate(`[...document.querySelectorAll('${message}')].find(node => node.textContent.includes(${JSON.stringify(kept)}))?.scrollIntoView({ block: 'start' })`);
    if (phone) await page.waitFor(screensSettled);
    // Send reads as off: its arrow is the theme's disabled mark, not the ink of a press that would send.
    expect(await page.evaluate(`(send => {
      const probe = document.body.appendChild(Object.assign(document.createElement('i'), { style: 'color: var(--color-faint)' }));
      const faint = getComputedStyle(probe).color;
      probe.remove();
      return getComputedStyle(send).color === faint;
    })(document.querySelector('[data-testid="composer-send"]'))`)).toBe(true);
    await page.screenshot(join(import.meta.dir, '.artifacts', `offline-copy-${phone ? 'phone' : 'desktop'}.png`));
    if (phone) {
      await toMobileList(page);
      await page.waitFor(screensSettled);
    }
    await page.click(rowOf(long));
    await page.waitFor(`document.querySelector('${message}')`, 5000);
    if (phone) {
      await toMobileList(page);
      await page.waitFor(screensSettled);
    }
    await page.click(rowOf(short));
    await page.waitFor(`[...document.querySelectorAll('${message}')].some(node => node.textContent.includes(${JSON.stringify(kept)}))`, 5000);

    // The machine answers again: the conversation catches up with what changed meanwhile, and can be written to.
    await rpc.call('threads.update', { threadId: short, title: 'Renamed while away' });
    const meanwhile = 'Answered while this device was away';
    await rpc.call('turns.start', { threadId: short, prompt: meanwhile });
    for (let tries = 0; (await rpc.call('threads.get', { threadId: short })).messages.length < 4; tries++) {
      if (tries > 100) throw new Error('the second echo turn never answered');
      await Bun.sleep(100);
    }
    await page.evaluate('window.goOnline()');
    await page.click('[data-testid="thread-reconnect"]');
    await page.waitFor(ready, 15_000);
    await page.waitFor(`${title}.includes('Renamed while away')`, 10_000);
    // The page reloads from the machine: the turn that ran meanwhile is there, and the copy's prompt never left.
    await page.waitFor(`[...document.querySelectorAll('${message}')].filter(node => node.textContent.includes(${JSON.stringify(meanwhile)})).length === 2`, 10_000);
    expect((await rpc.call('threads.get', { threadId: short })).messages.some(m => JSON.stringify(m).includes('Not against a stale page'))).toBe(false);
    await page.waitFor(`!document.querySelector('[data-testid="composer-offline"]')`);
    if (phone) await page.waitFor(screensSettled);
    await page.screenshot(join(import.meta.dir, '.artifacts', `offline-reconnected-${phone ? 'phone' : 'desktop'}.png`));
  } finally {
    rpc.close();
    await page.close();
    await core.stop();
  }
}, 90_000);
