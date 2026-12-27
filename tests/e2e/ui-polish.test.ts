import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui.ts';

// Pixel defects of the 2026-10-20 polish pass, each read from the layout the
// browser drew: jsdom lays nothing out.
let server: { close(): Promise<void> };
let page: BrowserPage;
let base: string;
const id = (name: string) => `[data-testid="${name}"]`;

async function onStore(code: string) {
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(async ({ store }) => { ${code} })`);
}

async function size(width: number, height: number, mobile = false) {
  await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
}

async function capture(name: string) {
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}

beforeAll(async () => {
  const port = await freePort();
  server = await startDevUi(port);
  base = `http://127.0.0.1:${port}/?fake=1&open=recent`;
  page = await BrowserPage.launch({ url: base, windowSize: { width: 1440, height: 900 } });
  await page.waitFor(`document.querySelector('${id('composer-effort')}')`, 40_000);
}, 90_000);

afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('Windows caption buttons keep their full hit areas beside the resize handles', async () => {
  const result = await page.evaluate<{ blocked: string[]; reachable: number; captions: number }>(`(async () => {
    const { mockIPC, mockWindows, clearMocks } = await import('/node_modules/@tauri-apps/api/mocks.js');
    const { mount, unmount } = await import('/node_modules/svelte/src/index-client.js');
    const { default: TitleBar } = await import('/src/components/TitleBar.svelte');
    const { Store } = await import('/src/lib/store.svelte.ts');
    const userAgent = Object.getOwnPropertyDescriptor(navigator, 'userAgent');
    const platform = Object.getOwnPropertyDescriptor(navigator, 'platform');
    Object.defineProperty(navigator, 'userAgent', { configurable: true, value: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' });
    Object.defineProperty(navigator, 'platform', { configurable: true, value: 'Win32' });
    mockWindows('main');
    mockIPC(() => false, { shouldMockEvents: true });
    const host = document.createElement('div');
    host.style.cssText = 'position:fixed;inset:0;z-index:20000;background:var(--color-background)';
    document.body.append(host);
    const component = mount(TitleBar, { target: host, props: { store: new Store() } });
    try {
      for (let attempt = 0; attempt < 100 && host.querySelectorAll('[data-resize-direction]').length !== 8; attempt++)
        await new Promise(resolve => setTimeout(resolve, 20));
      const blocked = [];
      for (const button of host.querySelectorAll('[data-testid=titlebar-controls] button')) {
        const r = button.getBoundingClientRect();
        for (const x of [r.left + 1, (r.left + r.right) / 2, r.right - 1]) {
          for (const y of [r.top + 1, (r.top + r.bottom) / 2, r.bottom - 1]) {
            if (document.elementFromPoint(x, y)?.closest('button') !== button)
              blocked.push(button.getAttribute('aria-label') + ' at ' + x + ',' + y);
          }
        }
      }
      let reachable = 0;
      for (const handle of host.querySelectorAll('[data-resize-direction]')) {
        const r = handle.getBoundingClientRect();
        if (document.elementFromPoint((r.left+r.right)/2, (r.top+r.bottom)/2) === handle) reachable++;
      }
      return { blocked, reachable, captions: host.querySelectorAll('[data-testid=titlebar-controls] button').length };
    } finally {
      await unmount(component);
      host.remove();
      clearMocks();
      for (const [key, descriptor] of [['userAgent', userAgent], ['platform', platform]]) {
        if (descriptor) Object.defineProperty(navigator, key, descriptor);
        else delete navigator[key];
      }
    }
  })()`);
  expect(result.blocked).toEqual([]);
  expect(result.captions).toBe(3);
  expect(result.reachable).toBe(8);
}, 30_000);

// Each test names its budget: a cold dev server on a loaded Windows runner
// transformed the launcher past bun's 5 s default (E2E 3/3, 2026-10-21).

test('a composer the side panel narrows keeps its send button on the row of the chips', async () => {
  await size(1024, 700);
  // The panel drawn wider than its default, as its handle does: the composer beside it falls under 480 px.
  // The list is folded by hand: opening the panel no longer folds it, and beside an open list a 1024 px window lays the panel over the chat.
  await onStore(`store.sidebarCollapsed = true; store.panel.closeAll(); store.panel.open('files'); (await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = 480;`);
  await page.waitFor(`document.querySelector('${id('composer')}').getBoundingClientRect().width < 480`);
  await capture('polish-composer-narrow.png');
  const narrow = await page.evaluate<{ send: number; effort: number; chips: boolean }>(`(() => {
    const bottom = (selector) => document.querySelector(selector).getBoundingClientRect().bottom;
    return {
      send: bottom('${id('composer-send')}'),
      effort: bottom('${id('composer-effort')}'),
      chips: (() => { const row = document.querySelector('${id('composer-effort')}').closest('.chips'); return row.scrollWidth <= row.clientWidth; })(),
    };
  })()`);
  // Wrapped, the tools sat centred on two rows of chips, half a row above the last one.
  expect(Math.abs(narrow.send - narrow.effort)).toBeLessThanOrEqual(1);
  // The chips keep their words while they fit, and never overflow their row (lib/chip-words.ts).
  expect(narrow.chips).toBe(true);

  await size(1440, 900);
  await onStore(`store.sidebarCollapsed = false; store.panel.closeAll(); store.panel.hide(); (await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = 360;`);
  await page.waitFor(`document.querySelector('${id('composer')}').getBoundingClientRect().width > 600`);
  const wide = await page.evaluate<{ picker: number; send: number; label: string }>(`(() => {
    const top = (selector) => document.querySelector(selector).getBoundingClientRect().top;
    return {
      picker: top('${id('composer-picker')}'),
      send: top('${id('composer-send')}'),
      label: getComputedStyle(document.querySelector('${id('composer-effort')} .ui-label')).display,
    };
  })()`);
  expect(Math.abs(wide.picker - wide.send)).toBeLessThanOrEqual(1);
  expect(wide.label).not.toBe('none');
}, 30_000);

