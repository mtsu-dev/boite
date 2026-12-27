import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { deflateSync } from 'node:zlib';
import { expect, test } from 'bun:test';
import { VIEW_BLEED } from '../../packages/contracts/src/index.ts';
import { connect } from '../../packages/core/src/client.ts';
import { VIEW_EXAMPLE } from '../../packages/core/src/view-example.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing, pairingUrlOf, startCore } from './lib/core.ts';
import { mobileAction } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const SHOTS = join(import.meta.dir, '.artifacts');
const READY = 'document.querySelector("[data-testid=inline-view]")?.dataset.ready === "true"';
// A headless browser reports the pointer of the machine it runs on, a mouse on one runner and none on another: each run is told which it has.
const DESKTOP_POINTER = '--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4';
const PHONE_POINTER = '--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2';

test('a view published during a turn is drawn at the end of the finished answer, on desktop and paired phone', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Physics notes' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    mkdirSync(join(core.dataDir, '.boite', 'views'), { recursive: true });
    // The page `boite view example` prints: what an agent starts from is what is drawn and captured here.
    writeFileSync(join(core.dataDir, '.boite', 'views', 'pendulum.html'), VIEW_EXAMPLE);
    for (const mobile of [false, true]) {
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default', title: 'How a pendulum swings' });
      page = await BrowserPage.launch({ url: mobile ? await mintPairing(core) : pairingUrlOf(core), windowSize: { width: 1280, height: 900 }, args: [mobile ? PHONE_POINTER : DESKTOP_POINTER] });
      if (mobile) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      if (mobile) await mobileAction(page, 'mobile-conversations');
      await page.click(mobile ? `[data-testid="mobile-thread-${thread.id}"]` : `[data-thread-id="${thread.id}"]`);
      await client.call('turns.start', { threadId: thread.id, prompt: 'A pendulum trades height for speed and back.\n\n[permission]Its period depends on its length, not on how far it swings: drag the sliders to see it.' });
      await page.waitFor('document.querySelector("[data-testid=permission-card]")');

      // Published in the middle of the turn, the way an agent runs `boite view` before its final text.
      const published = await client.call('artifacts.view', { threadId: thread.id, path: '.boite/views/pendulum.html' });
      const part = published.message.parts[0]!;
      expect(part).toMatchObject({ type: 'artifact', view: { title: 'Pendulum', source: '.boite/views/pendulum.html' } });
      // The example is the kit used as intended: nothing to advise.
      expect(published.advice).toEqual([]);
      // While the answer is still being written the thread ends on it, not on the page.
      await page.waitFor('document.querySelector("[data-testid=permission-card]")');
      expect(await page.evaluate('document.querySelector("[data-testid=inline-view]") === null && document.querySelector("[data-testid=chat-file]") === null')).toBe(true);

      const [permission] = await client.call('permissions.list', { threadId: thread.id });
      await client.call('permissions.answer', { requestId: permission!.id, decision: 'allow' });
      await page.waitFor(READY);
      const order = await page.evaluate<{ last: boolean; before: string }>(`(() => {
        const messages = Array.from(document.querySelectorAll('[data-testid=message]'));
        return { last: !!messages.at(-1)?.querySelector('[data-testid=inline-view]'), before: messages.at(-2)?.textContent ?? '' };
      })()`);
      expect(order.last).toBe(true);
      expect(order.before).toContain('Its period depends on its length');
      // Publishing did not cut the answer in two: one prompt, one answer, one page.
      const snapshot = await client.call('threads.get', { threadId: thread.id });
      expect(snapshot.turns.at(-1)?.status).toBe('done');
      expect(snapshot.messages.map(message => message.role)).toEqual(['user', 'assistant', 'assistant']);
      expect(snapshot.messages.some(message => message.id === published.message.id)).toBe(true);

      // The frame takes the page's own height: nothing scrolls inside it, nothing is wider than the screen.
      await page.waitFor(`(() => { const box = document.querySelector('[data-testid=inline-view-stage]'); const frame = box?.querySelector('iframe'); return !!frame && Math.abs(frame.getBoundingClientRect().height - parseFloat(box.style.height)) < 1 && parseFloat(box.style.height) > 150; })()`);
      // The app's own faces are read once and handed to the page, which can fetch nothing.
      await page.waitFor('performance.getEntriesByType("resource").filter(entry => entry.initiatorType === "fetch" && /\\/fonts\\/(Inter-latin|GeistMono)/.test(entry.name)).length >= 2');
      // On a desktop the actions wait for the pointer; on a phone they sit under the page, clear of it.
      const tools = await page.evaluate<{ opacity: string; below: boolean }>(`(() => {
        const tools = document.querySelector('[data-testid=inline-view] .tools');
        const stage = document.querySelector('[data-testid=inline-view-stage]');
        return { opacity: getComputedStyle(tools).opacity, below: tools.getBoundingClientRect().top >= stage.getBoundingClientRect().bottom - ${VIEW_BLEED} - 1 };
      })()`);
      expect(tools).toEqual(mobile ? { opacity: '1', below: true } : { opacity: '0', below: false });
      // The frame reaches past the column by the bleed on each side, so a border or a shadow on the page's edge is never cut by it.
      const edges = await page.evaluate<{ left: number; right: number }>(`(() => {
        const column = document.querySelector('[data-testid=inline-view]').getBoundingClientRect();
        const frame = document.querySelector('[data-testid=inline-view] iframe').getBoundingClientRect();
        return { left: column.left - frame.left, right: frame.right - column.right };
      })()`);
      expect(edges.left).toBeCloseTo(VIEW_BLEED, 1);
      expect(edges.right).toBeCloseTo(VIEW_BLEED, 1);
      expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
      expect(await page.evaluate('document.querySelector("[data-testid=inline-view] iframe").getAttribute("sandbox")')).toBe('allow-scripts');
      expect(await page.evaluate('document.querySelector("[data-testid=timeline]").textContent.includes("pendulum.html")')).toBe(false);
      await page.evaluate('document.querySelector("[data-testid=inline-view]").scrollIntoView({ block: "center" })');
      await page.settleAnimations();
      await Bun.sleep(400);
      await page.screenshot(join(SHOTS, `inline-view-${mobile ? 'phone' : 'desktop'}.png`));

      if (!mobile) {
        // The page follows the app's theme without being loaded again.
        const address = await page.evaluate<string>('document.querySelector("[data-testid=inline-view] iframe").src');
        const before = await page.evaluate<string>('document.documentElement.dataset.theme ?? "dark"');
        const other = before === 'light' ? 'dark' : 'light';
        await page.evaluate(`document.documentElement.dataset.theme = ${JSON.stringify(other)}`);
        await page.waitFor(`document.querySelector("[data-testid=inline-view] iframe").style.colorScheme === ${JSON.stringify(other)}`);
        await Bun.sleep(400);
        expect(await page.evaluate<string>('document.querySelector("[data-testid=inline-view] iframe").src')).toBe(address);
        await page.screenshot(join(SHOTS, `inline-view-desktop-${other}.png`));
        await page.evaluate(`document.documentElement.dataset.theme = ${JSON.stringify(before)}`);

        await page.click('[data-testid=inline-view-expand]');
        await page.waitFor('document.querySelector("[data-testid=inline-view] .stage").matches(":popover-open")');
        expect(await page.evaluate<string>('document.querySelector("[data-testid=inline-view] iframe").src')).toBe(address);
        await Bun.sleep(300);
        await page.screenshot(join(SHOTS, 'inline-view-desktop-full.png'));
        await page.click('[data-testid=inline-view-collapse]');
        await page.waitFor('!document.querySelector("[data-testid=inline-view] .stage").matches(":popover-open")');

        // Escape leaves full screen even after a click in the page took the keyboard into its frame.
        await page.click('[data-testid=inline-view-expand]');
        await page.waitFor('document.querySelector("[data-testid=inline-view] .stage").matches(":popover-open")');
        // The toggle event updates the controls and frame size after :popover-open changes.
        await page.waitFor('document.querySelector("[data-testid=inline-view-collapse]")');
        const inside = await page.evaluate<{ x: number; y: number }>('(() => { const r = document.querySelector("[data-testid=inline-view] iframe").getBoundingClientRect(); return { x: r.left + 8, y: r.bottom - 8 }; })()');
        for (const type of ['mousePressed', 'mouseReleased'] as const) await page.send('Input.dispatchMouseEvent', { type, ...inside, button: 'left', clickCount: 1 });
        await page.waitFor('document.activeElement === document.querySelector("[data-testid=inline-view] iframe")');
        for (const type of ['rawKeyDown', 'keyUp'] as const) await page.send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
        await page.waitFor('!document.querySelector("[data-testid=inline-view] .stage").matches(":popover-open")', 5_000);

        // Play again loads the page afresh, on an address of its own.
        await page.click('[data-testid=inline-view-replay]');
        await page.waitFor(`${READY} && document.querySelector("[data-testid=inline-view] iframe").src.split("#")[0] !== ${JSON.stringify(address.split('#')[0])}`);
      }

      await page.reload();
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      if (mobile) {
        // The phone briefly shows the list before restoring the conversation over it.
        await page.waitFor('document.querySelector("[data-testid=mobile-back]")');
        await mobileAction(page, 'mobile-conversations');
      }
      await page.click(mobile ? `[data-testid="mobile-thread-${thread.id}"]` : `[data-thread-id="${thread.id}"]`);
      await page.waitFor(READY);
      expect(await page.evaluate('!!Array.from(document.querySelectorAll("[data-testid=message]")).at(-1)?.querySelector("[data-testid=inline-view]")')).toBe(true);
      expect(page.errors()).toEqual([]);
      await page.close(); page = undefined;
    }
  } finally { await page?.close(); client.close(); await core.stop(); }
}, 120_000);

