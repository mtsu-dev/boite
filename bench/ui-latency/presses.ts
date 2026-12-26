import { resolve } from 'node:path';
import type { BrowserPage } from '../../tests/e2e/lib/cdp.ts';
import { js } from '../../tests/e2e/lib/js.ts';
import { css } from './move-steps.ts';
import { launch, serve } from './run.ts';

interface Options { bundle?: string; against?: string; browser?: string; runs: number; cpu: number; only?: string }
type Side = 'before' | 'after';

/** One movement of the screen and what a person may press while it plays. Each begins from what `from` leaves. */
interface Scene {
  name: string;
  phone?: boolean;
  from: string;
  start: string;
  press: string[];
}

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
/** How long after the gesture that moves the screen the press falls, and how long the finger stays down. */
const AFTER_MS = [20, 70, 120, 170];
const HELD_MS = 60;

const el = (selector: string) => `document.querySelector(${js(css(selector))})`;
const click = (selector: string) => `${el(selector)}.click()`;
const open = (id: string) => `await __bench.store.open('${id}')`;
const escape = `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true }))`;
const terminal = `dispatchEvent(new KeyboardEvent('keydown', { key: 'j', code: 'KeyJ', ctrlKey: true, bubbles: true, cancelable: true }))`;
const row = (id: string) => `[data-testid="thread-row"][data-thread-id="${id}"]`;
const chip = '@composer-picker';
/** Walks back to where a phone's scene begins, whatever the press before it left on the screen. */
const phone = (where: string) => `await __phone('${where}')`;

const SCENES: Scene[] = [
  { name: 'another conversation', from: open('t-trace'), start: click(row('t-descriptors')), press: [chip, '@thread-menu-trigger', row('t-trace')] },
  { name: 'a new conversation', from: open('t-trace'), start: click('@new-thread'), press: [chip] },
  { name: 'from a new conversation', from: click('@new-thread'), start: click(row('t-trace')), press: [chip] },
  { name: 'the right panel opens', from: `${open('t-trace')}; ${el('@panel-close')}?.click()`, start: click('@panel-toggle'), press: [chip, '@panel-close'] },
  { name: 'the right panel closes', from: `if (!${el('@panel-close')}) ${click('@panel-toggle')}`, start: click('@panel-close'), press: [chip, '@thread-menu-trigger'] },
  { name: 'the sidebar folds', from: `if (!${el('@sidebar')}?.checkVisibility()) ${click('@sidebar-toggle')}`, start: click('@sidebar-toggle'), press: [chip] },
  { name: 'the sidebar unfolds', from: `if (${el('@sidebar')}?.checkVisibility()) ${click('@sidebar-toggle')}`, start: click('@sidebar-toggle'), press: [chip, row('t-trace')] },
  { name: 'the terminal opens', from: `if (${el('@terminal-drawer')}) ${terminal}`, start: terminal, press: [chip] },
  { name: 'the terminal closes', from: `if (!${el('@terminal-drawer')}) ${terminal}`, start: terminal, press: [chip] },
  { name: 'settings open', from: `if (${el('@settings-back')}) ${click('@settings-back')}`, start: click('@nav-settings'), press: ['@settings-tab-appearance', '@settings-back'] },
  { name: 'settings close', from: `if (!${el('@settings-back')}) ${click('@nav-settings')}`, start: click('@settings-back'), press: [chip, row('t-trace')] },
  { name: 'a menu opens', from: escape, start: click('@thread-menu-trigger'), press: ['@thread-menu-trigger-menu [role=menuitem]'] },
  { name: 'the model picker opens', from: escape, start: click(chip), press: ['@composer-picker-menu [role=menuitem]'] },
  { name: 'a mochi', from: open('t-trace'), start: click('@sidebar-mochi'), press: [chip] },
  { name: 'a conversation slides in', phone: true, from: phone('list'), start: click('@mobile-thread-t-trace'), press: ['@composer-options', '@thread-menu-trigger', '@mobile-back'] },
  { name: 'the list comes back', phone: true, from: phone('conversation'), start: click('@mobile-back'), press: ['@mobile-thread-t-descriptors', '@mobile-limits', '@mobile-new'] },
  { name: 'settings slide in', phone: true, from: phone('list'), start: click('@mobile-settings'), press: ['@settings-tab-appearance', '@mobile-settings-leave'] },
  { name: 'a settings page slides in', phone: true, from: phone('settings'), start: click('@settings-tab-appearance'), press: ['@mobile-settings-back', '@mobile-settings-detail button:not(@mobile-settings-back)'] },
  { name: 'the settings list comes back', phone: true, from: phone('settings page'), start: click('@mobile-settings-back'), press: ['@settings-tab-accounts', '@mobile-settings-leave'] },
  { name: 'a sheet opens', phone: true, from: phone('conversation'), start: click('@thread-menu-trigger'), press: ['@thread-menu-trigger-menu [role=menuitem]'] },
  { name: 'the right panel slides in', phone: true, from: phone('conversation'), start: click('@panel-toggle'), press: ['@panel-close', '@right-panel button:not(@panel-close)'] },
  { name: 'the right panel slides out', phone: true, from: `${phone('conversation')}; ${click('@panel-toggle')}`, start: click('@panel-close'), press: ['@composer-options', '@thread-menu-trigger'] },
];

