import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';
import { showMobileChat } from './lib/mobile';

let server: { close(): Promise<void> };
let url: string;
const state = 'globalThis.__boiteTest.workspace.active';
const id = (name: string) => `[data-testid="${name}"]`;
beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  url = `http://127.0.0.1:${port}/?fake=1&open=recent`;
}, 30_000);
afterAll(async () => { await server?.close(); }, 30_000);

async function capture(page: BrowserPage, name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}

async function drag(page: BrowserPage, selector: string) {
  await page.evaluate(`(() => {
    const events = [], listeners = [];
    const target = element => element instanceof Element ? { tag: element.tagName, testId: element.getAttribute('data-testid') } : null;
    const record = event => {
      if (events.length === 64) events.shift();
      events.push({ type: event.type, at: performance.now(), x: event.clientX, y: event.clientY, buttons: event.buttons,
        target: target(event.target), focus: document.hasFocus(), active: target(document.activeElement),
        selectionLength: window.getSelection()?.toString().length ?? 0 });
    };
    for (const type of ['mousedown', 'mousemove', 'mouseup', 'focus', 'blur', 'focusin', 'focusout', 'selectionchange']) {
      window.addEventListener(type, record, true); listeners.push(type);
    }
    window.__boiteDragTrace = { events, cleanup: () => listeners.forEach(type => window.removeEventListener(type, record, true)) };
  })()`);
  let held = false;
  let geometry: { x: number; y: number; endX: number; paragraph: boolean } | undefined;
  try {
    const initial = await page.evaluate<{ x: number; y: number }>(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      element.scrollIntoView({ block: 'nearest' });
      const box = element.getBoundingClientRect();
      return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
    })()`);
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...initial });
    // Native activation and rendering finish before the gesture's final hitboxes are measured.
    await page.waitFor('document.hasFocus()');
    // The list glides to its bottom while a closed viewer or a late picture changes its height: the text is measured
    // once it has held still for three frames, or a loaded runner presses where it was a moment ago (2026-10-13).
    await page.evaluate(`document.fonts.ready.then(async () => {
      const element = document.querySelector(${JSON.stringify(selector)});
      const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
      let last = element.getBoundingClientRect(), still = 0;
      for (let i = 0; i < 120 && still < 3; i++) {
        await frame();
        const box = element.getBoundingClientRect();
        still = box.top === last.top && box.left === last.left ? still + 1 : 0;
        last = box;
      }
      if (still < 3) throw new Error('drag target did not stabilize');
    })`);
    geometry = await page.evaluate<typeof geometry>(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      const text = element.querySelector('.ui-label') ?? element;
      const box = text.getBoundingClientRect(), paragraph = element.matches('p');
      const lineHeight = parseFloat(getComputedStyle(text).lineHeight);
      const x = box.left + 5, y = box.top + (paragraph ? Math.min(box.height / 2, lineHeight / 2) : box.height / 2);
      const endX = Math.min(x + 100, box.right - 5);
      const hit = at => {
        const target = document.elementFromPoint(at, y), caret = document.caretRangeFromPoint(at, y);
        return { intended: target === element || element.contains(target), text: caret?.startContainer.nodeType === Node.TEXT_NODE && element.contains(caret.startContainer),
          tag: target?.tagName, testId: target?.getAttribute('data-testid'), caretOffset: caret?.startOffset };
      };
      const points = { start: hit(x), end: hit(endX) };
      window.__boiteDragTrace.geometry = { x, y, endX, width: box.width, height: box.height, lineHeight, points };
      if (!Number.isFinite(y) || endX <= x || !points.start.intended || !points.end.intended || !points.start.text || !points.end.text)
        throw new Error('native drag points do not hit the intended text');
      return { x, y, endX, paragraph };
    })()`);
    if (!geometry) throw new Error('native drag geometry is missing');
    const { x, y, endX, paragraph } = geometry;
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', x, y, button: 'left', buttons: 1, clickCount: 1 });
    held = true;
    for (let step = 1; step <= 5; step++) {
      await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x + (endX - x) * step / 5, y, button: 'left', buttons: 1 });
    }
    if (paragraph) await page.waitFor('window.getSelection().toString().length > 0');
    await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: endX, y, button: 'left', buttons: 0, clickCount: 1 });
    held = false;
    console.info('Native drag:', JSON.stringify(await page.evaluate(`({ selector: ${JSON.stringify(selector)}, geometry: window.__boiteDragTrace.geometry, selectionLength: window.getSelection()?.toString().length ?? 0 })`)));
  } catch (error) {
    const trace = await page.evaluate('({ geometry: window.__boiteDragTrace?.geometry, events: window.__boiteDragTrace?.events })').catch(() => 'drag diagnostics unavailable');
    console.error('Native drag failure:', JSON.stringify({ selector, trace }));
    throw error;
  } finally {
    if (held && geometry) await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', x: geometry.endX, y: geometry.y, button: 'left', buttons: 0, clickCount: 1 }).catch(() => {});
    await page.evaluate('window.__boiteDragTrace?.cleanup(); delete window.__boiteDragTrace').catch(() => {});
  }
}