test('a view the answer places is drawn between the paragraphs around it, on desktop and paired phone', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Physics notes' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    mkdirSync(join(core.dataDir, '.boite', 'views'), { recursive: true });
    writeFileSync(join(core.dataDir, '.boite', 'views', 'pendulum.html'), VIEW_EXAMPLE);
    const answer = [
      'A pendulum trades height for speed and back, twice per swing.',
      '[permission]Its period depends on its length and on gravity, not on how far it swings, as long as the swing stays small. Drag the sliders: a longer string slows it, a wider swing barely changes it.',
      '![Pendulum](.boite/views/pendulum.html)',
      'This is why a pendulum clock keeps time while its swing slowly dies down. Past about 20 degrees the period starts to grow, and clockmakers keep the swing small for that reason.',
    ].join('\n\n');
    for (const mobile of [false, true]) {
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default', title: 'How a pendulum swings' });
      page = await BrowserPage.launch({ url: mobile ? await mintPairing(core) : pairingUrlOf(core), windowSize: { width: 1280, height: 900 }, args: [mobile ? PHONE_POINTER : DESKTOP_POINTER] });
      if (mobile) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      if (mobile) await mobileAction(page, 'mobile-conversations');
      await page.click(mobile ? `[data-testid="mobile-thread-${thread.id}"]` : `[data-thread-id="${thread.id}"]`);
      await client.call('turns.start', { threadId: thread.id, prompt: answer });
      await page.waitFor('document.querySelector("[data-testid=permission-card]")');
      // Published before the final text, the way an agent runs `boite view` and then writes the line that places it.
      await client.call('artifacts.view', { threadId: thread.id, path: '.boite/views/pendulum.html' });
      const [permission] = await client.call('permissions.list', { threadId: thread.id });
      await client.call('permissions.answer', { requestId: permission!.id, decision: 'allow' });
      await page.waitFor(`${READY} && Array.from(document.querySelectorAll("[data-testid=message]")).at(-1)?.textContent.includes("clockmakers")`);
      expect((await client.call('threads.get', { threadId: thread.id })).messages.map(message => message.role)).toEqual(['user', 'assistant', 'assistant']);

      // The page sits inside the answer, between the paragraph it explains and the one after it, and nothing trails the answer.
      const layout = await page.evaluate<{ order: string[]; inLast: boolean; link: boolean; view: number; text: number; column: number }>(`(() => {
        const answer = Array.from(document.querySelectorAll('[data-testid=message]')).at(-1);
        const flow = answer.querySelector('[data-testid=inline-view]').closest('.flow');
        const pieces = Array.from(flow.children).map(node => node.dataset.testid === 'inline-view' ? 'page' : node.textContent.includes('clockmakers') ? 'after' : node.textContent.includes('sliders') ? 'before' : 'other');
        return {
          order: pieces,
          inLast: !!answer.querySelector('[data-testid=inline-view]'),
          link: answer.textContent.includes('pendulum.html'),
          view: answer.querySelector('[data-testid=inline-view]').getBoundingClientRect().width,
          text: Math.max(...Array.from(flow.querySelectorAll('[data-testid=text-run]')).map(run => run.getBoundingClientRect().width)),
          column: answer.querySelector('.parts').getBoundingClientRect().width,
        };
      })()`);
      expect(layout.order).toEqual(['before', 'page', 'after']);
      expect(layout.inLast).toBe(true);
      expect(layout.link).toBe(false);
      // The page takes the whole column, the text keeps its reading measure.
      expect(layout.view).toBeGreaterThan(layout.column - 12);
      expect(layout.text).toBeLessThanOrEqual(layout.view);
      expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
      await page.evaluate('document.querySelector("[data-testid=inline-view]").scrollIntoView({ block: "center" })');
      await page.settleAnimations();
      await Bun.sleep(400);
      await page.screenshot(join(SHOTS, `inline-view-placed-${mobile ? 'phone' : 'desktop'}.png`));
      expect(page.errors()).toEqual([]);
      await page.close(); page = undefined;
    }
  } finally { await page?.close(); client.close(); await core.stop(); }
}, 120_000);