test('a narrow desktop composer drops the effort and mode words only when the row cannot hold them', async () => {
  await size(1024, 700);
  await onStore(`store.sidebarCollapsed = true; store.panel.closeAll(); store.panel.open('files');`);
  const read = `(() => {
    const chips = document.querySelector('${id('composer')} .chips');
    const label = (testid) => getComputedStyle(document.querySelector(\`[data-testid="\${testid}"] .ui-label\`)).display;
    const cut = () => chips.scrollWidth > chips.clientWidth || [...chips.querySelectorAll('.picker > .trigger > .label')].some(node => { const range = document.createRange(); range.selectNodeContents(node); return node.scrollWidth > node.clientWidth || range.getBoundingClientRect().width > node.getBoundingClientRect().width + 0.01; });
    const tight = chips.classList.contains('tight');
    // The words measured shown, in the same frame, the way the row reads them.
    chips.classList.remove('tight');
    const overflows = cut();
    chips.classList.toggle('tight', tight);
    return { width: Math.round(document.querySelector('${id('composer')}').getBoundingClientRect().width), effort: label('composer-effort'), mode: label('composer-mode'), overflows };
  })()`;
  const settle = async () => { await page.settleAnimations(); await new Promise(resolve => setTimeout(resolve, 100)); };
  const seen: { width: number; effort: string; mode: string; overflows: boolean }[] = [];
  for (const panel of [360, 440, 480, 520]) {
    await onStore(`(await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = ${panel};`);
    await settle();
    seen.push(await page.evaluate<(typeof seen)[number]>(read));
  }
  // Words shown only where they fit, hidden only where they would not.
  for (const row of seen) expect({ ...row, shown: row.effort !== 'none' && row.mode !== 'none' }).toEqual({ ...row, shown: !row.overflows });
  // The row under 520 px gains room (here the context ring leaves it): the words come back, where before any composer under 520 px lost them.
  await onStore(`(await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = 440;`);
  await settle();
  await page.evaluate(`(() => { const ring = document.querySelector('${id('composer')} .context-control'); window.__ring = [ring, ring.parentNode, ring.nextSibling]; ring.remove(); })()`);
  await settle();
  const roomy = await page.evaluate<{ width: number; effort: string; mode: string; overflows: boolean }>(read);
  await capture('polish-composer-words.png');
  await page.evaluate(`(() => { const [ring, parent, next] = window.__ring; parent.insertBefore(ring, next); })()`);
  expect(roomy.width).toBeLessThan(520);
  expect(roomy).toEqual({ ...roomy, effort: 'block', mode: 'block', overflows: false });
  await onStore(`store.sidebarCollapsed = false; store.panel.closeAll(); store.panel.hide(); (await import('/src/lib/right-panel.svelte.ts')).rightPanel.width = 360;`);
}, 30_000);

