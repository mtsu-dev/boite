import { expect, test } from 'bun:test';
import { connect } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing, pairingUrlOf } from './lib/core.ts';
import { startCoreWithLongThread } from './lib/long-thread.ts';
import { screensSettled, toMobileList } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const message = '[data-testid="timeline"] [data-testid="message"]';
const ready = "performance.getEntriesByName('boite:ready').length > 0";
const storedTranscript = (id: string) => `new Promise(resolve => {
  const request = indexedDB.open('boite-thread-snapshots-v1');
  request.onerror = () => resolve(false);
  request.onsuccess = () => {
    const db = request.result;
    if (!db.objectStoreNames.contains('meta')) { db.close(); resolve(false); return; }
    const keys = db.transaction('meta').objectStore('meta').getAllKeys();
    keys.onerror = () => { db.close(); resolve(false); };
    keys.onsuccess = () => {
      db.close();
      resolve(keys.result.some(([, key]) => key.startsWith('transcript:') && key.endsWith(${JSON.stringify(':' + id)})));
    };
  };
})`;
/** Each list row on screen, by thread: its height. */
const rowHeights = (phone: boolean) => `Object.fromEntries([...document.querySelectorAll('${phone ? '[data-testid^="mobile-thread-"]' : '[data-testid="thread-row"]'}[data-preload-thread]')]
  .filter(row => row.checkVisibility()).map(row => [row.dataset.preloadThread, row.getBoundingClientRect().height]))`;