/** A real PNG `width` by `height`: a dusk sky over a dark ridge, so a capture shows a picture, not noise. */
function landscape(width: number, height: number): Buffer {
  const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (data: Buffer) => {
    let c = 0xffffffff;
    for (const byte of data) c = table[(c ^ byte) & 0xff]! ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type: string, data: Buffer) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length, 0);
    head.write(type, 4, 'ascii');
    const sum = Buffer.alloc(4);
    sum.writeUInt32BE(crc(Buffer.concat([head.subarray(4), data])), 0);
    return Buffer.concat([head, data, sum]);
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header[8] = 8;
  header[9] = 2;
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const ridge = height * (0.62 + 0.08 * Math.sin(x / width * 7) + 0.04 * Math.sin(x / width * 23));
      const sky = y / height;
      const sun = Math.max(0, 1 - Math.hypot(x - width * 0.7, y - height * 0.42) / (height * 0.12));
      const at = y * (width * 3 + 1) + 1 + x * 3;
      const ground = y > ridge;
      raw[at] = ground ? 28 : Math.min(255, 60 + 170 * sky + 200 * sun);
      raw[at + 1] = ground ? 24 : Math.min(255, 40 + 90 * sky + 170 * sun);
      raw[at + 2] = ground ? 40 : Math.min(255, 120 - 40 * sky + 80 * sun);
    }
  }
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