test('panel tabs centre their icons beside the active label and fade the end that hides a tab', async () => {
  await size(1180, 800);
  // Four files join the five places to fill the strip.
  await onStore(`store.panel.closeAll(); for (const kind of ['agents', 'messages', 'files', 'changes', 'tasks']) store.panel.open(kind); for (const path of ['src/a.ts', 'src/b.ts', 'src/c.ts', 'src/d.ts']) store.panel.openFile(path);`);
  await page.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 9`);
  await page.settleAnimations();
  // One more on a strip that already overflows, the way the "+" menu adds them.
  await page.waitFor(`document.querySelector('${id('panel-tabs')}').scrollWidth > document.querySelector('${id('panel-tabs')}').clientWidth`);
  await onStore(`store.panel.open('trace');`);
  await page.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 10`);
  const offsets = await page.evaluate<number[]>(`[...document.querySelectorAll('${id('panel-tab')}')].flatMap((tab) => {
    const icon = tab.querySelector('.glyph svg').getBoundingClientRect();
    const box = tab.getBoundingClientRect();
    const dy = (icon.top + icon.bottom - box.top - box.bottom) / 2;
    return tab.getAttribute('aria-selected') === 'true' ? [dy] : [dy, (icon.left + icon.right - box.left - box.right) / 2];
  })`);
  // An inline span set the icon on the text's baseline, 2.5 px above the centre.
  for (const offset of offsets) expect(Math.abs(offset)).toBeLessThanOrEqual(1);
  // The active glyph leads a visible name and its close button, even when the row scrolls.
  expect(await page.evaluate(`(() => {
    const tab = document.querySelector('${id('panel-tab')}[aria-selected="true"]');
    const icon = tab.querySelector('.glyph svg').getBoundingClientRect();
    const name = tab.querySelector('.name').getBoundingClientRect();
    const close = tab.querySelector('${id('panel-tab-close')}').getBoundingClientRect();
    return name.width > 0 && icon.right <= name.left && name.right <= close.left && close.right <= tab.getBoundingClientRect().right;
  })()`)).toBe(true);
  // The tab just opened is the active one, and once the strip's smooth scroll
  // ends no fade lies over it: it stood 6 px short of the end, under the fade.
  await page.waitFor(`(() => {
    const tabs = document.querySelector('${id('panel-tabs')}');
    const strip = tabs.getBoundingClientRect();
    const active = document.querySelector('${id('panel-tab')}[aria-selected="true"]').getBoundingClientRect();
    return active.right <= strip.right + 0.5 && (!tabs.classList.contains('hidden-end') || strip.right - active.right >= 24);
  })()`, 3_000);

  const edges = async () => page.evaluate<{ start: boolean; end: boolean; mask: string; left: boolean; right: boolean }>(`(() => {
    const tabs = document.querySelector('${id('panel-tabs')}');
    const chevrons = [...document.querySelectorAll('${id('panel-titlebar')} .chev')];
    return {
      start: tabs.classList.contains('hidden-start'),
      end: tabs.classList.contains('hidden-end'),
      mask: getComputedStyle(tabs).maskImage,
      left: chevrons[0]?.disabled === false,
      right: chevrons[1]?.disabled === false,
    };
  })()`);
  await page.evaluate(`(() => { const tabs = document.querySelector('${id('panel-tabs')}'); tabs.style.scrollBehavior = 'auto'; tabs.scrollLeft = 0; })()`);
  await page.waitFor(`document.querySelector('${id('panel-tabs')}').classList.contains('hidden-end')`);
  const first = await edges();
  expect(first).toMatchObject({ start: false, end: true, left: false, right: true });
  expect(first.mask).toContain('gradient');
  await page.evaluate(`(() => { const tabs = document.querySelector('${id('panel-tabs')}'); tabs.scrollLeft = tabs.scrollWidth; })()`);
  await page.waitFor(`document.querySelector('${id('panel-tabs')}').classList.contains('hidden-start')`);
  expect(await edges()).toMatchObject({ start: true, end: false, left: true, right: false });
  await capture('polish-panel-tabs.png');

  // Closed by its X, the panel hands the keys to the toggle that opens it again, not to the page.
  await page.click(id('panel-close'));
  await page.waitFor(`document.activeElement?.dataset?.testid === 'panel-toggle'`);
}, 30_000);

test('the launcher letters are whole keycaps', async () => {
  // An empty panel that is open is the launcher; closing every tab shuts the
  // panel, which only showed the launcher while its exit animation ran.
  await onStore(`store.panel.closeAll(); store.panel.toggle();`);
  await page.waitFor(`document.querySelector('${id('launch-files')}')`);
  await page.settleAnimations();
  const keys = await page.evaluate<{ height: number; offset: number }[]>(`[...document.querySelectorAll('[data-testid^="launch-"] .kbd')].map((key) => {
    const box = key.getBoundingClientRect(), style = getComputedStyle(key);
    const face = (box.top + parseFloat(style.borderTopWidth) + box.bottom - parseFloat(style.borderBottomWidth)) / 2;
    // The label's own box less its padding is the trimmed cap height of its letters.
    const label = key.querySelector('.ui-label'), lb = label.getBoundingClientRect(), ls = getComputedStyle(label);
    const caps = (lb.top + parseFloat(ls.paddingTop) + lb.bottom - parseFloat(ls.paddingBottom)) / 2;
    return { height: box.height, offset: caps - face };
  })`);
  expect(keys.length).toBeGreaterThan(0);
  // As a trimmed label the cap was 11 px high; as an inline block its letter sat 3 px above the middle.
  for (const key of keys) {
    expect(key.height).toBeGreaterThanOrEqual(18);
    expect(Math.abs(key.offset)).toBeLessThanOrEqual(1);
  }
}, 30_000);

