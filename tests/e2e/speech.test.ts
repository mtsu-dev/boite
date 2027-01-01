import { mobileAction, newMobileThread, openSettings, screensSettled } from './lib/mobile.ts';
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { createRequire } from 'node:module';
import { BrowserPage, freePort } from './lib/cdp.ts';
const requireUi = createRequire(join(import.meta.dir, '../../packages/ui/package.json'));
const { build, preview } = await import(requireUi.resolve('vite'));
let server: Awaited<ReturnType<typeof preview>>;
let page: BrowserPage;
let url: string;
const id = (name: string) => `[data-testid="${name}"]`;
beforeAll(async () => {
  const port = await freePort(); url = `http://127.0.0.1:${port}`;
  const root = join(import.meta.dir, '../../packages/ui');
  const outDir = join(import.meta.dir, '.artifacts/speech-ui');
  // A test-only bundle keeps fixtures while avoiding dev-server reloads mid-recording.
  await build({ root, define: { 'import.meta.env.DEV': 'true' }, build: { outDir, emptyOutDir: true }, logLevel: 'error' });
  server = await preview({ root, build: { outDir }, preview: { host: '127.0.0.1', port, strictPort: true }, logLevel: 'error' });
  page = await BrowserPage.launch({ url: `${url}/?fake=1&open=recent` });
  await page.waitFor(`document.querySelector('${id('dictation-start')}')`);
  // Exercise the real AudioWorklet and resampler without touching a physical microphone.
  await installMicrophone();
// This hook builds its own bundle before launching the browser; recording tests keep their own deadlines.
}, 60_000);

async function installMicrophone() {
  await page.evaluate(`window.__audioFixtures = new Set(); window.__stoppedTracks = 0; window.__microphoneRequests = [];
  navigator.mediaDevices.enumerateDevices = async () => [
    {kind:'audioinput',deviceId:'usb-input',label:'USB microphone'},
    {kind:'audioinput',deviceId:'headset-input',label:'Headset microphone'}
  ];
  navigator.mediaDevices.getUserMedia = async (constraints) => {
    window.__microphoneRequests.push(constraints);
    const context = new AudioContext({sinkId: {type:'none'}}); await context.resume();
    const oscillator = context.createOscillator(); oscillator.frequency.value = 220;
    const gain = context.createGain(); gain.gain.value = 0.08;
    const destination = context.createMediaStreamDestination(); oscillator.connect(gain); gain.connect(destination); oscillator.start();
    const fixture = {context, oscillator, gain, destination}; window.__audioFixtures.add(fixture);
    for (const track of destination.stream.getTracks()) {
      const stop = track.stop.bind(track); track.stop = () => { window.__stoppedTracks++; stop(); oscillator.stop(); window.__audioFixtures.delete(fixture); if (context.state !== 'closed') void context.close(); };
    }
    return destination.stream;
  }`);
}
afterAll(async () => {
  try { await page?.close(); }
  finally { if (server) await new Promise<void>((resolve, reject) => server.httpServer.close((error?: Error) => error ? reject(error) : resolve())); }
}, 30_000);