test('a file the answer places is drawn under the paragraph it illustrates with its caption, on desktop and paired phone', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Trail photos' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    mkdirSync(join(core.dataDir, 'captures'), { recursive: true });
    writeFileSync(join(core.dataDir, 'captures', 'ridge.png'), landscape(480, 270));
    writeFileSync(join(core.dataDir, 'captures', 'export.log'), 'exported 1 picture\n');
    const answer = [
      'The export now keeps the colours of the evening shots.',
      '[permission]Here is the ridge at dusk after the fix: the sky keeps its orange and the ground stays dark instead of turning grey.',
      '![The ridge at dusk, exported after the fix](captures/ridge.png)',
      'The same settings apply to every picture of the trail, so the rest of the album needs no second pass.',
    ].join('\n\n');
    for (const mobile of [false, true]) {
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, permissionMode: 'default', title: 'Evening export colours' });
      page = await BrowserPage.launch({ url: mobile ? await mintPairing(core) : pairingUrlOf(core), windowSize: { width: 1280, height: 900 }, args: [mobile ? PHONE_POINTER : DESKTOP_POINTER] });
      if (mobile) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      if (mobile) await mobileAction(page, 'mobile-conversations');
      await page.click(mobile ? `[data-testid="mobile-thread-${thread.id}"]` : `[data-thread-id="${thread.id}"]`);
      await client.call('turns.start', { threadId: thread.id, prompt: answer });
      await page.waitFor('document.querySelector("[data-testid=permission-card]")');
      // Attached before the final text, the way an agent runs `boite attach` and then writes the line that places it.
      const picture = await client.call('artifacts.publish', { threadId: thread.id, path: join(core.dataDir, 'captures', 'ridge.png') });
      expect(picture.parts[0]).toMatchObject({ type: 'file', source: 'captures/ridge.png' });
      await client.call('artifacts.publish', { threadId: thread.id, path: join(core.dataDir, 'captures', 'export.log') });
      const [permission] = await client.call('permissions.list', { threadId: thread.id });
      await client.call('permissions.answer', { requestId: permission!.id, decision: 'allow' });
      await page.waitFor('document.querySelector("[data-testid=placed-file] img") && Array.from(document.querySelectorAll("[data-testid=message]")).some(node => node.textContent.includes("second pass"))');
      // Once the turn ends, the log it never names moves under the answer.
      await page.waitFor(`(() => {
        const answer = document.querySelector('[data-testid=placed-file]').closest('[data-testid=message]');
        const log = Array.from(document.querySelectorAll('[data-testid=chat-file]')).find(card => card.textContent.includes('export.log'));
        return !!log && !!(answer.compareDocumentPosition(log) & Node.DOCUMENT_POSITION_FOLLOWING);
      })()`);

      // The picture sits between the paragraph it illustrates and the next one; the log it never names follows the answer.
      const layout = await page.evaluate<{ order: string[]; caption: string; link: boolean; after: boolean; column: boolean }>(`(() => {
        const placed = document.querySelector('[data-testid=placed-file]');
        const answer = placed.closest('[data-testid=message]');
        const flow = placed.closest('.flow');
        const log = Array.from(document.querySelectorAll('[data-testid=chat-file]')).find(card => card.textContent.includes('export.log'));
        return {
          order: Array.from(flow.children).map(node => node.dataset.testid === 'placed-file' ? 'picture' : node.textContent.includes('second pass') ? 'after' : node.textContent.includes('ridge at dusk after') ? 'before' : 'other'),
          caption: placed.querySelector('[data-testid=placed-file-caption]')?.textContent ?? '',
          link: Array.from(answer.querySelectorAll('[data-testid=text-run]')).some(run => run.textContent.includes('ridge.png')),
          after: !!(answer.compareDocumentPosition(log) & Node.DOCUMENT_POSITION_FOLLOWING),
          column: placed.getBoundingClientRect().width === flow.getBoundingClientRect().width,
        };
      })()`);
      // Shrunk to its card, it left a sound's player as short as the file's name.
      expect(layout.column).toBe(true);
      expect(layout.order).toEqual(['before', 'picture', 'after']);
      expect(layout.caption).toBe('The ridge at dusk, exported after the fix');
      expect(layout.link).toBe(false);
      expect(layout.after).toBe(true);
      expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
      await page.evaluate('document.querySelector("[data-testid=placed-file]").scrollIntoView({ block: "center" })');
      await page.settleAnimations();
      await Bun.sleep(400);
      await page.screenshot(join(SHOTS, `placed-file-${mobile ? 'phone' : 'desktop'}.png`));
      expect(page.errors()).toEqual([]);
      await page.close(); page = undefined;
    }
  } finally { await page?.close(); client.close(); await core.stop(); }
}, 120_000);