/** In the page: where a target is this instant, and which element the click that follows reaches. */
function installPress(): void {
  const page = globalThis as typeof globalThis & { __aim?: unknown; __landed?: unknown; __phone?: unknown };
  let landed: string | null = null;
  const name = (node: Element | null) => node ? (node.closest('[data-testid]')?.getAttribute('data-testid') ?? node.tagName.toLowerCase()) : 'nothing';
  let stop: (() => void) | undefined;
  page.__aim = (selector: string) => {
    stop?.();
    landed = null;
    const seen = [...document.querySelectorAll(selector)].find(node => {
      const box = node.getBoundingClientRect();
      const x = box.left + box.width / 2, y = box.top + box.height / 2;
      return node.checkVisibility() && x > 0 && y > 0 && x < innerWidth && y < innerHeight;
    });
    if (!seen) return null;
    // The press is what is measured, not what it does.
    const reached = (event: Event) => { event.stopImmediatePropagation(); event.preventDefault(); landed = 'target'; };
    const passed = (event: Event) => { landed ??= name(event.target as Element); };
    seen.addEventListener('click', reached, true);
    addEventListener('click', passed);
    stop = () => { seen.removeEventListener('click', reached, true); removeEventListener('click', passed); };
    const box = seen.getBoundingClientRect();
    return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
  };
  page.__landed = () => { stop?.(); return landed ?? 'nothing'; };
  const shown = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)].find(node => node.checkVisibility() && !node.closest('[inert]'));
  page.__phone = async (where: string) => {
    const wait = () => new Promise(done => { setTimeout(done, 450); });
    const at = () => shown('mobile-settings-back') ? 'settings page' : shown('mobile-settings-leave') ? 'settings' : shown('panel-close') ? 'panel' : shown('mobile-back') ? 'conversation' : 'list';
    const back: Record<string, string> = { 'settings page': 'mobile-settings-back', settings: 'mobile-settings-leave', panel: 'panel-close', conversation: 'mobile-back' };
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true, cancelable: true }));
    await wait();
    for (let step = 0; step < 4 && at() !== where && at() !== 'list'; step++) { shown(back[at()]!)!.click(); await wait(); }
    const steps = where === 'settings page' ? ['mobile-settings', 'settings-tab-appearance'] : where === 'settings' ? ['mobile-settings'] : where === 'conversation' ? ['mobile-thread-t-trace'] : [];
    if (at() !== where) for (const step of steps) { shown(step)!.click(); await wait(); }
  };
}

