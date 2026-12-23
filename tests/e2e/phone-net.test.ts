import { afterAll, beforeAll, expect, test } from 'bun:test';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { BrowserPage } from './lib/cdp.ts';
import { pairingUrlOf, startCore, type RunningCore } from './lib/core.ts';
import { mobileAction, screensSettled } from './lib/mobile.ts';
import { connect } from '../../packages/core/src/client.ts';

/*
 * The phone's way in on a real core: the Tailscale switch against a fake CLI
 * (never the machine's own), the QR code of "Add a device", a loopback link that
 * draws none, and the recovery screen a removed phone gets, narrow and wide. Captures go to
 * `.artifacts`, or to `BOITE_E2E_CAPTURES` when set.
 */

const FAKE_CLI = join(import.meta.dir, '..', '..', 'packages', 'core', 'test', 'fixtures', 'fake-tailscale.ts');
const DNS = 'skoll-test.tail0000.ts.net';
const captures = process.env['BOITE_E2E_CAPTURES'] ?? join(import.meta.dir, '.artifacts');
const id = (name: string) => `[data-testid="${name}"]`;
/** The link "Add a device" shows, as its panel carries it. */
const LINK = `document.querySelector('[data-testid="add-device"]')?.dataset.link ?? ''`;

let core: RunningCore;
let desk: BrowserPage;
let stateDir: string;
let statePath: string;

const DESKTOP = { width: 1280, height: 860, deviceScaleFactor: 1, mobile: false };
const PHONE = { width: 390, height: 844, deviceScaleFactor: 1, mobile: true };

function writeState(serve: Record<string, unknown> = {}): void {
  writeFileSync(statePath, JSON.stringify({
    status: { BackendState: 'Running', Self: { DNSName: `${DNS}.` }, CertDomains: [DNS], CurrentTailnet: { MagicDNSEnabled: true } },
    serve,
  }));
}

/** The fake CLI as one program, which any core can start. On Windows a script is none: there the core has to know Bun. */
function fakeCli(folder: string): string {
  if (process.platform === 'win32') return FAKE_CLI;
  const program = join(folder, 'tailscale');
  writeFileSync(program, `#!/bin/sh\nexec '${process.execPath}' '${FAKE_CLI}' "$@"\n`);
  chmodSync(program, 0o755);
  return program;
}

async function capture(page: BrowserPage, name: string): Promise<void> {
  await page.settleAnimations();
  await page.screenshot(join(captures, name));
}

async function scrollTo(page: BrowserPage, selector: string): Promise<void> {
  await page.evaluate(`document.querySelector('${selector}')?.scrollIntoView({ block: 'start' })`);
  await Bun.sleep(150);
}

beforeAll(async () => {
  mkdirSync(captures, { recursive: true });
  stateDir = mkdtempSync(join(tmpdir(), 'boite-e2e-tailscale-'));
  statePath = join(stateDir, 'state.json');
  writeState();
  core = await startCore({ env: { BOITE_TAILSCALE_CLI: fakeCli(stateDir), FAKE_TAILSCALE_STATE: statePath } });
  desk = await BrowserPage.launch({ url: pairingUrlOf(core) });
  await desk.send('Emulation.setDeviceMetricsOverride', DESKTOP);
}, 60_000);

afterAll(async () => {
  await desk?.close();
  await core?.stop();
}, 30_000);