async function capture(name: string) {
  await page.evaluate(`document.fonts.ready`);
  await page.settleAnimations();
  await page.screenshot(join(import.meta.dir, '.artifacts', name));
}
async function type(value: string) {
  await page.evaluate(`(() => { const el = document.querySelector('${id('composer-input')}'); el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', {bubbles:true})); })()`);
}
/** Back to the chat; on a phone through the list, reopening the draft written as `draft` when there is one, else a new one. */
async function leaveSettings(draft?: string) {
  if (await page.evaluate(`!!document.querySelector('${id('settings-back')}')`)) await page.click(id('settings-back'));
  else {
    await mobileAction(page, 'mobile-conversations');
    const row = `[...document.querySelectorAll('${id('draft-row')}')].find(row => row.title === ${JSON.stringify(draft ?? '')})`;
    if (draft) { await page.waitFor(`!!${row}`); await page.evaluate(`${row}.click()`); }
    else await newMobileThread(page);
  }
  // On a phone the conversation slides in over the list: the bar is measured where it stops.
  await page.waitFor(`document.querySelector('${id('composer-input')}') && ${screensSettled}`);
}
/** The draft's worktree switch in the composer's "+" menu: 'true', 'false', or null when the menu has none. Leaves the menu closed. */
async function worktreeChoice(): Promise<string | null> {
  if (!await page.evaluate(`!!document.querySelector('${id('composer-options-sheet')}')`)) await page.click(id('composer-options'));
  await page.waitFor(`document.querySelector('${id('composer-options-sheet')}')`);
  const value = await page.evaluate<string | null>(`document.querySelector('${id('composer-worktree')}')?.getAttribute('aria-checked') ?? null`);
  await page.evaluate(`document.querySelector('${id('composer-options-sheet')}').dispatchEvent(new KeyboardEvent('keydown', {key:'Escape',bubbles:true}))`);
  await page.waitFor(`!document.querySelector('${id('composer-options-sheet')}')`);
  return value;
}
/** Where every button of the composer's bar sits, the dictation's floating menu aside. */
const barLayout = `[...document.querySelectorAll('${id('composer')} .bar button')].filter(button => button.getClientRects().length && !button.closest('${id('dictation-panel')}')).map(button => { const r = button.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width), Math.round(r.height)].join(); })`;
async function record() {
  const before = await page.evaluate<string[]>(barLayout);
  await page.send('Runtime.evaluate', { expression: `document.querySelector('${id('dictation-start')}').click()`, userGesture: true });
  await page.waitFor(`['recording','error'].includes(document.querySelector('${id('dictation')}')?.dataset.phase)`);
  expect(await page.evaluate(`document.querySelector('${id('dictation')}')?.textContent`)).toContain('Listening');
  await page.send('HeapProfiler.collectGarbage', {});
  try { await page.waitFor(`Number(document.querySelector('[data-testid="dictation"] .duration')?.textContent.split(':')[1]) >= 1`); } catch (error) { console.log(await page.evaluate(`({dictation: document.querySelector('[data-testid="dictation"]')?.outerHTML, contexts: [...window.__audioFixtures].map(f => ({state:f.context.state, time:f.context.currentTime})), hidden:document.hidden})`)); throw error; }
  await page.waitFor(`document.querySelector('${id('composer-input')}').value.includes('Please add a test')`);
  expect(await page.evaluate(`document.querySelector('${id('dictation')}').getBoundingClientRect().height <= 44`)).toBe(true);
  // The spectrum draws what the microphone hears: resting bars are a dot, the fixture's tone lifts some well above it.
  await page.waitFor(`(() => {
    const canvas = document.querySelector('${id('dictation-spectrum')}');
    if (!canvas?.width || canvas.dataset.mode !== 'live') return false;
    const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
    let top = canvas.height, bottom = -1;
    for (let y = 0; y < canvas.height; y++) for (let x = 0; x < canvas.width; x++) if (pixels[(y * canvas.width + x) * 4 + 3] > 0) { top = Math.min(top, y); bottom = Math.max(bottom, y); }
    return bottom - top > canvas.height * 0.4;
  })()`);
  // The recording's menu floats beside the microphone: the bin is in it, inside the window, and nothing in the bar moved.
  expect(await page.evaluate(`!!document.querySelector('${id('dictation-panel')} ${id('dictation-cancel')}')`)).toBe(true);
  expect(await page.evaluate(`(() => { const r = document.querySelector('${id('dictation-panel')}').getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()`)).toBe(true);
  expect(await page.evaluate<string[]>(barLayout)).toEqual(before);
  expect(await page.evaluate(`!!document.querySelector('${id('dictation-stop')} svg')`)).toBe(true);
}
test('dictation writes in the box while it listens, without sending or overwriting typed text, and one undo takes it back', async () => {
  await type('Existing draft.');
  await capture('speech-desktop-idle.png');
  await record();
  const spoken = await page.evaluate<string>(`document.querySelector('${id('composer-input')}').value`);
  expect(spoken).toStartWith('Existing draft. Please add a test');
  await capture('speech-desktop-recording.png');
  expect(await page.evaluate(`document.querySelector('${id('composer-send')}').disabled`)).toBe(true);
  await type(`${spoken} Typed while talking.`);
  await page.click(id('dictation-stop'));
  await page.waitFor(`document.querySelector('${id('dictation')}').dataset.phase === 'idle'`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Existing draft. Please add a test for this change. Typed while talking.');
  expect(await page.evaluate('window.__stoppedTracks')).toBeGreaterThan(0);
  await type('Existing draft.');
  await record();
  await page.click(id('dictation-stop'));
  await page.waitFor(`document.querySelector('${id('dictation')}').dataset.phase === 'idle'`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Existing draft. Please add a test for this change.');
  await page.evaluate(`document.querySelector('${id('composer-input')}').dispatchEvent(new InputEvent('beforeinput', { inputType: 'historyUndo', bubbles: true, cancelable: true }))`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Existing draft.');
}, 30_000);

test('phone dictation fits, cancels with Escape, and does not change the draft', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await type('Keep this draft.'); await capture('speech-phone-idle.png'); await record(); await capture('speech-phone-recording.png');
  for (const width of [320, 390, 430]) {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 844, deviceScaleFactor: 1, mobile: true });
    expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
    expect(await page.evaluate(`(() => {
      const chips = document.querySelector('.composer .chips').getBoundingClientRect();
      return [...document.querySelectorAll('.composer .chips button')].filter(button => button.getClientRects().length).every(button => {
        const r = button.getBoundingClientRect();
        return r.left >= chips.left && r.right <= chips.right && r.top >= chips.top && r.bottom <= chips.bottom;
      });
    })()`)).toBe(true);
    // The menu follows the window's resize event back inside it at every width.
    await page.waitFor(`(() => { const r = document.querySelector('${id('dictation-panel')}').getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()`);
    if (width === 320) await capture('speech-phone-narrow-recording.png');
  }
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.evaluate(`window.dispatchEvent(new KeyboardEvent('keydown', {key:'Escape',bubbles:true}))`);
  await page.waitFor(`!!document.querySelector('${id('dictation-start')}')`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Keep this draft.');
}, 30_000);

test('phone options change effort and permissions without losing the draft', async () => {
  // Effort and the permission are chips of the phone composer, each with its own popover.
  const effortMenu = id('composer-effort-menu');
  const modeMenu = id('composer-mode-menu');
  await page.click(id('composer-effort'));
  await page.waitFor(`document.querySelector('${effortMenu} ${id('effort-track')}')`);
  await capture('speech-phone-options.png');
  // A pick keeps the popover open; the phone's back closes it.
  await page.click(`${effortMenu} [data-dot="low"]`);
  await page.waitFor(`document.querySelector('${effortMenu} ${id('effort-track')}')?.getAttribute('aria-valuetext') === 'Low'`);
  await page.evaluate('history.back()');
  await page.waitFor(`!document.querySelector('${effortMenu}')`);
  await page.click(id('composer-mode'));
  await page.waitFor(`document.querySelector('${modeMenu}')?.matches(':popover-open')`);
  await page.click(`${modeMenu} [data-value="acceptEdits"]`);
  await page.waitFor(`!document.querySelector('${modeMenu}')`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Keep this draft.');
  // Reopened, both popovers still hold the picks.
  await page.click(id('composer-effort'));
  await page.waitFor(`document.querySelector('${effortMenu} ${id('effort-track')}')?.getAttribute('aria-valuetext') === 'Low'`);
  await page.evaluate('history.back()');
  await page.waitFor(`!document.querySelector('${effortMenu}')`);
  await page.click(id('composer-mode'));
  await page.waitFor(`document.querySelector('${modeMenu}')?.matches(':popover-open')`);
  expect(await page.evaluate(`document.querySelector('${modeMenu} [data-value="acceptEdits"]').getAttribute('aria-checked')`)).toBe('true');
  await page.evaluate(`document.querySelector('${modeMenu}').dispatchEvent(new KeyboardEvent('keydown', {key:'Escape',bubbles:true}))`);
  await page.waitFor(`!document.querySelector('${modeMenu}')`);
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Keep this draft.');
  await page.evaluate(`document.documentElement.dataset.theme = 'light'`);
  await capture('speech-phone-light.png');
  await page.evaluate(`delete document.documentElement.dataset.theme`);
}, 15_000);

test('phone draft options preserve worktree choice and close when returning to desktop', async () => {
  await newMobileThread(page);
  await type('A new task.');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 320, height: 600, deviceScaleFactor: 1, mobile: true });
  await page.click(id('composer-options'));
  await page.click(id('composer-worktree'));
  await page.waitFor(`document.querySelector('${id('composer-worktree')}')?.getAttribute('aria-checked') === 'true' && ${screensSettled}`);
  expect(await page.evaluate(`(() => { const r=document.querySelector('${id('composer-options-sheet')}').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight; })()`)).toBe(true);
  await capture('speech-phone-draft-options.png');
  // One menu serves both widths: on the desktop it is no longer a phone sheet, with no backdrop left behind.
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`!document.querySelector('${id('composer-options-sheet')}')?.dataset.mobileSheet && !document.querySelector('.mobile-sheet-backdrop')`);
  expect(await worktreeChoice()).toBe('true');
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('A new task.');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
}, 15_000);

