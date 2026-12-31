import { mobileAction, toMobileList } from './lib/mobile.ts';
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort, SETTLE_ANIMATIONS } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';
// Vite belongs to the UI workspace, not the repository root.
let server: { close(): Promise<void> };
let uiUrl: string;
let page: BrowserPage;
const id = (name: string) => `[data-testid="${name}"]`;
// The shared settle: it skips an animation on a screen nothing draws (a phone list under a page), which never finishes.
async function settled() {
  await page.settleAnimations();
}
async function capture(name: string) { await settled(); await page.screenshot(join(import.meta.dir, '.artifacts', name)); }
beforeAll(async () => {
  // The fake client is deliberately absent from production bundles.
  const port = await freePort();
  server = await startUi(port);
  uiUrl = `http://127.0.0.1:${port}`;
  page = await BrowserPage.launch({ url: `${uiUrl}/?fake=1&open=recent` });
  // A loaded Windows runner kept the dev server's modules unanswered for 14 s, and the page sat on "Starting"
  // past waitFor's default 15 s (2026-10-13): the first paint gets the hook's budget, not the default.
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`, 40_000);
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

test('the install splash and prepaint page share the light palette background', async () => {
  const palette = await page.evaluate<string>(`getComputedStyle(document.documentElement).getPropertyValue('--palette-light-default-background').trim()`);
  expect(palette).toMatch(/^#[0-9a-f]{6}$/i);
  const manifest = await fetch(`${uiUrl}/manifest.webmanifest`).then((response) => response.json());
  expect(manifest.background_color).toBe(palette);
  expect(manifest.theme_color).toBe(palette);
  const html = await fetch(uiUrl).then((response) => response.text());
  expect(html).toMatch(new RegExp(String.raw`var\(--color-background,\s*${palette}\)`));
});

test('model picker account tooltips keep emails private on desktop and phone', async () => {
  await page.navigate(`${uiUrl}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('composer-picker')}')`);
  for (const [width, height, mobile] of [[1400, 1000, false], [390, 844, true]] as const) {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
    await page.click(id('composer-picker'));
    await page.waitFor(`document.querySelector('[data-testid="composer-picker-menu"] [data-provider="claude"]')`);
    await page.click('[data-testid="composer-picker-menu"] [data-provider="claude"]');
    // Claude has several accounts: they open from the dropdown on its name.
    await page.click(id('picker-account'));
    await page.waitFor(`document.querySelector('[data-instance="claude::a-claude-main"]')`);
    // Read the label and the hover target from the same render of the account list.
    const { title, showsEmail, x, y } = await page.evaluate<{ title: string; showsEmail: boolean; x: number; y: number }>(`(() => {
      const account = document.querySelector('[data-instance="claude::a-claude-main"]');
      const menu = document.querySelector('[data-testid="composer-picker-menu"]');
      const r = account.getBoundingClientRect();
      return { title: account.title, showsEmail: menu.textContent.includes('you@example.com'), x: r.x + r.width / 2, y: r.y + r.height / 2 };
    })()`);
    expect(title).toBe('Default');
    expect(showsEmail).toBe(false);
    await page.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
    await capture(mobile ? 'model-account-private-phone.png' : 'model-account-private-desktop.png');
    await page.click(id('composer-picker'));
    await page.waitFor(`!document.querySelector('${id('composer-picker-menu')}')`);
  }
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
}, 30_000);

test('owner phone opens Plugins from the chat card and turns a provider back on from the composer', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  try {
    await page.navigate(`${uiUrl}/?fake=1&open=recent`);
    await page.waitFor(`document.querySelector('${id('composer-input')}')`);
    await page.evaluate(`(async () => { const { workspace } = globalThis.__boiteTest;
      const store = workspace.active;
      await store.client.call('settings.request', { threadId: store.openThread.id, reason: 'Review installed plugins', page: 'plugins' });
      await store.setProviderEnabled(store.openThread.providerId, false);
    })()`);
    await page.waitFor(`document.querySelector('${id('setting-card')}') && document.querySelector('${id('composer-provider-off')}')`);
    expect(await page.evaluate(`!!document.querySelector('button${id('setting-open')}')`)).toBe(true);
    await page.click(id('setting-open'));
    await page.waitFor(`document.querySelector('.mobile-settings ${id('plugins-page')}')`);
    await page.evaluate(`globalThis.__boiteTest.workspace.select(globalThis.__boiteTest.workspace.active, globalThis.__boiteTest.workspace.active.openThread.id)`);
    await page.click(`button${id('composer-provider-off')}`);
    await page.waitFor(`!document.querySelector('${id('composer-provider-off')}')`);
  } finally {
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
    await page.navigate(`${uiUrl}/?fake=1&open=recent`);
    await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  }
}, 60_000);