test('the Tailscale switch serves the core, the links follow it, and 443 held by another target is replaced only when confirmed', async () => {
  await desk.waitFor(`document.querySelector('${id('nav-settings')}')`);
  await desk.click(id('nav-settings'));
  // The switch is on Advanced, with the rest of how a phone reaches this machine.
  await desk.waitFor(`document.querySelector('${id('settings-tab-advanced')}')`);
  await desk.click(id('settings-tab-advanced'));
  await desk.waitFor(`document.querySelector('${id('tailscale-access')}[data-state="off"]')`);
  await scrollTo(desk, id('tailscale-access'));
  await capture(desk, 'tailscale-off-desktop.png');

  // Turned on, it opens Machines on the group card, the new address's link and code drawn.
  await desk.click(id('tailscale-enable'));
  await desk.waitFor(`document.querySelector('${id('machines-page')}') && document.querySelector('${id('group-card')}')`);
  await desk.waitFor(`(${LINK}).startsWith('https://${DNS}/?grant=')`);
  await desk.waitFor(`!!document.querySelector('${id('add-device-qr')} svg')`);
  expect(await desk.text(id('add-device'))).toContain('Scan with your phone');
  expect(readFileSync(`${statePath}.log`, 'utf8')).toContain(`serve --bg --https=443 http://127.0.0.1:${core.port}`);
  await scrollTo(desk, id('add-device'));
  await capture(desk, 'add-device-desktop.png');
  await desk.click(id('settings-tab-advanced'));
  await desk.waitFor(`document.querySelector('${id('tailscale-access')}[data-state="on"]')`);
  await scrollTo(desk, id('tailscale-access'));
  await capture(desk, 'tailscale-on-desktop.png');

  // Off: nothing served, and the public URL it set goes with it.
  await desk.click(id('tailscale-disable'));
  await desk.waitFor(`document.querySelector('${id('confirm-dialog')}')`);
  await desk.click(id('confirm-ok'));
  await desk.waitFor(`document.querySelector('${id('tailscale-access')}[data-state="off"]')`);
  expect(readFileSync(`${statePath}.log`, 'utf8')).toContain('serve --https=443 off');
  await desk.click(id('settings-tab-machines'));
  await desk.waitFor(`document.querySelector('${id('group-add-device')}')`);
  await desk.click(id('group-add-device'));
  await desk.waitFor(`(${LINK}).startsWith(${JSON.stringify(`${core.url}/?grant=`)})`);
  await desk.click(id('settings-tab-advanced'));
  await desk.waitFor(`document.querySelector('${id('tailscale-refresh')}')`);

  // Something else on 443: named, and replaced only after the dialog.
  writeState({ TCP: { 443: { HTTPS: true } }, Web: { [`${DNS}:443`]: { Handlers: { '/': { Proxy: 'http://127.0.0.1:17338' } } } } });
  await desk.click(id('tailscale-refresh'));
  await desk.waitFor(`document.querySelector('${id('tailscale-access')}[data-state="conflict"]')`);
  expect(await desk.text(id('tailscale-state'))).toContain('http://127.0.0.1:17338');
  await scrollTo(desk, id('tailscale-access'));
  await capture(desk, 'tailscale-conflict-desktop.png');
  await desk.click(id('tailscale-replace'));
  await desk.waitFor(`document.querySelector('${id('confirm-dialog')}')`);
  await capture(desk, 'tailscale-replace-confirm-desktop.png');
  await desk.click(id('confirm-cancel'));
  await desk.waitFor(`!document.querySelector('${id('confirm-dialog')}')`);
  expect(JSON.parse(readFileSync(statePath, 'utf8')).serve.Web[`${DNS}:443`].Handlers['/'].Proxy).toBe('http://127.0.0.1:17338');

  writeState();
  await desk.click(id('tailscale-refresh'));
  await desk.waitFor(`document.querySelector('${id('tailscale-access')}[data-state="off"]')`);
}, 90_000);

test('a loopback link draws no code, and a public address draws one', async () => {
  // This core listens on loopback: its link reaches nothing but this computer, so no QR code and no title asking to scan one.
  await desk.click(id('settings-tab-machines'));
  await desk.waitFor(`document.querySelector('${id('group-card')}')`);
  await scrollTo(desk, id('group-card'));
  // The previous test leaves a link on show: close it, so what follows is the new link's.
  await desk.evaluate(`document.querySelector('${id('add-device-close')}')?.click()`);
  await desk.waitFor(`!document.querySelector('${id('add-device')}')`);
  await desk.click(id('group-add-device'));
  await desk.waitFor(`(${LINK}).includes('127.0.0.1') && !!document.querySelector('${id('lan-reach')}')`);
  expect(await desk.evaluate(`!document.querySelector('${id('add-device-qr')}') && !document.querySelector('${id('add-device')}').textContent.includes('Scan with your phone')`)).toBe(true);
  await desk.click(id('add-device-close'));
  // With a public address the link reaches a phone: the QR code is drawn.
  const owner = await connect(core.url, core.token);
  await owner.call('settings.set', { publicUrl: 'https://boite.example.com' });
  try {
    await desk.click(id('group-add-device'));
    await desk.waitFor(`(${LINK}).startsWith('https://boite.example.com/?grant=') && !!document.querySelector('${id('add-device-qr')} svg')`);
    await desk.click(id('add-device-close'));
  } finally {
    await owner.call('settings.set', { publicUrl: null });
    owner.close();
  }
}, 60_000);