test.each([false, true])('a returning window draws its list and conversation before hello (phone=%s)', async (phone) => {
  ensureProductionUi();
  const { core, long, short } = await startCoreWithLongThread();
  const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
  const active = phone ? `[data-testid="mobile-thread-${long}"]` : `[data-testid="thread-row"][data-thread-id="${long}"]`;
  const row = `document.querySelector('${active}')`;
  const archived = `[data-testid="done-thread"][data-thread-id="${short}"]`;
  const archivePrompt = 'Keep the workshop notes for next week';
  const archivedMessage = `[...document.querySelectorAll('${message}')].some(row => row.textContent.includes(${JSON.stringify(archivePrompt)}))`;
  const rpc = await connect(core.url, core.token, { client: { name: 'fixture', version: '0' } });
  try {
    await rpc.call('threads.pin', { threadId: long, pinned: true });
    if (phone) {
      await rpc.call('threads.subscribe', { threadId: short });
      const finished = rpc.next('turn.finished', turn => turn.threadId === short);
      void finished.catch(() => undefined);
      await rpc.call('turns.start', { threadId: short, prompt: archivePrompt });
      expect((await finished).status).toBe('done');
      await rpc.call('threads.update', { threadId: short, title: 'A short one' });
    }
    await rpc.call('threads.archive', { threadId: short, archived: true });
    if (phone) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await page.navigate(phone ? await mintPairing(core) : pairingUrlOf(core));
    if (phone) await toMobileList(page);
    await page.waitFor(row);
    await page.click('[data-testid="project-archived-toggle"]');
    await page.waitFor(`document.querySelector('${archived}')`);
    if (phone) {
      await page.click(`${archived} [data-testid="done-thread-open"]`);
      await page.waitFor(archivedMessage);
      await page.waitFor(storedTranscript(short), 10_000);
      // Reopen from a link: switching directly away from an archive drops its saved transcript.
      await page.navigate(`${core.url}/?thread=${encodeURIComponent(long)}`);
      await page.waitFor(ready);
      await page.waitFor(`document.querySelector('${message}')`);
      await toMobileList(page);
      await page.waitFor(screensSettled);
      await page.waitFor(`document.querySelector('${archived}')`);
    }
    await page.click(active);
    await page.waitFor(`document.querySelector('${message}')`);
    await page.waitFor(storedTranscript(long), 10_000);
    await page.navigate('about:blank');
    await rpc.call('threads.update', { threadId: long, title: 'Updated conversation' });

    const hello = await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `
      const Socket = WebSocket;
      const helloGate = Promise.withResolvers();
      window.releaseHello = helloGate.resolve;
      window.helloHeld = false;
      window.WebSocket = class extends Socket {
        set onmessage(receive) {
          super.onmessage = receive && (event => {
            window.helloHeld = true;
            void helloGate.promise.then(() => receive(event));
          });
        }
      };
    ` }) as { identifier: string };
    await page.navigate(core.url);
    await page.waitFor('window.helloHeld', 5000);
    await page.waitFor(`${row}?.textContent.includes('A long conversation') && ${row}.checkVisibility({ visibilityProperty: true })`, 3000);
    await page.waitFor(`document.querySelector('${archived}')?.checkVisibility({ visibilityProperty: true })`, 3000);
    await page.evaluate(`window.cachedRow = ${row}`);
    if (phone) await page.click(active);
    await page.waitFor(`document.querySelector('${message}')`, 3000);
    expect(await page.evaluate(ready)).not.toBe(true);
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-input"]').placeholder`)).toBe('Connecting');
    // The copy keeps the agents: the row under the field is drawn whole, as the machine's lists will leave it.
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-picker"]').textContent.trim()`)).toBe('E Echo');
    // A pick is the machine's to apply: the chips wait for it.
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-effort"]')?.disabled`)).toBe(true);
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-picker"]').disabled`)).toBe(true);
    // While the app first connects, a row takes no line it would lose at hello.
    if (!phone) await page.evaluate(`window.heldHeights = ${rowHeights(false)}`);

    if (phone) {
      await toMobileList(page);
      await page.waitFor(screensSettled);
      await page.evaluate(`window.heldHeights = ${rowHeights(true)}`);
      await page.click(`${archived} [data-testid="done-thread-open"]`);
      await page.waitFor(`document.querySelector('[data-testid="thread-title"]')?.textContent.includes('A short one')`);
      await page.waitFor(archivedMessage, 3000);
      await toMobileList(page);
      await page.waitFor(screensSettled);
      await page.click(active);
      await page.waitFor(`document.querySelector('${message}')`);
    }

    await page.evaluate('window.releaseHello()');
    await page.waitFor(ready);
    await page.waitFor(`document.querySelector('[data-testid="thread-title"]')?.textContent.includes('Updated conversation')`);
    await page.waitFor(`document.querySelector('[data-testid="composer-picker"]:not(:disabled)')?.textContent.includes('Echo')`);
    expect(await page.evaluate(`document.querySelector('[data-testid="composer-effort"]')?.disabled`)).toBe(false);
    if (phone) await toMobileList(page);
    await page.waitFor(`${row}?.textContent.includes('Updated conversation')`);
    expect(await page.evaluate(`window.cachedRow === ${row}`)).toBe(true);
    // The seed's other thread is archived: its one active row may be all there is to measure.
    const [before, after] = await page.evaluate(`[window.heldHeights, ${rowHeights(phone)}]`) as Record<string, number>[];
    const shared = Object.keys(before!).filter(id => id in after!);
    expect(shared.length).toBeGreaterThan(0);
    expect(Object.fromEntries(shared.map(id => [id, after![id]]))).toEqual(Object.fromEntries(shared.map(id => [id, before![id]])));

    if (!phone) {
      await page.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: hello.identifier });
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `
        const decrypt = SubtleCrypto.prototype.decrypt;
        const cacheGate = Promise.withResolvers();
        window.releaseCache = cacheGate.resolve;
        SubtleCrypto.prototype.decrypt = async function (...args) {
          await cacheGate.promise;
          return decrypt.apply(this, args);
        };
      ` });
      await page.navigate(core.url);
      await page.waitFor(ready);
      await page.evaluate('window.releaseCache()');
      await page.waitFor(`document.querySelector('[data-testid="thread-title"]')?.textContent.includes('Updated conversation')`);
      await page.waitFor(`document.querySelector('${archived}')?.checkVisibility({ visibilityProperty: true })`);
    }

    if (phone) {
      // The only machine does not answer: the copy stays readable once the first connection gives up, and the way to reconnect is in its conversation.
      await page.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: hello.identifier });
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `
        const refusal = Promise.withResolvers();
        window.refuseSocket = refusal.resolve;
        window.WebSocket = class {
          static CONNECTING = 0; static OPEN = 1; static CLOSING = 2; static CLOSED = 3;
          readyState = 0; onopen = null; onmessage = null; onerror = null; onclose = null;
          constructor(url) { this.url = url; void refusal.promise.then(() => this.close()); }
          send() {}
          close() {
            if (this.readyState === 3) return;
            this.readyState = 3;
            this.onerror?.(new Event('error'));
            this.onclose?.({ code: 1006, reason: '', wasClean: false });
          }
        };
      ` });
      await page.navigate(core.url);
      await page.waitFor(`${row}?.checkVisibility({ visibilityProperty: true })`, 3000);
      expect(await page.evaluate(`!!document.querySelector('[data-testid="mobile-connect"]')`)).toBe(false);
      await page.evaluate('window.refuseSocket()');
      await page.waitFor(screensSettled);
      await page.click(active);
      await page.waitFor(`document.querySelector('[data-testid="thread-reconnect"]')?.checkVisibility({ visibilityProperty: true })`, 10_000);
      expect(await page.evaluate(`!!document.querySelector('[data-testid="mobile-connect"]')`)).toBe(false);
    }
  } finally {
    rpc.close();
    await page.close();
    await core.stop();
  }
}, 60_000);