const run = (page: BrowserPage, script: string) => page.evaluate<null>(`(async () => { const wait = ms => new Promise(done => setTimeout(done, ms)); ${script}; return null; })()`);

async function press(page: BrowserPage, scene: Scene, selector: string, after: number): Promise<string> {
  // What the last press began has ended.
  await Bun.sleep(300);
  await run(page, scene.from);
  await Bun.sleep(450);
  await run(page, `${scene.start}; await wait(${after})`);
  const point = await page.evaluate<{ x: number; y: number } | null>(`__aim(${js(css(selector))})`);
  if (!point) return 'not there';
  if (scene.phone) {
    await page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ ...point, id: 1 }] });
    await Bun.sleep(HELD_MS);
    await page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  } else {
    await page.send('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button: 'left', clickCount: 1 });
    await Bun.sleep(HELD_MS);
    await page.send('Input.dispatchMouseEvent', { ...point, type: 'mouseReleased', button: 'left', clickCount: 1 });
  }
  await Bun.sleep(80);
  return page.evaluate<string>('__landed()');
}

/** Presses what a person sees while the screen moves, and says whether the click reached it. */
export async function runPresses(options: Options): Promise<void> {
  if (!options.bundle) throw new Error('--presses needs --bundle <dir>: build one with --build <dir>');
  const filters = options.only?.split(',');
  const scenes = SCENES.filter(scene => !filters || filters.some(word => scene.name.includes(word)));
  const sides: Side[] = options.against ? ['before', 'after'] : ['after'];
  const servers = { before: options.against ? serve(resolve(options.against)) : undefined, after: serve(resolve(options.bundle)) };
  const rows = new Map<string, Record<Side, string[]>>();
  try {
    for (let turn = 0; turn < options.runs; turn++) for (const phone of [false, true]) for (const side of turn % 2 ? sides.toReversed() : sides) {
      const chosen = scenes.filter(scene => (scene.phone === true) === phone);
      if (!chosen.length) continue;
      const origin = servers[side]!.url.origin;
      const page = await launch(origin, phone ? PHONE : DESKTOP, options.browser, phone);
      try {
        await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${installPress.toString()})()` });
        await page.navigate(`${origin}/?fake=1&open=recent&latency=100&mochi=1`);
        await page.waitFor(`__bench.store.booted && document.querySelector('[data-testid=timeline]')`, 30_000);
        await Bun.sleep(1500);
        await page.send('Emulation.setCPUThrottlingRate', { rate: options.cpu });
        for (const scene of chosen) for (const selector of scene.press) for (const after of AFTER_MS) {
          const key = `${phone ? 'phone, ' : ''}${scene.name}: ${selector}`;
          const kept = rows.get(key) ?? { before: [], after: [] };
          kept[side].push(await press(page, scene, selector, after).catch((error: unknown) => `error: ${String(error).split('\n', 1)[0]}`));
          rows.set(key, kept);
        }
      } finally { await page.close(); }
    }
  } finally {
    for (const server of Object.values(servers)) void server?.stop(true);
  }
  console.log(`\nPressed ${AFTER_MS.join(', ')} ms after the gesture, held ${HELD_MS} ms, CPU ${options.cpu}x slower, ${options.runs} runs\n`);
  console.log(`| while, on | ${sides.map(side => `missed ${side}`).join(' | ')} | went to |\n| --- |${' ---: |'.repeat(sides.length)} --- |`);
  for (const [name, kept] of rows) {
    // What had not come on the screen yet cannot be pressed.
    const pressed = (side: Side) => kept[side].filter(where => where !== 'not there');
    const missed = (side: Side) => pressed(side).filter(where => where !== 'target');
    console.log(`| ${name} | ${sides.map(side => `${missed(side).length} of ${pressed(side).length}`).join(' | ')} | ${[...new Set(sides.flatMap(missed))].join(', ')} |`);
  }
}