test('the installed phone app is added with a pasted link, and a removed one gets the recovery screen, narrow and wide', async () => {
  const phone = await BrowserPage.launch({ url: 'about:blank' });
  try {
    await phone.send('Emulation.setDeviceMetricsOverride', PHONE);
    await phone.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    // A home-screen app, as iOS says it: `navigator.standalone`.
    await phone.send('Page.addScriptToEvaluateOnNewDocument', { source: `Object.defineProperty(navigator, 'standalone', { value: true, configurable: true })` });
    await phone.navigate(`${core.url}/`);
    await phone.waitFor(`document.querySelector('${id('mobile-connect')}') && document.querySelector('${id('machine-paste-open')}')`);
    expect(await phone.text(id('mobile-pair-hint'))).toContain('Camera app');
    await capture(phone, 'pair-installed-phone.png');

    const owner = await connect(core.url, core.token);
    try {
      const minted = await owner.call('group.addDevice', {});
      // A phone whose camera cannot read the code pastes the link the computer sent it.
      await phone.click(id('machine-paste-open'));
      await phone.waitFor(`document.querySelector('${id('machine-paste-form')} ${id('machine-link')}')`);
      await phone.type(id('machine-link'), minted.url);
      await phone.waitFor(`!!document.querySelector('${id('machine-link-target')}')`);
      await capture(phone, 'pair-link-entry-phone.png');
      await phone.click(id('machine-add'));
      await phone.waitFor(`!document.querySelector('${id('mobile-connect')}')`, 20_000);
      const sessions = await owner.call('sessions.list', {});
      expect(sessions.map((session) => session.role)).toEqual(['device']);
      const devices = (await owner.call('group.get', {}))?.devices ?? [];
      // Named after its system and browser (lib/device.ts `deviceName`), so two phones read apart.
      expect(devices.map((device) => device.name)).toEqual([expect.stringMatching(/^(Windows|Linux|macOS) · Chrome$/)]);

      // Reload so the active socket uses the signed device key saved by admission.
      await phone.reload();
      await phone.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`);
      // Removed from the group on the computer: the recovery screen, not a stale page.
      await owner.call('group.revokeDevice', { id: devices[0]!.id });
      await phone.waitFor(`document.querySelector('${id('mobile-connect')}')`, 20_000);
      await capture(phone, 'recovery-revoked-phone.png');
      // Held sideways, a phone keeps the phone's screen (App.svelte): its recovery, not the wide one.
      await phone.send('Emulation.setDeviceMetricsOverride', { width: 844, height: 390, deviceScaleFactor: 1, mobile: true });
      await phone.waitFor(`document.querySelector('${id('mobile-connect')}') && !document.querySelector('${id('wide-recovery')}') && document.querySelector('${id('machine-scan')}')`);
      await capture(phone, 'recovery-revoked-landscape.png');
      await phone.send('Emulation.setDeviceMetricsOverride', DESKTOP);
      await phone.waitFor(`document.querySelector('${id('wide-recovery')}')`);
      await capture(phone, 'recovery-revoked-desktop.png');

      // From the wide screen too, a fresh link pairs again.
      const again = await owner.call('group.addDevice', {});
      await phone.click(id('machine-paste-open'));
      await phone.waitFor(`document.querySelector('${id('machine-paste-form')} ${id('machine-link')}')`);
      await phone.type(id('machine-link'), again.url);
      await phone.click(id('machine-add'));
      await phone.waitFor(`!document.querySelector('${id('wide-recovery')}') || document.querySelector('${id('machine-paste-form')} [role=alert]')`, 20_000);
      expect(await phone.evaluate(`document.querySelector('${id('machine-paste-form')} [role=alert]')?.textContent ?? null`)).toBeNull();
      const replacement = (await owner.call('group.get', {}))?.devices ?? [];
      expect(replacement).toHaveLength(1);
      expect(replacement[0]?.id).not.toBe(devices[0]!.id);

      // Settings offers the link form as the active device disconnects. The
      // saved key is cleared only after the core signs its refusal on reconnect.
      await phone.send('Emulation.setDeviceMetricsOverride', PHONE);
      await mobileAction(phone, 'mobile-settings');
      await phone.waitFor(screensSettled);
      await phone.click(id('mobile-settings-connection'));
      await phone.waitFor(`document.querySelector('${id('group-device')}')`);
      await phone.waitFor(screensSettled);
      const fresh = await owner.call('group.addDevice', {});
      await owner.call('group.revokeDevice', { id: replacement[0]!.id });
      await phone.waitFor(`document.querySelector('${id('machine-paste-open')}')`);
      await phone.waitFor("localStorage.getItem('boite.device') === null", 20_000);
      await capture(phone, 'repair-while-in-settings-phone.png');
      expect(await phone.evaluate("localStorage.getItem('boite.device') === null")).toBe(true);
      await phone.click(id('machine-paste-open'));
      await phone.waitFor(`document.querySelector('${id('machine-paste-form')} ${id('machine-link')}')`);
      await phone.type(id('machine-link'), fresh.url);
      await phone.click(id('machine-add'));
      await phone.waitFor(`document.querySelector('${id('machine-card-status')}')?.classList.contains('ready') || document.querySelector('${id('machine-paste-form')} [role=alert]')`);
      expect(await phone.evaluate(`document.querySelector('${id('machine-paste-form')} [role=alert]')?.textContent ?? null`)).toBeNull();

      // The app was offline when its key was revoked and opens the new grant before any signed hello can clear it.
      const [offline] = (await owner.call('group.get', {}))?.devices ?? [];
      expect(await phone.evaluate("localStorage.getItem('boite.device') !== null")).toBe(true);
      await phone.navigate('about:blank');
      await owner.call('group.revokeDevice', { id: offline!.id });
      await phone.navigate((await owner.call('group.addDevice', {})).url);
      await phone.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready' || document.querySelector('${id('error-toast')}')?.textContent.includes('removed from the group')`);
      expect(await phone.evaluate(`document.querySelector('${id('status-connection')}')?.dataset.state`)).toBe('ready');
      const [back] = (await owner.call('group.get', {}))?.devices ?? [];
      expect(back?.id).toBeDefined();
      expect(back?.id).not.toBe(offline!.id);
    } finally {
      owner.close();
    }
  } finally {
    await phone.close();
  }
}, 120_000);