test('a turn footer that wraps leaves no dot at either end of a line', async () => {
  await onStore(`store.panel.closeAll(); store.panel.hide();`);
  for (const width of [330, 390, 470]) {
    await size(width, 760, true);
    await page.waitFor(`document.querySelector('${id('turn-summary')}')`);
    await page.settleAnimations();
    const dots = await page.evaluate<{ drawn: boolean; visible: boolean; withText: boolean; lead: boolean }[]>(`[...document.querySelectorAll('${id('turn-summary')} .dot')].map((dot) => {
      const summary = dot.closest('${id('turn-summary')}');
      const clip = summary.getBoundingClientRect().left + (parseFloat(getComputedStyle(summary).getPropertyValue('--lead')) || 0);
      const box = dot.getBoundingClientRect();
      const line = (el) => Math.round(el.getBoundingClientRect().top + el.getBoundingClientRect().height / 2);
      const text = dot.nextElementSibling;
      const before = [...summary.querySelectorAll('svg, .ui-label, button')].filter((el) => el !== dot && !dot.contains(el) && el.getBoundingClientRect().right <= box.left && Math.abs(line(el) - line(dot)) <= 4);
      return { drawn: dot.getClientRects().length > 0, visible: box.left >= clip - 0.5, withText: !!text && Math.abs(line(text) - line(dot)) <= 4, lead: before.length === 0 };
    })`);
    expect(dots.length).toBeGreaterThan(0);
    // The first of the facts hides its dot, and without a pointer all of them wait behind the "i".
    for (const dot of dots.filter((dot) => dot.drawn)) {
      expect(dot.withText, `${width}px: a dot ended its line`).toBe(true);
      if (dot.visible) expect(dot.lead, `${width}px: a dot started its line`).toBe(false);
    }
  }
  await capture('polish-turn-footer-phone.png');
  await size(1440, 900);
}, 30_000);