test('closing an image and dragging chat text or a thread link preserves the conversation', async () => {
  const page = await BrowserPage.launch({ url, windowSize: { width: 1280, height: 900 } });
  try {
    await page.waitFor(`${state}.openThread`);
    await page.evaluate(`(async () => {
      const s = ${state}; await s.open('t-trace');
      s.openThread.memoryEvents = [];
      const canvas = document.createElement('canvas'); canvas.width = 192; canvas.height = 96;
      const context = canvas.getContext('2d'); const style = getComputedStyle(document.body);
      context.fillStyle = style.backgroundColor; context.fillRect(0, 0, 192, 96);
      context.fillStyle = style.color; context.font = '16px sans-serif'; context.fillText('Selection reference', 12, 52);
      const parts = [
        { type: 'text', text: 'Select these words after closing the reference image. The conversation should stay open. [Launch game](game.exe)' },
        { type: 'file', name: 'reference.png', mimeType: 'image/png', data: canvas.toDataURL().split(',')[1] }
      ];
      s.openThread.messages = [
        { id:'selection-message', threadId:'t-trace', turnId:'selection-turn', role:'assistant', state:'complete', createdAt:Date.now(), parts },
        { id:'selection-link', threadId:'t-trace', turnId:'selection-turn', role:'system', state:'complete', createdAt:Date.now()+1, parts:[{type:'text', text:'A linked conversation follows below.', started:{threadId:'t-descriptors', title:'Descriptor review', project:'notes'}}] }
      ];
    })()`);
    await page.waitFor(`document.querySelector('${id('artifact-enlarge')} img')?.naturalWidth === 192`);
    await page.click(id('artifact-enlarge'));
    await page.waitFor(`document.querySelector('${id('image-viewer')}')`);
    await page.click(id('image-viewer-close'));
    await page.waitFor(`!document.querySelector('${id('image-viewer')}')`);
    // The fake fixture seeds a pending contact request toast in the top-right corner; dismiss it so it cannot cover line-1 links.
    await page.evaluate(`document.querySelector('[data-testid="contact-request-dismiss"]')?.click()`);
    await page.waitFor(`!document.querySelector('[data-testid="contact-request-notice"]')`);
    await capture(page, 'thread-selection-before.png');
    await drag(page, `${id('text-part')} p`);
    await capture(page, 'thread-selection-after.png');
    expect(await page.evaluate('window.getSelection().toString().length > 0')).toBe(true);
    expect(await page.evaluate(`${state}.openThread.id`)).toBe('t-trace');
    await page.evaluate(`(async () => {
      // The program must be in the thread's folder for its link to reach the launch question.
      await ${state}.client.call('files.write', { threadId: 't-trace', path: 'game.exe', text: 'Inert game fixture' });
      window.__fileOpens = [];
      window.__TAURI_INTERNALS__ = { invoke: async (command, args) => {
        if (command === 'open_client_path') window.__fileOpens.push(args);
        if (command === 'client_path_info') return 'program';
      } };
      ${state}.localCore = true;
    })()`);
    await page.evaluate('window.getSelection().removeAllRanges()');
    await drag(page, 'a[data-file-path="game.exe"]');
    expect(await page.evaluate('window.__fileOpens.length')).toBe(0);
    expect(await page.evaluate(`${state}.openThread.id`)).toBe('t-trace');
    // A click asks before the program runs; Cancel runs nothing.
    await page.click('a[data-file-path="game.exe"]');
    await page.waitFor(`document.querySelector('${id('confirm-cancel')}')`);
    await page.click(id('confirm-cancel'));
    await page.waitFor(`!document.querySelector('${id('confirm-cancel')}')`);
    expect(await page.evaluate('window.__fileOpens.length')).toBe(0);
    await page.evaluate(`delete window.__TAURI_INTERNALS__; ${state}.localCore = false;`);
    await page.evaluate('window.getSelection().removeAllRanges()');
    await drag(page, id('spawn-marker-open'));
    expect(await page.evaluate(`${state}.openThread.id`)).toBe('t-trace');
    await capture(page, 'thread-selection-desktop.png');
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
    await capture(page, 'thread-selection-phone.png');
    const tap = await page.evaluate<{ x: number; y: number }>(`(() => { const e = document.querySelector('${id('spawn-marker-open')}'); e.scrollIntoView({block:'nearest'}); const r = e.getBoundingClientRect(); return {x:r.left + r.width / 2, y:r.top + r.height / 2}; })()`);
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [tap] });
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
    await page.waitFor(`${state}.openThread?.id === 't-descriptors'`);
    expect(page.errors()).toEqual([]);
  } finally { await page.close(); }
}, 30_000);