test('voice settings save API selection, hide credentials on reload, and fit phone and desktop', async () => {
  await openSettings(page);
  await page.click(id('settings-tab-voice'));
  await page.waitFor(`document.querySelector('${id('voice-settings')}')?.textContent.includes('Ready')`);
  expect(await page.evaluate(`document.querySelector('${id('voice-api')}')`)).toBeNull();
  await capture('speech-phone-settings.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`document.querySelector('${id('voice-local')}')`);
  expect(await page.evaluate(`Array.from(document.querySelectorAll('${id('voice-models')} > .models > .model')).map(row => row.dataset.testid)`)).toEqual([
    'voice-model-cohere-nano', 'voice-model-parakeet-v3', 'voice-model-nemotron-streaming', 'voice-model-tinyasr',
  ]);
  await page.evaluate(`document.querySelector('${id('voice-models')}').scrollIntoView({block:'center'})`);
  await capture('speech-desktop-models.png');
  // Choosing the engine applies it at once; the keys wait for their own button.
  await page.click(id('voice-api'));
  await page.waitFor(`document.querySelector('${id('voice-api')}')?.getAttribute('aria-checked') === 'true' && document.querySelector('${id('voice-status')}')?.dataset.state === 'api'`);
  await page.evaluate(`const input = document.querySelector('${id('voice-groq-key')}'); input.value = 'fixture-only'; input.dispatchEvent(new Event('input', {bubbles:true}));`);
  await page.click(id('voice-save'));
  await page.waitFor(`document.querySelector('${id('voice-status')}')?.dataset.state === 'ready'`);
  expect(await page.evaluate(`document.querySelector('${id('voice-groq-key')}').value`)).toBe('');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  await capture('speech-desktop-settings.png');
  for (const provider of ['OpenRouter', 'Groq']) {
    await page.evaluate(`Array.from(document.querySelectorAll('.segmented button')).find(button => button.textContent === ${JSON.stringify(provider)}).click()`);
    await page.waitFor(`Array.from(document.querySelectorAll('.segmented button')).find(button => button.textContent === ${JSON.stringify(provider)})?.getAttribute('aria-checked') === 'true'`);
    await capture(`speech-provider-${provider.toLowerCase()}.png`);
  }
  await page.click(id('voice-local'));
  await page.waitFor(`document.querySelector('${id('voice-status')}')?.dataset.state === 'ready' && document.querySelector('${id('voice-local')}')?.getAttribute('aria-checked') === 'true'`);
  expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
  expect(page.errors()).toEqual([]);
}, 30_000);

test('device voice settings select and test the microphone, stop capture, and persist disabling dictation', async () => {
  await page.click(id('voice-microphone'));
  await page.click(`${id('voice-microphone-menu')} [data-value="usb-input"]`);
  expect(await page.text(id('voice-microphone'))).toContain('USB microphone');
  await page.send('Runtime.evaluate', { expression: `document.querySelector('${id('voice-microphone-test')}').click()`, userGesture: true });
  await page.waitFor(`document.querySelector('${id('voice-microphone-level')}').value > 0.1`);
  expect(await page.evaluate('window.__microphoneRequests.at(-1).audio.deviceId.exact')).toBe('usb-input');
  await page.evaluate('window.__audioFixtures.forEach(fixture => fixture.gain.gain.value = 0)');
  await page.waitFor(`document.querySelector('${id('voice-microphone-level')}').value < 0.01`);
  await page.evaluate('window.__audioFixtures.forEach(fixture => fixture.gain.gain.value = 0.08)');
  await page.waitFor(`document.querySelector('${id('voice-microphone-level')}').value > 0.1`);
  await capture('speech-desktop-microphone-test.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.waitFor('window.__audioFixtures.size === 0');
  await page.send('Runtime.evaluate', { expression: `document.querySelector('${id('voice-microphone-test')}').click()`, userGesture: true });
  await page.waitFor(`document.querySelector('${id('voice-microphone-level')}').value > 0.1`);
  await capture('speech-phone-microphone-test.png');
  expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  await page.click(id('voice-microphone'));
  await page.click(`${id('voice-microphone-menu')} [data-value="headset-input"]`);
  await page.waitFor(`window.__microphoneRequests.at(-1).audio.deviceId.exact === 'headset-input' && document.querySelector('${id('voice-microphone-level')}').value > 0.1`);
  expect(await page.evaluate('window.__audioFixtures.size')).toBe(1);
  await page.click(id('voice-microphone-test'));
  await page.waitFor('window.__audioFixtures.size === 0');
  expect(await page.evaluate(`document.querySelector('${id('voice-microphone-level')}').value`)).toBe(0);
  // Paired devices can use their own input controls without editing the core's engine.
  expect(await page.evaluate(`!!document.querySelector('${id('voice-enabled')}')`)).toBe(true);
  await leaveSettings();
  await record();
  expect(await page.evaluate('window.__microphoneRequests.at(-1).audio.deviceId.exact')).toBe('headset-input');
  // A change from another window must cancel a running recording as well as hide its button.
  await page.evaluate(`localStorage.setItem('boite.voice', JSON.stringify({enabled:false,microphoneId:'headset-input'})); window.dispatchEvent(new StorageEvent('storage',{key:'boite.voice'}));`);
  await page.waitFor(`!document.querySelector('${id('dictation')}') && window.__audioFixtures.size === 0`);
  expect(await page.evaluate(`!!document.querySelector('${id('dictation-error')}')`)).toBe(false);
  await page.navigate(`${url}/?fake=1&open=recent`);
  await page.waitFor(`document.querySelector('${id('composer-input')}')`);
  expect(await page.evaluate(`!!document.querySelector('${id('dictation')}')`)).toBe(false);
  await capture('speech-phone-voice-disabled.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  await capture('speech-desktop-voice-disabled.png');
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await installMicrophone();
  await openSettings(page);
  await page.click(id('settings-tab-voice'));
  await page.waitFor(`document.querySelector('${id('voice-enabled')}')`);
  expect(await page.evaluate(`document.querySelector('${id('voice-enabled')}').checked`)).toBe(false);
  expect(await page.evaluate(`!!document.querySelector('${id('voice-microphone')}') || !!document.querySelector('${id('voice-microphone-test')}')`)).toBe(false);
  await page.click(id('voice-enabled'));
  // The page draws before it asks for the microphones, so the name of the chosen one follows.
  await page.waitFor(`document.querySelector('${id('voice-microphone')}')?.textContent.includes('Headset microphone')`);
  await leaveSettings();
  await page.waitFor(`document.querySelector('${id('dictation-start')}')`);
  expect(page.errors()).toEqual([]);
}, 30_000);

test('Appearance hides Worktree on desktop and phone while preserving the draft choice', async () => {
  await newMobileThread(page);
  await type('Preserve this worktree draft.');
  await page.click(id('composer-options'));
  if (await page.evaluate(`document.querySelector('${id('composer-worktree')}').getAttribute('aria-checked') === 'false'`)) await page.click(id('composer-worktree'));
  await page.waitFor(`document.querySelector('${id('composer-worktree')}')?.getAttribute('aria-checked') === 'true'`);
  await page.evaluate('history.back()');
  await page.waitFor(`!document.querySelector('${id('composer-options-sheet')}')`);
  await openSettings(page);
  await page.click(id('settings-tab-appearance'));
  // The buttons are chosen in the desktop's Appearance; the phone's leaves them out and follows the same choice.
  await page.waitFor(`document.querySelector('${id('appearance-page')}')`);
  expect(await page.evaluate(`document.querySelector('${id('control-composer.worktree')}')`)).toBeNull();
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  await page.waitFor(`document.querySelector('${id('control-composer.worktree')}')`);
  await page.click(id('control-composer.worktree'));
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.waitFor(`document.querySelector('${id('mobile-settings-detail')}')`);
  // A new thread would open a draft of its own: the written one is reopened from its row.
  await leaveSettings('Preserve this worktree draft.');
  await page.click(id('composer-options'));
  await page.waitFor(`document.querySelector('${id('composer-options-sheet')}')`);
  expect(await page.evaluate(`!!document.querySelector('${id('composer-worktree')}')`)).toBe(false);
  await page.evaluate('history.back()');
  await page.waitFor(`!document.querySelector('${id('composer-options-sheet')}')`);
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1360, height: 950, deviceScaleFactor: 1, mobile: false });
  expect(await worktreeChoice()).toBeNull();
  await capture('speech-desktop-disabled-controls.png');
  await openSettings(page);
  await page.click(id('settings-tab-appearance'));
  await page.evaluate(`document.querySelector('${id('control-composer.worktree')}').scrollIntoView({block:'center'})`);
  await capture('speech-desktop-appearance-worktree.png');
  await page.click(id('control-composer.worktree'));
  await leaveSettings();
  expect(await worktreeChoice()).toBe('true');
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Preserve this worktree draft.');
  expect(page.errors()).toEqual([]);
}, 30_000);

test('a denied microphone preserves the draft and shows a readable light-theme error', async () => {
  await page.evaluate(`document.documentElement.dataset.theme = 'light'; navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException('denied', 'NotAllowedError'));`);
  await type('Do not lose this.');
  await page.send('Runtime.evaluate', { expression: `document.querySelector('${id('dictation-start')}').click()`, userGesture: true });
  await page.waitFor(`document.querySelector('${id('dictation')}')?.dataset.phase === 'error'`);
  expect(await page.text(id('dictation-error'))).toContain('Microphone permission was denied');
  await capture('speech-permission-light.png');
  await page.click(id('dictation-cancel'));
  expect(await page.evaluate(`document.querySelector('${id('composer-input')}').value`)).toBe('Do not lose this.');
  expect(page.errors()).toEqual([]);
}, 30_000);