test('the subagents count in a Windows window\'s panel strip stays on one line, clear of the caption buttons, with Stop subagents in reach', async () => {
  // Issue 1318: in French on a Windows window with several panels open,
  // "1 au travail, 61 terminés" wrapped one word per line and rose over Minimize;
  // with eight tabs the head then fell to 8 px and hid Stop subagents.
  const windows = await BrowserPage.launch({ url: base, windowSize: { width: 1280, height: 800 }, locale: 'fr' });
  try {
    await windows.send('Emulation.setUserAgentOverride', { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36 Edg/140.0', platform: 'Win32' });
    // The shell's bridge, enough for the window to draw its caption buttons (TitleBar.svelte): no update, a user at the window.
    await windows.send('Page.addScriptToEvaluateOnNewDocument', { source: `
      const answers = {
        app_update_status: { phase: 'idle', currentVersion: '2.0.0', currentChannel: 'stable', channel: 'stable', version: null, notes: null, publishedAt: null, received: 0, total: null, error: null, supported: false },
        user_presence: { idleMs: 0, foreground: true }, 'plugin:window|is_maximized': false, 'plugin:window|is_fullscreen': false
      };
      window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
        invoke: async (command) => answers[command] ?? null,
        transformCallback: () => 1, unregisterCallback: () => {}, convertFileSrc: (path) => path };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
      window.__resizeErrors = [];
      addEventListener('error', (event) => { if (/ResizeObserver/.test(event.message)) window.__resizeErrors.push(event.message); });` });
    await windows.navigate(base);
    await windows.waitFor(`document.querySelector('${id('composer')}') && document.querySelector('${id('titlebar-controls')}')`, 40_000);
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => {
      store.panel.closeAll();
      for (const kind of ['files', 'changes', 'trace', 'tasks', 'messages', 'browser', 'browser', 'agents']) store.panel.open(kind);
    })`);
    // No subagent yet: the surface says so once in its body, with no head (DelegationSurface).
    await windows.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 8 && document.querySelector('${id('delegation-empty')}')`);
    // One subagent at work and 61 finished, under the open conversation: placeholder titles only.
    // Stop subagents is counted, not sent: the fake core holds none of these subagents.
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => {
      const parent = store.openThread, now = Date.now();
      const agents = Array.from({ length: 62 }, (_, i) => ({
        thread: { ...parent, messages: undefined, id: 'sub-' + i, title: 'Subagent ' + (i + 1), parentThreadId: parent.id, status: i === 0 ? 'running' : 'idle', createdAt: now - 60_000 * (i + 1) },
        // A finished one's last turn ended done: one with none reads stopped (the head counts them apart).
        profileId: 'review', task: 'Task ' + (i + 1), lastTurn: i === 0 ? null : { id: 'turn-sub-' + i, status: 'done' }, result: null }));
      store.delegation = { rootThreadId: parent.id, config: { ...store.delegation?.config, enabled: true, paused: false, profiles: [] }, agents, nativeAgents: [], messages: [], turnsUsed: 0, usage: { inputTokens: 0, outputTokens: 0 } };
      window.__stops = 0;
      store.stopDelegatedAgent = async () => { window.__stops++; };
      // A surface built again (a tab left and revisited) keeps them: the fake core's own list does not replace them.
      store.loadDelegation = async () => {};
    })`);
    await windows.waitFor(`document.querySelector('${id('delegation-stop-all')}')`);
    await windows.evaluate(`document.querySelector('${id('contact-request-dismiss')}')?.click()`);

    // A real press and release where the control is drawn.
    const press = async (selector: string) => {
      const { x, y } = await windows.evaluate<{ x: number; y: number }>(`(() => {
        const r = document.querySelector('${selector}').getBoundingClientRect();
        return { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
      })()`);
      for (const type of ['mousePressed', 'mouseReleased']) await windows.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
    };

    // The panel at its narrowest (300 px) in a 1280 px window, at work and paused, then at its default at 1280 and 880 px.
    for (const { width, panel, paused } of [{ width: 1280, panel: 300, paused: false }, { width: 1280, panel: 300, paused: true }, { width: 1280, panel: 420, paused: false }, { width: 1280, panel: 420, paused: true }, { width: 880, panel: 420, paused: false }]) {
      const name = `${width}px, panel ${panel}px${paused ? ', paused' : ''}`;
      await windows.evaluate(`Promise.all([import('/src/lib/store.svelte.ts'), import('/src/lib/right-panel.svelte.ts')]).then(([{ store }, { rightPanel }]) => {
        rightPanel.width = ${panel};
        store.delegation = { ...store.delegation, config: { ...store.delegation.config, paused: ${paused} } };
      })`);
      await windows.send('Emulation.setDeviceMetricsOverride', { width, height: 800, deviceScaleFactor: 1, mobile: false });
      await windows.waitFor(`document.querySelector('${id('panel-titlebar')}').getBoundingClientRect().right <= ${width} && !!document.querySelector('${id('delegation-state')}') === ${paused}`);
      await windows.settleAnimations();
      await windows.screenshot(join(import.meta.dir, '.artifacts', `polish-windows-delegation-head-${width}-${panel}${paused ? '-paused' : ''}.png`));
      const layout = await windows.evaluate<{ text: string; inStrip: boolean; lines: number; counter: boolean; badge: boolean | null; tabs: { shown: number; one: number }; unreachable: string[]; blocked: string[]; clear: boolean }>(`(() => {
        const panel = document.querySelector('${id('right-panel')}').getBoundingClientRect();
        const strip = document.querySelector('${id('panel-titlebar')}');
        const controls = document.querySelector('${id('titlebar-controls')}').getBoundingClientRect();
        const head = document.querySelector('${id('delegation-head')}');
        // Drawn: inside the panel and the topmost thing at its centre.
        const drawn = (node, r = node.getBoundingClientRect()) => r.width > 0 && r.left >= panel.left - 0.5 && r.right <= panel.right + 0.5
          && node.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2));
        // Words drawn whole: inside their box, which nothing covers at either end.
        const whole = (node, leaf, length) => {
          const range = document.createRange();
          range.setStart(leaf, 0);
          range.setEnd(leaf, length);
          const r = range.getBoundingClientRect(), box = node.getBoundingClientRect(), y = (r.top + r.bottom) / 2;
          return r.width > 0 && r.left >= box.left - 0.5 && r.right <= box.right + 0.5 && r.right <= panel.right
            && [r.left + 1, r.right - 1].every((x) => node.contains(document.elementFromPoint(x, y)));
        };
        const first = document.createTreeWalker(head, NodeFilter.SHOW_TEXT).nextNode();
        const state = document.querySelector('${id('delegation-state')}');
        const tabs = strip.querySelector('[role=tablist]');
        const buttons = [...strip.querySelectorAll('button'), ...document.querySelectorAll('${id('delegation-stop-all')}, ${id('delegation-settings-toggle')}')]
          .filter((button, i, all) => !button.closest('[role=tablist]') && all.indexOf(button) === i && !button.disabled);
        const tops = new Set();
        for (const walk = document.createTreeWalker(head, NodeFilter.SHOW_TEXT); walk.nextNode();) {
          const range = document.createRange();
          range.selectNodeContents(walk.currentNode);
          for (const r of range.getClientRects()) if (r.width > 0) tops.add(Math.round(r.top));
        }
        const at = head.getBoundingClientRect();
        return {
          text: head.textContent,
          inStrip: strip.contains(head),
          lines: tops.size,
          counter: whole(head, first, '1 au travail'.length),
          badge: state ? whole(state, document.createTreeWalker(state, NodeFilter.SHOW_TEXT).nextNode(), 'En pause'.length) : null,
          tabs: { shown: Math.round(tabs.clientWidth), one: Math.min(tabs.scrollWidth, tabs.firstElementChild.offsetWidth) },
          unreachable: buttons.filter((button) => !drawn(button)).map((button) => button.getAttribute('aria-label')),
          blocked: [...document.querySelectorAll('${id('titlebar-controls')} button')].filter((button) => {
            const r = button.getBoundingClientRect();
            return !button.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2));
          }).map((button) => button.getAttribute('aria-label')),
          clear: at.top >= controls.bottom && at.top >= strip.getBoundingClientRect().top
        };
      })()`);
      expect(layout.text).toBe('1 au travail, 61 terminés');
      expect(layout.lines, `${name}: the count wraps`).toBeLessThanOrEqual(1);
      expect(layout.counter, `${name}: "1 au travail" is not drawn whole`).toBe(true);
      expect(layout.badge, `${name}: "En pause" is not drawn whole`).toBe(paused ? true : null);
      expect(layout.tabs.shown, `${name}: no tab left in view`).toBeGreaterThanOrEqual(layout.tabs.one);
      expect(layout.unreachable, `${name}: controls out of reach`).toEqual([]);
      expect(layout.blocked, `${name}: caption buttons covered`).toEqual([]);
      expect(layout.clear, `${name}: the count rises over the caption buttons`).toBe(true);
      expect(await windows.evaluate<string | null>(`document.querySelector('${id('delegation-stop-all')}').getAttribute('aria-label')`)).toBe('Arrêter les sous-agents');
      // Stop subagents, the settings and the panel's maximize answer a real click.
      const before = await windows.evaluate<number>('window.__stops');
      await press(id('delegation-stop-all'));
      await windows.waitFor(`window.__stops === ${before + 1}`);
      await press(id('delegation-settings-toggle'));
      await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}')?.getAttribute('aria-pressed') === 'true'`);
      await press(id('delegation-settings-toggle'));
      await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}')?.getAttribute('aria-pressed') === 'false'`);
      await press(id('panel-maximize'));
      await windows.waitFor(`document.querySelector('${id('panel-maximize')}').getAttribute('aria-pressed') === 'true'`);
      await press(id('panel-maximize'));
      await windows.waitFor(`document.querySelector('${id('panel-maximize')}').getAttribute('aria-pressed') === 'false'`);
    }

    // The head's place follows the panel as it is, not the way it got there, and a change never rebuilds it.
    const set = (panel: number, paused: boolean, live = 1) => windows.evaluate(`Promise.all([import('/src/lib/store.svelte.ts'), import('/src/lib/right-panel.svelte.ts')]).then(([{ store }, { rightPanel }]) => {
      rightPanel.width = ${panel};
      const agents = store.delegation.agents.map((agent, i) => ({ ...agent, thread: { ...agent.thread, status: i < ${live} ? 'running' : 'idle' } }));
      store.delegation = { ...store.delegation, agents, config: { ...store.delegation.config, paused: ${paused} } };
    })`);
    const settle = async () => {
      await windows.evaluate('new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(done, 50))))');
      await windows.settleAnimations();
    };
    const place = () => windows.evaluate<string>(`document.querySelector('${id('panel-titlebar')}').contains(document.querySelector('${id('delegation-head')}')) ? 'strip' : 'body'`);
    const shot = (name: string) => windows.screenshot(join(import.meta.dir, '.artifacts', `polish-windows-delegation-${name}.png`));
    // What scrolls: the list's own box, else (before it had one) the whole surface.
    const scroller = `document.querySelector('${id('delegation-scroll')}') ?? document.querySelector('${id('delegation-surface')}')`;
    // A real wheel over the list, then whether the head's actions are still what a click there reaches.
    const scrollList = async (by: number) => {
      const { x, y } = await windows.evaluate<{ x: number; y: number }>(`(() => {
        const r = document.querySelector('${id('delegation-surface')}').getBoundingClientRect();
        return { x: (r.left + r.right) / 2, y: r.top + r.height * 0.75 };
      })()`);
      await windows.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY: by });
      await windows.waitFor(`(${scroller}).scrollTop >= ${by - 1}`);
      await settle();
    };
    const reach = () => windows.evaluate<{ scrolled: boolean; stop: boolean; settings: boolean; close: boolean }>(`(() => {
      const hit = (selector) => {
        const node = document.querySelector(selector), r = node?.getBoundingClientRect();
        return !!r && r.width > 0 && node.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2));
      };
      return { scrolled: (${scroller}).scrollTop >= 599, stop: hit('${id('delegation-stop-all')}'), settings: hit('${id('delegation-settings-toggle')}'), close: hit('${id('panel-close')}') };
    })()`);
    const key = async (code: 'Tab' | 'Enter', modifiers = 0) => {
      const named = { key: code, code, windowsVirtualKeyCode: code === 'Tab' ? 9 : 13 };
      await windows.send('Input.dispatchKeyEvent', { type: code === 'Enter' ? 'keyDown' : 'rawKeyDown', modifiers, ...named, ...(code === 'Enter' ? { text: '\r' } : {}) });
      await windows.send('Input.dispatchKeyEvent', { type: 'keyUp', modifiers, ...named });
    };
    // Shift+Tab from the first row drawn whole under the bar: the row it reaches is brought into sight, not left under the bar.
    const rowFocus = async () => {
      await windows.evaluate(`(() => {
        const bar = document.querySelector('${id('delegation-bar')}').getBoundingClientRect();
        [...document.querySelectorAll('${id('delegation-member')}')].find((row) => row.getBoundingClientRect().top >= bar.bottom + 1).focus({ preventScroll: true });
      })()`);
      await key('Tab', 8);
      await settle();
      return windows.evaluate<{ row: boolean; focusHit: boolean; inView: boolean }>(`(() => {
        const node = document.activeElement, r = node.getBoundingClientRect();
        const bar = document.querySelector('${id('delegation-bar')}').getBoundingClientRect(), view = (${scroller}).getBoundingClientRect();
        return { row: node.getAttribute('data-testid') === 'delegation-member', focusHit: node.contains(document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2)),
          inView: r.top >= bar.bottom - 0.5 && r.bottom <= view.bottom + 0.5 };
      })()`);
    };
    await windows.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 800, deviceScaleFactor: 1, mobile: false });

    // Three trips between 300 and 420 px raise no ResizeObserver loop error.
    await windows.evaluate('window.__resizeErrors.length = 0');
    for (let trip = 0; trip < 3; trip++) {
      for (const panel of [300, 420]) {
        await set(panel, false);
        await settle();
      }
    }
    await shot('trips-420');
    const trips = await windows.evaluate<string[]>('window.__resizeErrors');

    // At 300 px, Stop subagents keeps the focus through a pause and a new count.
    await set(300, false);
    await settle();
    await windows.evaluate(`document.querySelector('${id('delegation-stop-all')}').focus()`);
    await set(300, true, 2);
    await windows.waitFor(`document.querySelector('${id('delegation-head')}').textContent === '2 au travail, 60 terminés'`);
    await settle();
    await shot('focus-300-paused');
    const focus = await windows.evaluate<string | null>('document.activeElement?.getAttribute("data-testid") ?? null');

    // At 350 px, closing six of the eight tabs leaves the head where the two left put it on a fresh visit.
    await set(350, false);
    await settle();
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => {
      for (const surface of [...store.panel.surfaces]) if (!['files', 'agents'].includes(surface.kind)) store.panel.close(surface.id);
    })`);
    await windows.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 2`);
    await settle();
    await shot('closed-tabs-350');
    const closed = await place();
    // Leaving the subagents tab for the files and coming back builds its surface anew.
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => store.panel.activate('files'))`);
    await windows.waitFor(`!document.querySelector('${id('delegation-surface')}')`);
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => store.panel.activate('agents'))`);
    await windows.waitFor(`document.querySelector('${id('delegation-head')}')`);
    await settle();
    await shot('revisited-350');
    const opened = await place();

    // At 1280 px, a 420 px panel with its one tab and 62 rows: after 600 px of real scroll, the head's actions still answer.
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => store.panel.close('files'))`);
    await set(420, false);
    await windows.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 1`);
    await settle();
    await scrollList(600);
    await shot('scrolled-420');
    const scrolled = await reach();
    if (JSON.stringify(scrolled) === JSON.stringify({ scrolled: true, stop: true, settings: true, close: true })) {
      // A click on the settings opens them where the list was, and Shift+Tab then Enter from there is Stop subagents.
      await press(id('delegation-settings-toggle'));
      await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}').getAttribute('aria-pressed') === 'true' && document.querySelector('${id('delegation-settings')}')`);
      await settle();
      await shot('scrolled-420-settings');
      await press(id('delegation-settings-toggle'));
      await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}').getAttribute('aria-pressed') === 'false'`);
      const before = await windows.evaluate<number>('window.__stops');
      await press(id('delegation-stop-all'));
      await windows.waitFor(`window.__stops === ${before + 1}`);
      await windows.evaluate(`document.querySelector('${id('delegation-settings-toggle')}').focus()`);
      await key('Tab', 8);
      await windows.waitFor(`document.activeElement?.getAttribute('data-testid') === 'delegation-stop-all'`);
      await key('Enter');
      await windows.waitFor(`window.__stops === ${before + 2}`);
    }
    await scrollList(600);
    const deskRow = await rowFocus();
    await shot('row-focus-420');

    // A window narrowed from desktop (eight tabs, 420 px, paused) to a 360 px phone: Stop subagents keeps its words.
    await windows.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => {
      for (const kind of ['files', 'changes', 'trace', 'tasks', 'messages', 'browser', 'browser']) store.panel.open(kind);
      store.panel.open('agents');
    })`);
    await windows.waitFor(`document.querySelectorAll('${id('panel-tab')}').length === 8`);
    await set(420, true);
    await settle();
    await windows.send('Emulation.setDeviceMetricsOverride', { width: 360, height: 800, deviceScaleFactor: 1, mobile: true });
    await settle();
    await windows.waitFor(`!document.querySelector('${id('panel-surface-head')}') && document.querySelector('${id('delegation-stop-all')}')`);
    await settle();
    await shot('phone-360-paused');
    const phoneStop = await windows.evaluate<{ label: string; text: string }>(`(() => ({
      label: getComputedStyle(document.querySelector('${id('delegation-stop-all')} .ui-label')).display,
      text: document.querySelector('${id('delegation-stop-all')}').innerText.trim()
    }))()`);
    await set(420, false);

    // A phone keeps its toolbar under the strip: the count wraps as before and Stop subagents keeps its words.
    await windows.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await windows.waitFor(`document.querySelector('.panel-toolbar ${id('delegation-head')}') && !document.querySelector('${id('delegation-state')}')`);
    await windows.settleAnimations();
    await windows.screenshot(join(import.meta.dir, '.artifacts', 'polish-windows-delegation-head-phone.png'));
    const phone = await windows.evaluate<{ wrap: string; label: string; text: string }>(`(() => ({
      wrap: getComputedStyle(document.querySelector('${id('delegation-head')}')).whiteSpace,
      label: getComputedStyle(document.querySelector('${id('delegation-stop-all')} .ui-label')).display,
      text: document.querySelector('${id('delegation-stop-all')}').innerText.trim()
    }))()`);
    expect(phone).toEqual({ wrap: 'normal', label: 'block', text: 'Arrêter les sous-agents' });
    // On the phone too, 600 px down the list, Stop subagents and the settings answer a real tap.
    await scrollList(600);
    await shot('scrolled-phone');
    const { close: _close, ...phoneReach } = await reach();
    expect(phoneReach, 'phone, after 600 px of scroll').toEqual({ scrolled: true, stop: true, settings: true });
    const tapped = await windows.evaluate<number>('window.__stops');
    await press(id('delegation-stop-all'));
    await windows.waitFor(`window.__stops === ${tapped + 1}`);
    await press(id('delegation-settings-toggle'));
    await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}').getAttribute('aria-pressed') === 'true'`);
    await press(id('delegation-settings-toggle'));
    await windows.waitFor(`document.querySelector('${id('delegation-settings-toggle')}').getAttribute('aria-pressed') === 'false'`);
    await scrollList(600);
    const phoneRow = await rowFocus();
    await shot('row-focus-phone');
    // Each regression, red or green, in one report.
    expect({ trips, focus, closed, phoneStop, scrolled, deskRow, phoneRow }).toEqual({ trips: [], focus: 'delegation-stop-all', closed: opened, phoneStop: { label: 'block', text: 'Arrêter les sous-agents' }, scrolled: { scrolled: true, stop: true, settings: true, close: true }, deskRow: { row: true, focusHit: true, inView: true }, phoneRow: { row: true, focusHit: true, inView: true } });
  } finally {
    await windows.close();
  }
}, 90_000);