for (const viewport of [{ name: 'desktop', width: 1280, height: 900 }, { name: 'phone', width: 390, height: 844 }]) {
  test(`dropping URL text keeps the app open and still inserts text in the ${viewport.name} composer`, async () => {
    // Exercise the native mouse drag against both layouts. Chromium's mobile
    // emulation can discard CDP drag events before they reach the document.
    const page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
    try {
      await page.send('Emulation.setDeviceMetricsOverride', { width: viewport.width, height: viewport.height, deviceScaleFactor: 1, mobile: false });
      await page.navigate(url);
      await page.waitFor(`${state}.openThread`);
      const text = url + '&dropped=1';
      await page.evaluate(`(async () => {
        await ${state}.open('t-trace');
        document.addEventListener('dragover', event => {
          const target = event.target;
          window.__textDropOver = {
            target: target instanceof Element ? target.closest('${id('timeline')}, ${id('composer-input')}')?.dataset.testid ?? target.tagName : null,
            prevented: event.defaultPrevented,
          };
        });
      })()`);
      await page.settleAnimations();
      for (const target of ['timeline', 'composer-input']) {
        await page.waitFor(`(() => {
          const element = document.querySelector('${id(target)}');
          const r = element?.getBoundingClientRect();
          return r?.width > 0 && r.height > 0 && element.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
        })()`);
        const point = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${id(target)}').getBoundingClientRect(); return {x:r.left+r.width/2,y:r.top+r.height/2}; })()`);
        const data = { items: [{ mimeType: 'text/uri-list', data: text }, { mimeType: 'text/plain', data: text }], dragOperationsMask: 1 };
        await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...point });
        await page.evaluate('window.__textDropOver = null');
        // Chromium sends enter/leave instead of dragover when the timeline
        // reflows under the cursor. Hover again after that retargeting.
        for (const type of ['dragEnter', 'dragOver', 'dragOver']) await page.send('Input.dispatchDragEvent', { type, ...point, data });
        await page.waitFor(`window.__textDropOver?.target === '${target}'`);
        expect(await page.evaluate('window.__textDropOver')).toEqual({ target, prevented: target === 'timeline' });
        await page.send('Input.dispatchDragEvent', { type: 'drop', ...point, data });
        const history = await page.send('Page.getNavigationHistory', {}) as { currentIndex: number; entries: Array<{ url: string }> };
        expect(history.entries[history.currentIndex]!.url).toBe(url);
        expect(await page.evaluate(`${state}.openThread.id`)).toBe('t-trace');
        if (target === 'composer-input') {
          expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe(text);
        }
      }
      await capture(page, `text-drop-${viewport.name}.png`);
      expect(page.errors()).toEqual([]);
    } finally { await page.close(); }
  }, 30_000);
}

