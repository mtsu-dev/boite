import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';
let server: { close(): Promise<void> };
let page: BrowserPage;
beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, showTour: true });
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`document.querySelector('[data-testid="nav-settings"]')`);
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);
const card = '[data-testid="telemetry-settings"]';
test('owner controls consent on desktop and phone; captures both layouts', async () => {
  // The tour asks nothing about analytics: the question waits for a quiet moment after it.
  await page.waitFor(`document.querySelector('[data-testid="onboarding-next"]')`);
  for (const step of ['welcome', 'profile', 'agents', 'usage', 'reach', 'quiet']) {
    await page.click(`[data-testid="onboarding-dot-${step}"]`);
    expect(await page.evaluate(`document.querySelectorAll('[data-testid^="onboarding-telemetry"], [data-testid="telemetry-ask"]').length`)).toBe(0);
  }
  await page.click('[data-testid="onboarding-skip"]');
  await page.waitFor(`!document.querySelector('[data-testid="onboarding"]')`);
  expect(await page.evaluate(`document.querySelector('[data-testid="telemetry-ask"]')`)).toBe(null);
  // A first answer that has come back, then a few calm seconds: the card arrives in the corner.
  await page.type('[data-testid=composer-input]', 'Add a contact form');
  await page.click('[data-testid=composer-send]');
  await page.waitFor(`document.querySelector('[data-testid="telemetry-ask"]')`, 30_000);
  const ask = '[data-testid="telemetry-ask"]';
  expect(await page.evaluate(`document.querySelector('${ask} [data-testid="telemetry-ask-notice"]').textContent`)).toContain('Help improve Boite?');
  expect(await page.evaluate(`document.querySelector('${ask} [data-testid="telemetry-ask-fine"]').textContent`)).toContain('Your choice is counted anonymously (except turning analytics off).');
  // What the choice sends sits under the reason, then the three answers in a row.
  expect(await page.evaluate(`['fine', 'basic', 'enhanced', 'off'].map(id => document.querySelector('[data-testid="telemetry-ask-' + id + '"]')).every((node, i, all) => i === 0 || all[i - 1].compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING)`)).toBe(true);
  // It never sits on the message box.
  const apart = `(() => { const a = document.querySelector('${ask}').getBoundingClientRect(), c = document.querySelector('[data-testid=composer-input]').getBoundingClientRect(); return a.bottom <= c.top || a.right <= c.left || a.left >= c.right || a.top >= c.bottom; })()`;
  expect(await page.evaluate(apart)).toBe(true);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts/telemetry-ask-desktop.png'));

  // In French on a phone, after a reload: the next quiet moment asks again, above the message box.
  await page.evaluate(`localStorage.setItem('boite.locale', 'fr')`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.reload();
  await page.waitFor(`document.querySelector('[data-testid=composer-input]')`);
  await page.type('[data-testid=composer-input]', 'Ajoute un formulaire');
  await page.click('[data-testid=composer-send]');
  await page.waitFor(`document.querySelector('${ask}')`, 30_000);
  expect(await page.evaluate(`document.querySelector('${ask} [data-testid="telemetry-ask-notice"]').textContent`)).toContain('Aider à améliorer Boite ?');
  expect(await page.evaluate(`document.querySelector('${ask} [data-testid="telemetry-ask-fine"]').textContent`)).toContain('Votre choix est compté anonymement (sauf pour le refus).');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  expect(await page.evaluate(`(() => { const r = document.querySelector('${ask}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0; })()`)).toBe(true);
  expect(await page.evaluate(apart)).toBe(true);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts/telemetry-ask-phone-fr.png'));
  // Later puts it away for good on this device, and sends nothing.
  await page.click('[data-testid="telemetry-ask-later"]');
  await page.waitFor(`!document.querySelector('${ask}')`);
  expect(await page.evaluate(`localStorage.getItem('boite.telemetryAsk') !== null`)).toBe(true);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1400, height: 1000, deviceScaleFactor: 1, mobile: false });
  await page.click('[data-testid="nav-settings"]');
  await page.click('[data-testid="settings-tab-general"]');
  await page.waitFor(`document.querySelector('${card} input')`);
  // The card's notice is the "i" beside its title: a click pins its text open.
  await page.click(`${card} [data-testid="telemetry-choice-notice"]`);
  await page.waitFor(`document.querySelector('[data-testid="telemetry-choice-notice-text"]')`);
  expect(await page.evaluate(`document.querySelector('[data-testid="telemetry-choice-notice-text"]').textContent`)).toContain('sauf pour le refus');
  await page.click(`${card} [data-testid="telemetry-choice-notice"]`);
  await page.waitFor(`!document.querySelector('[data-testid="telemetry-choice-notice-text"]')`);
  // Putting the question away is not a pick: both switches stay off and the card says nothing is sent.
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${card} input')).map(x => x.checked)`)).toEqual([false, false]);
  expect(await page.evaluate(`document.querySelector('${card} [data-testid="telemetry-undecided"]')?.textContent`)).toContain("Rien n'est envoyé tant que vous n'avez pas choisi");
  await page.evaluate(`document.querySelector('${card}').scrollIntoView(); document.fonts.ready`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts/telemetry-undecided-desktop.png'));
  await page.click(`${card} input`);
  await page.waitFor(`document.querySelector('${card} input').checked`);
  expect(await page.evaluate(`!!document.querySelector('${card} [data-testid="telemetry-undecided"]')`)).toBe(false);
  await page.evaluate(`document.querySelectorAll('${card} input')[1].click()`);
  await page.waitFor(`document.querySelectorAll('${card} input')[1].checked`);
  await page.evaluate(`document.querySelector('${card}').scrollIntoView(); document.fonts.ready`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts/telemetry-desktop.png'));
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  // Privacy is a card at the foot of the phone's General page, the page the desktop left open.
  await page.waitFor(`document.querySelector('[data-testid="mobile-settings-general"] ${card} input')`);
  await page.evaluate(`document.querySelector('${card}').scrollIntoView(); document.fonts.ready`);
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.screenshot(join(import.meta.dir, '.artifacts/telemetry-phone.png'));
  await page.click(`${card} input`);
  await page.waitFor(`Array.from(document.querySelectorAll('${card} input')).every(x => !x.checked)`);
  await page.waitFor(`!document.querySelectorAll('${card} input')[1].disabled && document.querySelector('${card} .actions button')`);
  await page.click(`${card} .actions button`);
  await page.waitFor(`!document.querySelectorAll('${card} input')[1].disabled && !document.querySelector('${card} .actions button')`);
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${card} input')).map(x => x.checked)`)).toEqual([false, false]);
}, 30_000);