test('a permission card keeps Deny, Always allow and Allow once whole inside it, desktop and phone', async () => {
  await onStore(`store.panel.closeAll(); store.panel.hide();`);
  await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    const thread = await store.client.call('threads.create', { projectId: 'p-boite', providerId: 'echo', accountId: 'a-echo' });
    await window.__boiteTest.workspace.select(store, thread.id);
    await store.client.call('turns.start', { threadId: thread.id, prompt: 'write the notes [permission]' });
  })()`);
  const card = `${id('permission-card')}[data-decision="pending"]`;
  await page.waitFor(`document.querySelector('${card} ${id('permission-always')}')`, 30_000);
  for (const [width, height, mobile] of [[1440, 900, false], [360, 760, true]] as const) {
    await size(width, height, mobile);
    await page.settleAnimations();
    const fit = await page.evaluate<{ inside: boolean; whole: boolean; rows: number }>(`(() => {
      const box = document.querySelector('${card}').getBoundingClientRect();
      const buttons = [...document.querySelectorAll('${card} .decision-actions > button')];
      const tops = new Set(buttons.map((button) => Math.round(button.getBoundingClientRect().top)));
      return {
        inside: buttons.every((button) => { const b = button.getBoundingClientRect(); return b.left >= box.left && b.right <= box.right; }),
        whole: buttons.every((button) => { const label = button.querySelector('.ui-label'); return label.scrollWidth <= label.clientWidth; }),
        rows: tops.size,
      };
    })()`);
    expect(fit.inside, `${width}px: a button left the card`).toBe(true);
    expect(fit.whole, `${width}px: a button's word was cut`).toBe(true);
    // On a phone the pair stays two halves and Always allow takes the line under them.
    expect(fit.rows).toBe(mobile ? 2 : 1);
    await capture(mobile ? 'polish-permission-always-phone.png' : 'polish-permission-always.png');
  }
  await size(1440, 900);
  await page.click(id('permission-always'));
  await page.waitFor(`!document.querySelector('${card}')`, 30_000);
}, 60_000);