test('archive and delete leave a project draft on desktop and phone', async () => {
  const page = await BrowserPage.launch({ url, windowSize: { width: 1280, height: 900 } });
  try {
    await page.waitFor(`${state}.openThread`);
    for (const phone of [false, true]) {
      await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: phone ? 844 : 900, deviceScaleFactor: 1, mobile: phone });
      for (const action of ['archive', 'delete']) {
        const created = await page.evaluate<string>(`(async () => {
          const s = ${state}; const row = await s.client.call('threads.create', {projectId:'p-boite', title:'Navigation check', providerId:'echo', accountId:'a-echo', model:'echo-1', permissionMode:'default'});
          await globalThis.__boiteTest.workspace.select(s, row.id);
          return row.id;
        })()`);
        if (phone) await showMobileChat(page, created);
        await page.waitFor(`document.querySelector('${id('thread-menu-trigger')}')`);
        await page.click(id('thread-menu-trigger'));
        await page.click(`${id('thread-menu-trigger-menu')} [data-value=${action}]`);
        if (action === 'delete') {
          await page.waitFor(`document.querySelector('${id('confirm-dialog')}')`);
          expect(await page.evaluate(`${state}.openThread?.title`)).toBe('Navigation check');
          await page.click(id('confirm-ok'));
        }
        await page.waitFor(`${state}.openThread === null && ${state}.draft?.projectId === 'p-boite'`);
        expect(await page.evaluate(`!!document.querySelector('${id('composer-input')}')`)).toBe(true);
        // A phone shows the list the conversation left, where its Undo is (docs/phone.md).
        if (phone) await page.waitFor(`document.querySelector('[data-testid=mobile-list]')?.checkVisibility()`);
        expect(await page.evaluate(`${state}.openThread`)).toBeNull();
      }
      await capture(page, `thread-cleared-${phone ? 'phone' : 'desktop'}.png`);
    }
    expect(page.errors()).toEqual([]);
  } finally { await page.close(); }
}, 30_000);