test('provider settings show login controls, and quota monitoring lives on the Limits page', async () => {
  await page.click(id('nav-settings')); await page.click(id('settings-tab-accounts'));
  await page.waitFor(`document.querySelectorAll('${id('provider-settings')}').length > 1`);
  // The page opens as a checklist: one row and at most one next step per provider.
  expect(await page.evaluate(`[...document.querySelectorAll('${id('provider-settings')}')].every(row => row.querySelectorAll('[data-testid=provider-connect], [data-testid=provider-sign-in-more], [data-testid=provider-gateway]').length <= 1)`)).toBe(true);
  expect(await page.evaluate(`document.querySelector('${id('account-row')}') === null`)).toBe(true);
  await capture('providers.png');
  // Accounts, the default model and the uninstall sit behind each row's chevron; limits do not.
  await page.evaluate(`document.querySelectorAll('${id('provider-details-toggle')}').forEach(button => button.click())`);
  await page.waitFor(`document.querySelector('${id('account-row')}')`);
  expect(await page.evaluate(`document.querySelector('${id('accounts-page')}').querySelector('${id('quota-monitor')}, [role=meter], progress') === null`)).toBe(true);
  await capture('providers-details.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 760, height: 900, deviceScaleFactor: 1, mobile: false });
  await capture('providers-details-narrow.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.evaluate(`document.querySelectorAll('${id('provider-details-toggle')}').forEach(button => button.click())`);
}, 30_000);

test('missing agents offer desktop setup while phone settings show providers', async () => {
  await page.evaluate(`(() => { const { workspace } = globalThis.__boiteTest;
    workspace.active.providers = workspace.active.providers.map(p => ({...p, available: false, executable: null}));
    workspace.active.accounts = [];
  })()`);
  await page.click('[data-provider-id=claude] [data-testid=provider-connect]');
  await page.waitFor(`document.querySelector('[data-provider-id="claude"] a')`);
  await page.click('[data-provider-id=antigravity] [data-testid=provider-connect]');
  expect(await page.evaluate(`document.querySelectorAll('${id('accounts-page')} button:disabled').length`)).toBe(0);
  expect(await page.evaluate(`!!document.querySelector('[data-provider-id="antigravity"] [data-testid="install-start"]')`)).toBe(true);
  await capture('providers-missing-desktop.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  // A phone lists the providers on a page of its phone settings, under its own header, and the page fits.
  await page.waitFor(`document.querySelector('.mobile-settings [data-testid=mobile-settings-header]') && document.querySelector('.mobile-settings [data-testid=accounts-page]')`);
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  await capture('providers-missing-phone.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.click('[data-provider-id=claude] [data-testid=provider-connect]');
  await page.click(id('providers-refresh'));
  await page.waitFor(`document.querySelector('[data-provider-id="claude"][data-step="sign-in"]')`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
}, 30_000);

test('Antigravity offers two paths in one row and opens the linked terminal on desktop and phone', async () => {
  const agent = '[data-testid=provider-settings][data-provider-id=antigravity]';
  for (const width of [1280, 390]) {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 850, deviceScaleFactor: 1, mobile: width === 390 });
    await page.navigate(`${uiUrl}/?fake=1&open=recent`);
    await page.waitFor('globalThis.__boiteTest?.workspace.active.connection === "ready"');
    await page.evaluate('globalThis.__boiteTest.workspace.active.showSettings("accounts")');
    await page.click(`${agent} ${id('provider-connect')}`);
    await page.waitFor(`document.querySelector('${agent} ${id('antigravity-cli')}')`);
    expect(await page.text(`${agent} ${id('install-start')}`)).toContain('Sign in with Google');
    await settled();
    await page.evaluate(`document.querySelector('${agent}').scrollIntoView({block: 'center'})`);
    await capture(`provider-methods-${width}.png`);
    expect(await page.evaluate(`document.querySelector('${agent}').scrollWidth <= document.querySelector('${agent}').clientWidth`)).toBe(true);
    await page.click(id('antigravity-cli'));
    await page.waitFor(`document.querySelector('${id('account-login-terminal')} .xterm-rows')?.textContent.includes('Gemini Enterprise')`);
    await page.click(id('account-login-terminal-close'));
    await page.waitFor(`!document.querySelector('${id('account-login-terminal')}')`);
    // The fixture's signed-out personal account stays in place. Exactly one terminal account joins it.
    expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.accountsOf('antigravity').map(a => a.isolationDir === null).sort()`)).toEqual([false, true]);
    expect(await page.evaluate(`document.querySelectorAll('${agent} ${id('account-row')}').length`)).toBe(2);
    expect(await page.evaluate(`document.querySelector('${agent}').dataset.install`)).toBe('absent');
    expect(await page.text(agent)).toContain('CLI linked');
    await page.evaluate(`document.querySelector('${agent}').scrollIntoView({block: 'center'})`);
    await capture(`provider-linked-${width}.png`);
    // Personal sign-in after the CLI link must reuse the signed-out account and leave the CLI alone.
    const ids = "globalThis.__boiteTest.workspace.active.accountsOf('antigravity').map(a => a.id).sort()";
    const before = await page.evaluate<string[]>(ids);
    const personal = await page.evaluate<string>("globalThis.__boiteTest.workspace.active.accountsOf('antigravity').find(a => a.isolationDir !== null).id");
    await page.click(`${agent} ${id('account-add')}`);
    await page.click(`${agent} ${id('install-start')}`);
    await page.waitFor(`document.querySelector('${agent} ${id('account-login-row')} a')`);
    expect(await page.evaluate(`document.querySelector('${agent} ${id('account-login-row')}').dataset.accountId`)).toBe(personal);
    expect(await page.evaluate<string[]>(ids)).toEqual(before);
    // Unload Settings before resizing. Closing the phone overlays calls history.back()
    // asynchronously and can cancel the next fixture's navigation.
    await page.navigate('about:blank');
  }
}, 60_000);

test('the first screen reaches another machine on a short desktop', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1024, height: 600, deviceScaleFactor: 1, mobile: false });
  try {
    await page.navigate(`${uiUrl}/?fake=1&uninstalled=1`);
    const other = id('first-run-other-machine');
    await page.waitFor(`document.querySelector('${other}')`);
    await settled();
    await page.evaluate(`document.querySelector('${other}').scrollIntoView({ block: 'nearest' })`);
    await page.click(other);
    await page.waitFor(`document.querySelector('${id('machines-page')}')`);
  } finally {
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  }
}, 30_000);

test('installing a missing agent goes on to its sign-in without a second click or a terminal', async () => {
  await page.navigate(`${uiUrl}/?fake=1&open=recent&uninstalled=1`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  await page.click(id('nav-settings')); await page.click(id('settings-tab-accounts'));
  const connect = '[data-provider-id="claude"] [data-testid="install-start"]';
  const downloading = '[data-provider-id="claude"][data-install="downloading"]';
  await page.click('[data-provider-id=claude] [data-testid=provider-connect]');
  await page.waitFor(`document.querySelector('${connect}')`);
  await capture('connect-fresh.png');
  await page.click(connect);
  await page.waitFor(`document.querySelector('${downloading}')`);
  await page.click('[data-provider-id="claude"] [data-testid="install-cancel"]');
  await page.waitFor(`document.querySelector('${connect}')`);
  expect(await page.evaluate(`document.querySelectorAll('[data-testid="account-login-row"]').length`)).toBe(0);
  await page.click(connect);
  await page.waitFor(`document.querySelector('${downloading}')`);
  await capture('connect-installing.png');
  await page.waitFor(`document.querySelector('[data-testid="account-login-row"] a')`);
  expect(await page.evaluate(`document.querySelector('[data-testid="account-login-row"] a').href`)).toContain('https://');
  await capture('connect-login.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  // The phone's Providers page shows the sign-in under way, not a second account row.
  await page.waitFor(`document.querySelector('.mobile-settings [data-testid=accounts-page] [data-provider-id="claude"]')`);
  expect(await page.evaluate(`document.querySelector('[data-testid="account-row"]') === null`)).toBe(true);
  await capture('connect-login-phone.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.type('[data-testid="account-login-input"]', 'fake-code');
  await page.evaluate(`document.querySelector('[data-testid="account-login-input"]').closest('form').requestSubmit()`);
  await page.waitFor(`document.querySelector('[data-provider-id="claude"][data-step="ready"]')`);
  await page.evaluate(`globalThis.__boiteTest.workspace.active.reloadProviders()`);
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.accountsOf('claude').map(({label,status}) => ({label,status}))`)).toEqual([{ label: 'Claude', status: 'ok' }]);
  await page.click('[data-provider-id="claude"] [data-testid="provider-details-toggle"]');
  await capture('connect-single-account.png');
}, 30_000);

test('Grain is visible above solid and acrylic surfaces and the settings fit a phone', async () => {
  await page.click(id('settings-tab-appearance')); await page.click(id('theme-grain'));
  await page.click(id('settings-back'));
  await page.waitFor(`document.documentElement.dataset.theme === 'grain'`);
  await capture('grain-after.png');
  await page.evaluate(`document.documentElement.dataset.glass = 'acrylic'`);
  await capture('grain-acrylic.png');
  expect(await page.evaluate(`getComputedStyle(document.body, '::after').pointerEvents`)).toBe('none');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await mobileAction(page, 'mobile-settings');
  await page.click(id('settings-tab-appearance'));
  await capture('providers-phone.png');
  expect(await page.evaluate(`document.querySelector('${id('settings')}').getBoundingClientRect().width`)).toBeLessThanOrEqual(390);
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
}, 30_000);

test('a Settings page read for the first time pushes nothing down as its answer comes', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.navigate(`${uiUrl}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  await page.click(id('nav-settings'));
  await page.waitFor(`document.querySelector('${id('settings-home-page')}')`);
  // A machine answers after the page is drawn, never within the click.
  await page.evaluate(`(() => { const { client } = globalThis.__boiteTest.workspace.primary, call = client.call.bind(client); client.call = async (...asked) => { await new Promise(done => setTimeout(done, 100)); return call(...asked); }; })()`);
  // What the machine's answer brings, then the card under it.
  for (const [tab, brought, last] of [['brain', 'brain-path', 'boite-instructions'], ['diagnostics', 'diagnostics-problems', 'diagnostics-log']] as const) {
    await page.evaluate(`(() => {
      window.pushed = [];
      window.watched = new PerformanceObserver(list => { for (const shift of list.getEntries()) for (const { node, previousRect: was, currentRect: now } of shift.sources) {
        const box = node instanceof Element ? node : node?.parentElement;
        if (box?.closest('.page') && was.height && now.height && now.y - was.y > 2) pushed.push(box.tagName + ' ' + (box.closest('[data-testid]')?.dataset.testid ?? ''));
      } });
      watched.observe({ type: 'layout-shift' });
    })()`);
    await page.click(id(`settings-tab-${tab}`));
    await page.waitFor(`['${id(brought)}', '${id(last)}'].every(card => document.querySelector(card)?.checkVisibility())`);
    await settled();
    expect([tab, await page.evaluate<string[]>(`new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => { watched.disconnect(); done(pushed); })))`)]).toEqual([tab, []]);
  }
  // Longer than any wait in it: past the test's own limit the browser is killed, and what it waited for is never told.
}, 90_000);

test('the Limits page turns the monitoring of each account on and off', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  // Resizing removes the phone panel through an asynchronous history.back().
  // Let it land before a new document can be taken back to the previous fixture.
  await page.waitFor(`!document.querySelector('${id('mobile-settings-detail')}') && !history.state?.boiteOverlay`);
  await page.navigate(`${uiUrl}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  await page.click(id('nav-settings')); await page.click(id('settings-tab-limits'));
  await page.waitFor(`document.querySelector('${id('limits-tracked')} ${id('quota-monitor')}')`);
  const opencode = `${id('limits-tracked')} ${id('quota-monitor')}[data-account-id="a-opencode"]`;
  await page.waitFor(`document.querySelector('${opencode}')`);
  expect(await page.evaluate(`document.querySelector('${opencode}').checked`)).toBe(true);
  await page.click(opencode);
  await page.waitFor(`!document.querySelector('${opencode}').checked && !document.querySelector('${id('usage-limits')} [data-provider="opencode"]')`);
  await capture('limits-tracked.png');
  await page.click(opencode);
  await page.waitFor(`document.querySelector('${id('usage-limits')} [data-provider="opencode"]')`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.evaluate(`document.querySelector('${id('limits-tracked')}').scrollIntoView()`);
  await capture('limits-tracked-phone.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
}, 30_000);

test('Asking without stopping starts on and saves when flipped', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`!document.querySelector('${id('mobile-settings-detail')}') && !history.state?.boiteOverlay`);
  await page.navigate(`${uiUrl}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  await page.click(id('nav-settings')); await page.click(id('settings-tab-general'));
  const toggle = id('setting-async-questions');
  await page.waitFor(`document.querySelector('${toggle}') && !document.querySelector('${toggle}').disabled`);
  expect(await page.evaluate(`document.querySelector('${toggle}').checked`)).toBe(true);
  await capture('agent-replies-desktop.png');
  await page.click(toggle);
  await page.waitFor(`globalThis.__boiteTest.workspace.active.settings?.asyncQuestions === false`);
  await page.click(toggle);
  await page.waitFor(`globalThis.__boiteTest.workspace.active.settings?.asyncQuestions === true`);
  // Left by Escape: what is typed next goes to the message.
  for (const type of ['keyDown', 'keyUp']) await page.send('Input.dispatchKeyEvent', { type, key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await page.waitFor(`!document.querySelector('${toggle}') && document.activeElement?.matches('${id('composer-input')}')`);
  await page.send('Input.insertText', { text: 'typed at once' });
  await page.waitFor(`document.querySelector('${id('composer-input')}').value.includes('typed at once')`);
}, 30_000);

test('the mochis are at the head of the sidebar on the desktop and in the phone bar, with no switch', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`!document.querySelector('${id('mobile-settings-detail')}') && !history.state?.boiteOverlay`);
  // The agents fixture, so the sidebar has mochis to list.
  await page.navigate(`${uiUrl}/?fake=1&open=recent&agents=1`);
  await page.waitFor(`document.querySelector('${id('nav-settings')}')`);
  // Bots are on in every build, with no switch: the Experiments page lists none for them.
  await page.click(id('nav-settings'));
  await page.waitFor(`document.querySelector('${id('settings-tab-experiments')}')`);
  await page.click(id('settings-tab-experiments'));
  await page.waitFor(`document.querySelector('${id('experiments-page')} input[data-testid^="experiment-"]')`);
  expect(await page.evaluate(`document.querySelector('${id('experiment-resident-agents')}')`)).toBeNull();
  await page.click(id('settings-back'));
  await page.waitFor(`document.querySelector('${id('sidebar')} ${id('sidebar-mochi')}') && document.querySelector('${id('sidebar')} ${id('sidebar-mochis-add')}')`);
  await capture('agents-launcher-enabled-desktop.png');
  await page.click(`${id('sidebar-mochi')}[data-kind="bot"]`);
  await page.waitFor(`document.querySelector('${id('agents-page')}') && document.querySelector('${id('sidebar-mochi')}[aria-current="page"]')`);
  await capture('agents-switch-agents-desktop.png');
  // The thread rows stay under the mochis: one leads back to the threads.
  await page.click(`${id('sidebar')} ${id('thread-row')}`);
  await page.waitFor(`!document.querySelector('${id('agents-page')}') && !document.querySelector('${id('sidebar-mochi')}[aria-current]')`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await toMobileList(page);
  expect(await page.evaluate(`document.querySelector('${id('mobile-agents')}').closest('[data-testid=mobile-tabs]') !== null`)).toBe(true);
  await capture('agents-launcher-enabled-phone.png');
  await mobileAction(page, 'mobile-agents');
  await page.waitFor(`document.querySelector('${id('agents-page')}')`);
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
}, 30_000);

test('the compact quota page shows limits and reset times', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 380, height: 460, deviceScaleFactor: 1, mobile: false });
  await page.navigate(`${uiUrl}/?fake=1&open=recent&view=quotas`);
  await page.send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
  await page.waitFor(`document.querySelectorAll('${id('quota-provider')}').length >= 4 && document.querySelector('[role="meter"]')`);
  // The popup window is opaque and square: the page paints the canvas to every corner and rounds nothing.
  expect(await page.evaluate(`getComputedStyle(document.querySelector('${id('quota-popup')}')).backgroundColor`)).not.toBe('rgba(0, 0, 0, 0)');
  expect(await page.evaluate(`getComputedStyle(document.body).clipPath`)).toBe('none');
  expect(await page.evaluate(`getComputedStyle(document.querySelector('${id('quota-popup')}')).borderRadius`)).toBe('0px');
  expect(await page.evaluate(`getComputedStyle(document.querySelector('${id('quota-popup')}')).borderTopWidth`)).toBe('1px');
  await capture('quota-popup.png');
  // Only signed-in providers the user reads: echo and pi report nothing.
  const listed = await page.evaluate<string[]>(`Array.from(document.querySelectorAll('${id('quota-provider')}')).map(el => el.dataset.provider)`);
  expect(listed).toEqual(expect.arrayContaining(['claude', 'codex', 'grok', 'opencode']));
  for (const absent of ['antigravity', 'echo', 'pi']) expect(listed).not.toContain(absent);
  const resets = await page.evaluate<{ text: string; title: string; icon: boolean }[]>(`[...document.querySelectorAll('${id('quota-popup')} .summary .reset')].map(el => ({ text: el.querySelector('.ui-label').textContent.trim(), title: el.title, icon: !!el.querySelector('svg[aria-hidden="true"]') }))`);
  expect(resets.length).toBeGreaterThan(0);
  for (const reset of resets) {
    expect(reset.text).toMatch(/^(Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday) \d{1,2}:\d{2}(?:\s*[AP]M)?$/);
    expect(reset.title).toMatch(/^Resets /);
    expect(reset.icon).toBe(true);
  }
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  const folded = await page.evaluate<number>(`document.querySelector('section').scrollHeight`);
  // Unfolded, an account lists each window with its own bar; there is nothing to set here.
  await page.click('[data-provider="claude"] .summary');
  await page.waitFor(`document.querySelectorAll('#usage-a-claude-main [role="meter"]').length === 3`);
  expect(await page.evaluate(`document.querySelector('${id('quota-popup')}').querySelector('input') === null`)).toBe(true);
  await capture('quota-popup-open.png');
  await page.click('[data-provider="claude"] .summary');
  await page.waitFor(`!document.querySelector('#usage-a-claude-main')`);
  expect(await page.evaluate(`document.querySelector('section').scrollWidth <= document.querySelector('section').clientWidth`)).toBe(true);
  // Folding it back leaves the list as tall as before; six accounts may scroll the 460-pixel popup.
  expect(await page.evaluate<number>(`document.querySelector('section').scrollHeight`)).toBe(folded);
  await page.evaluate(`document.documentElement.dataset.theme = 'light'`);
  await capture('quota-popup-light.png');
  await page.evaluate(`document.documentElement.dataset.theme = 'grain'`);
  await capture('quota-popup-grain.png');
  expect(await page.evaluate(`getComputedStyle(document.documentElement).backgroundColor`)).toBe('rgba(0, 0, 0, 0)');
  // Where Windows 11 draws the rounded frame, the page draws no border inside it.
  await page.navigate(`${uiUrl}/?fake=1&open=recent&view=quotas&frame=native`);
  await page.waitFor(`document.querySelector('${id('quota-popup')}')`);
  expect(await page.evaluate(`getComputedStyle(document.querySelector('${id('quota-popup')}')).borderTopWidth`)).toBe('0px');
}, 30_000);

test('machines list each execution host and disconnect only the selected host', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.navigate(`${uiUrl}/?fake=1&open=recent&machines=1`);
  await page.evaluate(`document.documentElement.dataset.theme = 'dark'`);
  await page.waitFor(`document.querySelectorAll('[data-machine-id="http://builder.test"] [data-testid="thread-row"]').length > 0`);
  await page.click(id('nav-settings'));
  await page.click(id('settings-tab-machines'));
  await page.waitFor(`document.querySelectorAll('[data-testid="machine-card"]').length === 2`);
  expect(await page.evaluate(`Array.from(document.querySelectorAll('[data-testid="machine-rename"]')).map(input => input.value)`)).toContain('Builder');
  await capture('machines.png');
  // Picking a default machine copies its settings to the other member at once and keeps following changes.
  expect(await page.evaluate(`document.querySelectorAll('${id('group-home-pick')}').length`)).toBe(1);
  await page.evaluate(`(async () => {
    const w = globalThis.__boiteTest.workspace;
    await w.machines.find(machine => machine.id === 'http://builder.test').store.client.call('settings.set', { asyncQuestions: true });
    await w.active.client.call('settings.set', { asyncQuestions: false });
  })()`);
  const home = await page.evaluate<string>(`globalThis.__boiteTest.workspace.active.group.self`);
  await page.click(id('group-home-pick'));
  await page.waitFor(`document.querySelector('${id('group-home-pick-menu')} [data-value="${home}"]:not([disabled])')`);
  await page.click(`${id('group-home-pick-menu')} [data-value="${home}"]`);
  await page.waitFor(`globalThis.__boiteTest.workspace.settingsSync.reports['http://builder.test'] && !globalThis.__boiteTest.workspace.settingsSync.busy['http://builder.test']`);
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.settings.asyncQuestions`)).toBe(false);
  expect(await page.evaluate(`document.querySelector('${id('group-card')}').querySelector('[data-machine-id="http://builder.test"] ${id('machine-rename')}').value`)).toBe('Builder');
  // The default machine carries the badge in its row, and the menu names it.
  await page.waitFor(`document.querySelectorAll('${id('machine-home')}').length === 1`);
  expect(await page.evaluate(`document.querySelector('${id('machine-home')}').closest('${id('machine-card')}').dataset.coreId`)).toBe(home);
  expect(await page.evaluate(`document.querySelector('${id('group-home-older')}') === null`)).toBe(true);
  const homeName = (await page.text(id('group-home-pick'))).trim();
  expect(homeName).not.toBe('None');
  await capture('machines-home.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  // The phone layout draws the page anew; the default machine stays.
  await page.waitFor(`document.querySelector('${id('group-home-pick')}')?.textContent.trim() === ${JSON.stringify(homeName)} && document.querySelectorAll('${id('machine-home')}').length === 1`);
  await capture('machines-home-phone.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  // On General, the bar picks Builder: it says it follows the default machine, a setting changed there gets a star, and the star gives it back.
  const active = await page.evaluate<string>('globalThis.__boiteTest.workspace.active.machineId');
  await page.click(id('settings-tab-general'));
  await page.waitFor(`document.querySelector('${id('settings-machine')}')`);
  expect(await page.evaluate(`document.querySelector('${id('settings-is-home')}') !== null && document.querySelector('${id('settings-follows')}') === null`)).toBe(true);
  await page.click(id('settings-machine'));
  await page.waitFor(`document.querySelector('${id('settings-machine-menu')} [data-value="http://builder.test"]')`);
  await page.click(`${id('settings-machine-menu')} [data-value="http://builder.test"]`);
  await page.waitFor(`document.querySelector('${id('settings-follows')}') && document.querySelector('${id('setting-async-questions')}')`);
  expect(await page.text(id('settings-follows'))).toContain(homeName);
  expect(await page.evaluate('globalThis.__boiteTest.workspace.active.machineId')).toBe(active);
  expect(await page.evaluate(`document.querySelector('${id('setting-async-questions')}').checked`)).toBe(false);
  expect(await page.evaluate(`document.querySelector('${id('sync-mark')}[data-key="asyncQuestions"]') === null`)).toBe(true);
  await page.click(id('setting-async-questions'));
  await page.waitFor(`document.querySelector('${id('sync-mark')}[data-key="asyncQuestions"]')`);
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.settings.asyncQuestions`)).toBe(true);
  expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.settings.asyncQuestions`)).toBe(false);
  await capture('settings-follower-kept.png');
  await page.click(`${id('sync-mark')}[data-key="asyncQuestions"]`);
  await page.waitFor(`document.querySelector('${id('sync-mark')}[data-key="asyncQuestions"]') === null && globalThis.__boiteTest.workspace.machines.find(machine => machine.id === 'http://builder.test').store.settings.asyncQuestions === false`);
  expect(await page.evaluate(`document.querySelector('${id('setting-async-questions')}').checked`)).toBe(false);
  await page.click(id('settings-tab-machines'));
  await page.waitFor(`document.querySelectorAll('[data-testid="machine-card"]').length === 2`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  // Removal is the last item of the machine's row menu, which only a machine other than this one offers.
  await page.click(`[data-testid="machine-card"][data-machine-id="http://builder.test"] ${id('machine-menu')}`);
  // The menu shows its switches whole: no scroll hides a row, the heading clears the first row, and each name
  // holds one line above its hint. The long hints and the heading's pulled-in box once broke all three.
  await page.waitFor(`document.querySelector('${id('machine-group-threads-switch')}')`);
  await settled();
  expect(await page.evaluate(`(() => {
    const menu = document.querySelector('${id('machine-menu-menu')}');
    const box = (node) => node.getBoundingClientRect();
    const rows = [...menu.querySelectorAll('${id('machine-group-threads-switch')}, ${id('machine-group-bots-switch')}')];
    const name = (row) => row.querySelector('.label .ui-label');
    const lines = (node) => { const range = document.createRange(); range.selectNodeContents(node); return new Set([...range.getClientRects()].map(rect => Math.round(rect.top))).size; };
    return {
      scrolls: menu.scrollHeight > menu.clientHeight + 1,
      headingClear: box(menu.querySelector('.heading')).bottom <= box(rows[0]).top,
      namesOneLine: rows.every(row => lines(name(row)) === 1),
      hintsBelow: rows.every(row => box(name(row)).bottom < box(row.querySelector('.hint')).top)
    };
  })()`)).toEqual({ scrolls: false, headingClear: true, namesOneLine: true, hintsBelow: true });
  await capture('machine-menu.png');
  await page.click(id('machine-remove'));
  await page.waitFor(`document.querySelector('${id('confirm-ok')}')`);
  await page.click(id('confirm-ok'));
  await page.waitFor(`document.querySelectorAll('[data-testid="machine-card"]').length === 1`);
}, 30_000);