test('a long project list leaves even room for its separator and footer, and the work count opens a whole card', async () => {
  await page.navigate(`${base}&working=9&agents=1`);
  await page.waitFor(`document.querySelector('${id('foot-work')}')`);
  await page.waitFor(`document.querySelector('${id('sidebar-mochis-category')} .mochi-entry:last-child') && document.querySelector('${id('project')}')`);
  await page.settleAnimations();
  const rail = await page.evaluate<{ border: string; top: number; bottom: number; offset: number }>(`(() => {
    const category = document.querySelector('${id('sidebar-mochis-category')}');
    const last = category.querySelector('.mochi-entry:last-child').getBoundingClientRect();
    const divider = category.getBoundingClientRect().bottom;
    const foot = document.querySelector('${id('sidebar-foot')}');
    const control = foot.querySelector('${id('nav-settings')}').getBoundingClientRect();
    return {
      border: getComputedStyle(foot).borderTopWidth,
      top: divider - parseFloat(getComputedStyle(category).borderBottomWidth) - last.bottom,
      bottom: document.querySelector('${id('project')}').getBoundingClientRect().top - divider,
      offset: (control.top + control.bottom - foot.getBoundingClientRect().top - innerHeight) / 2,
    };
  })()`);
  expect(rail.border).toBe('0px');
  expect(rail.top).toBeGreaterThan(0);
  expect(rail.top).toBeCloseTo(rail.bottom, 0);
  expect(Math.abs(rail.offset)).toBeLessThan(1);
  // The work count opens today's tokens, whole inside the window above the foot.
  await page.click(id('foot-work'));
  await page.waitFor(`document.querySelector('${id('today-curve')}')`);
  await page.settleAnimations();
  const card = await page.evaluate<{ top: number; bottom: number; right: number }>(`(() => {
    const box = document.querySelector('${id('foot-work-panel')}').getBoundingClientRect();
    return { top: box.top, bottom: innerHeight - box.bottom, right: innerWidth - box.right };
  })()`);
  expect(Math.min(card.top, card.bottom, card.right)).toBeGreaterThanOrEqual(0);
}, 30_000);