test('a view and a view block from another machine load under the shell content security policy', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Remote views' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'A view from a remote machine' });
    writeFileSync(join(core.dataDir, 'pendulum.html'), VIEW_EXAMPLE);
    await client.call('threads.subscribe', { threadId: thread.id });
    const done = client.next('turn.finished');
    // A block's page is asked of the machine that owns the conversation and served like a published one.
    await client.call('turns.start', { threadId: thread.id, prompt: 'Here is the pendulum.\n\n```view\n<div class="card">Drawn by the machine</div>\n```' });
    await done;
    await client.call('artifacts.view', { threadId: thread.id, path: 'pendulum.html' });
    page = await BrowserPage.launch({ url: pairingUrlOf(core), windowSize: { width: 1280, height: 900 } });
    await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
    // A different hostname gives the real core a remote origin without leaving loopback.
    const remote = core.url.replace('127.0.0.1', 'localhost');
    await page.evaluate(`localStorage.removeItem('boite.envs'); localStorage.setItem('boite.theme', 'dark'); localStorage.setItem('boite.core', ${JSON.stringify(JSON.stringify({ url: remote, token: core.token }))})`);
    await page.navigate(core.url);
    await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
    const config = JSON.parse(readFileSync(join(import.meta.dir, '../../apps/shell/src-tauri/tauri.conf.json'), 'utf8'));
    await page.evaluate(`(() => {
      window.__policyViolations = [];
      document.addEventListener('securitypolicyviolation', event => window.__policyViolations.push(event.effectiveDirective));
      const policy = document.createElement('meta');
      policy.httpEquiv = 'Content-Security-Policy';
      policy.content = ${JSON.stringify(config.app.security.csp)};
      document.head.append(policy);
    })()`);
    await page.click(`[data-thread-id="${thread.id}"]`);
    await page.waitFor(`${READY} && document.querySelector(".md-view.md-drawn [data-testid=view-block-frame]")?.dataset.ready === ""`);
    expect(await page.evaluate('window.__policyViolations')).toEqual([]);
    expect(new URL(await page.evaluate<string>('document.querySelector("[data-testid=inline-view] iframe").src')).origin).toBe(remote);
    const block = new URL(await page.evaluate<string>('document.querySelector("[data-testid=view-block-frame]").src'));
    expect(`${block.origin}${block.pathname.replace(/[^/]+$/, '')}`).toBe(`${remote}/view/`);
    expect(await page.evaluate('document.querySelector(".md-view pre").checkVisibility()')).toBe(false);
    expect(page.errors()).toEqual([]);
  } finally { await page?.close(); client.close(); await core.stop(); }
}, 90_000);