test('projects sink after losing recent threads and the sidebar follows a selected project promoted by a prompt', async () => {
  const page = await BrowserPage.launch({ url, windowSize: { width: 1280, height: 900 } });
  try {
    await page.waitFor(`${state}.openThread`);
    await page.evaluate(`globalThis.__boiteTest.workspace.view = 'projects'`);
    // Every project stays an open card, the paused ones included, so their order alone places them.
    await page.click(id('grouping-options'));
    await page.click(`${id('grouping-options-menu')} [data-value=other]`);
    await page.click(id('grouping-options'));
    await page.evaluate(`(async () => {
      const s = ${state}; s.collapsedProjects = s.projects.map(p => p.id);
      for (let i = 0; i < 24; i++) {
        const p = await s.client.call('projects.add', {path:'/workspace/navigation/project-' + i});
        await s.client.call('threads.create', {projectId:p.id, title:'Conversation ' + i, providerId:'echo', accountId:'a-echo', model:'echo-1', permissionMode:'default'});
        s.collapsedProjects.push(p.id);
      }
      const base = Date.now() + 100000;
      s.threads = s.threads.map((t, i) => ({...t, lastUserMessageAt:base + i * 1000}));
      const target = s.threads.find(t => t.title === 'Conversation 0');
      await globalThis.__boiteTest.workspace.select(s, target.id);
      s.threads.find(t => t.id === target.id).lastUserMessageAt = base;
    })()`);
    await page.waitFor(`document.querySelectorAll('${id('project')}').length === 26`);
    await page.evaluate(`document.querySelector('${id('sidebar')} .scroll').scrollTop = 500`);
    await page.waitFor(`document.querySelector('${id('sidebar')} .scroll').scrollTop >= 400`);
    await capture(page, 'project-promotion-before.png');
    await page.evaluate(`(() => { const s = ${state}; const t = s.threads.find(t => t.id === s.openThread.id); t.lastUserMessageAt = Date.now() + 1000000; })()`);
    await page.waitFor(`document.querySelector('${id('project')}')?.dataset.projectId === ${state}.openThread.projectId`);
    await page.waitFor(`document.querySelector('${id('sidebar')} .scroll').scrollTop === 0`);
    await capture(page, 'project-promotion-after.png');
    // With projects at work on top, taller than the list, a prompt leads the open cards under them: its card comes into view.
    // The Working section needs working grouping, off by default.
    await page.click(id('grouping-options'));
    await page.click(`${id('grouping-options-menu')} [data-value=working]`);
    await page.click(id('grouping-options'));
    // Conversation 5 and 7 to 23, named in the page: a test value never becomes code there.
    const busy = `[5, ...Array.from({ length: 17 }, (_, i) => i + 7)].map(i => 'Conversation ' + i)`;
    await page.evaluate(`(() => {
      const s = ${state}, busy = ${busy};
      s.threads = s.threads.map(t => busy.includes(t.title) ? {...t, status:'running'} : t.title === 'Conversation 6' ? {...t, lastUserMessageAt:Date.now() + 2000000} : t);
    })()`);
    await page.waitFor(`document.querySelector('${id('working-projects')} ${id('project')}') && document.querySelector('${id('project')}:not(${id('working-projects')} *)')?.dataset.projectId !== ${state}.openThread.projectId`);
    await page.evaluate(`document.querySelector('${id('sidebar')} .scroll').scrollTop = 500`);
    await page.waitFor(`document.querySelector('${id('sidebar')} .scroll').scrollTop >= 400`);
    await page.evaluate(`(() => { const s = ${state}; s.threads = s.threads.map(t => t.id === s.openThread.id ? {...t, lastUserMessageAt:Date.now() + 3000000} : t); })()`);
    const leader = `document.querySelector('${id('project')}:not(${id('working-projects')} *)')`;
    await page.waitFor(`${leader}?.dataset.projectId === ${state}.openThread.projectId`);
    await page.waitFor(`(() => {
      const box = document.querySelector('${id('sidebar')} .scroll').getBoundingClientRect(), card = ${leader}.getBoundingClientRect();
      return card.top >= box.top - 1 && card.bottom <= box.bottom + 1;
    })()`);
    await page.evaluate(`(() => { const s = ${state}, busy = ${busy}; s.threads = s.threads.map(t => busy.includes(t.title) ? {...t, status:'idle'} : t); })()`);
    await page.waitFor(`!document.querySelector('${id('working-projects')}')`);
    await page.evaluate(`${state}.archive(${state}.openThread.id)`);
    await page.waitFor(`${state}.draft`);
    expect(await page.evaluate(`document.querySelector('${id('project')}').dataset.projectId === ${state}.draft.projectId`)).toBe(false);
    expect(await page.evaluate(`${state}.openThread`)).toBeNull();
    expect(page.errors()).toEqual([]);
  } finally { await page.close(); }
}, 40_000);

test('a conversation on its way stays quiet for its first moments, then shows its outline', async () => {
  const page = await BrowserPage.launch({ url, windowSize: { width: 1280, height: 900 } });
  try {
    await page.waitFor(`${state}?.connection === 'ready' && document.querySelector('${id('thread-row')}')`);
    await page.evaluate(`(async () => {
      const { client } = ${state}, call = client.call.bind(client);
      client.call = async (method, ...asked) => { if (method === 'threads.get') await new Promise(done => setTimeout(done, 600)); return call(method, ...asked); };
      // How long the outline stood there unseen, then the frames that drew it.
      window.quiet = 0; window.drawn = 0;
      let since = null;
      const look = () => {
        const outline = document.querySelector('${id('thread-loading')}');
        if (outline) {
          since ??= performance.now();
          if (outline.checkVisibility({ visibilityProperty: true })) drawn++;
          else quiet = performance.now() - since;
        }
        requestAnimationFrame(look);
      };
      look();
      // Nothing reads an archived conversation ahead.
      const next = (await call('threads.list', { includeArchived: true })).find(thread => thread.archived && thread.projectId);
      void globalThis.__boiteTest.workspace.select(${state}, next.id);
    })()`);
    await page.waitFor(`drawn > 0 && !document.querySelector('${id('thread-loading')}')`);
    expect(await page.evaluate<number>('quiet')).toBeGreaterThan(100);
  } finally { await page.close(); }
}, 30_000);