test('composer and buttons keep solid fallback fills without color-mix', async () => {
  await page.navigate(`${uiUrl}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('composer-picker')}')`);
  const opacity = await page.evaluate<number[][]>(`(async () => {
    const removed = [];
    let chip;
    const root = document.documentElement;
    const theme = root.dataset.theme, glass = root.dataset.glass;
    try {
      // Simulate unavailable feature branches while the browser still computes the default CSS rules.
      for (const sheet of document.styleSheets) {
        for (let index = sheet.cssRules.length - 1; index >= 0; index--) {
          const rule = sheet.cssRules[index];
          if (rule instanceof CSSSupportsRule && rule.conditionText.includes('color-mix')) {
            removed.push({ sheet, index, text: rule.cssText });
            sheet.deleteRule(index);
          }
        }
      }
      // The composer's own chips are quiet, unfilled at rest by design: the app's filled chip button stands for the buttons.
      chip = document.createElement('button');
      chip.className = 'ui-chip';
      chip.dataset.testid = 'fallback-chip';
      chip.textContent = 'Chip';
      document.body.append(chip);
      const context = new OffscreenCanvas(1, 1).getContext('2d');
      const result = [];
      for (const mode of ['dark', 'light', 'grain', 'glass']) {
        root.dataset.theme = mode === 'glass' ? 'dark' : mode;
        if (mode === 'glass') root.dataset.glass = 'acrylic'; else delete root.dataset.glass;
        const pending = await ${SETTLE_ANIMATIONS};
        if (pending) throw new Error('Theme animations did not finish: ' + pending.join(', '));
        result.push(['composer', 'fallback-chip'].map(name => {
          context.clearRect(0, 0, 1, 1);
          context.fillStyle = getComputedStyle(document.querySelector('[data-testid="' + name + '"]')).backgroundColor;
          context.fillRect(0, 0, 1, 1);
          return context.getImageData(0, 0, 1, 1).data[3];
        }));
      }
      return result;
    } finally {
      chip?.remove();
      for (const item of removed.reverse()) item.sheet.insertRule(item.text, item.index);
      if (theme === undefined) delete root.dataset.theme; else root.dataset.theme = theme;
      if (glass === undefined) delete root.dataset.glass; else root.dataset.glass = glass;
    }
  })()`);
  expect(opacity).toEqual([[255, 255], [255, 255], [255, 255], [255, 255]]);
}, 30_000);
