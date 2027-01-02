import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { rightPanel } from '../lib/right-panel.svelte';
import { resetScreens, watchScreens } from '../lib/screen-watch';
import { Store } from '../lib/store.svelte';
import { offeredCards } from '../lib/surface-labels';
import ScreenSurface from './ScreenSurface.svelte';

let app: ReturnType<typeof mount> | undefined, client: FakeClient, store: Store;
const thread = 't-trace', game = './game --seed 4';
const settle = async (ms = 0) => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } if (ms) { await vi.advanceTimersByTimeAsync(ms); await settle(); } };
const $ = <T extends HTMLElement>(id: string) => document.querySelector<T>(`[data-testid=screen-${id}]`);
const text = (id: string) => $(id)?.textContent?.replace(/\s+/g, ' ').trim();
const click = async (id: string) => { const to = $(id)!; to.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); to.click(); await settle(); };
const key = (type: 'keydown' | 'keyup', code: string, more: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent(type, { code, key: code === 'Escape' ? code : 'x', bubbles: true, cancelable: true, ...more });
  document.body.dispatchEvent(event);
  return event.defaultPrevented;
};
const pointer = (type: string, clientX: number, clientY: number, buttons: number, to = $('view')!, pointerId = 1) =>
  to.dispatchEvent(new PointerEvent(type, { clientX, clientY, buttons, pointerId, isPrimary: pointerId === 1, bubbles: true }));
const keyboard = (query: string) => ({ matches: query.startsWith('not all'), addEventListener() {}, removeEventListener() {} });

beforeEach(async () => {
  vi.useFakeTimers();
  vi.spyOn(document, 'hidden', 'get').mockReturnValue(false);
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ drawImage() {} } as unknown as CanvasRenderingContext2D);
  // The screen is 720 by 1600: a fourth of it in a box as tall, with a band of 60 on each side.
  vi.spyOn(HTMLCanvasElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, width: 300, height: 400, right: 300, bottom: 400, x: 0, y: 0, toJSON: () => ({}) });
  vi.stubGlobal('matchMedia', keyboard);
  vi.stubGlobal('EncodedVideoChunk', class {});
  vi.stubGlobal('VideoDecoder', class {
    static isConfigSupported = async () => ({ supported: true });
    state = 'unconfigured'; decodeQueueSize = 0;
    constructor(private init: { output(frame: unknown): void }) {}
    configure() { this.state = 'configured'; }
    reset() { this.state = 'unconfigured'; }
    close() { this.state = 'closed'; }
    decode() { this.init.output({ displayWidth: 72, displayHeight: 160, close() {} }); }
  });
  resetScreens();
  client = new FakeClient({ delayMs: 0 }); store = new Store(); store.attach(client); await store.connect();
  await client.call('threads.subscribe', { threadId: thread });
});
afterEach(async () => {
  if (app) await unmount(app); app = undefined;
  store?.detach(); client?.close(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  await setLocaleSetting('en'); document.body.innerHTML = ''; localStorage.clear();
});
const show = async () => { app = mount(ScreenSurface, { target: document.body, props: { store, threadId: thread } }); await settle(); };

test('the panel waits, shows a play by itself, keeps its last picture once it is over and goes to the next one', async () => {
  await show();
  expect(text('note')).toContain('As soon as the agent starts a game');
  expect($('take')).toBeNull();
  const first = client.play(thread, game);
  await settle(200);
  expect(text('state')).toBe('You are watching');
  expect($('note')).toBeNull();
  expect($('view')!.hidden).toBe(false);
  first.end(); await settle();
  expect(text('note')).toBe(`${game} is over. The next one shows here by itself.`);
  expect($('view')!.classList.contains('stale')).toBe(true);
  expect($('state')).toBeNull();
  const calls = vi.spyOn(client, 'call');
  await settle(2000);
  expect(calls).not.toHaveBeenCalled();
  const second = client.play(thread, './other');
  await settle(200);
  expect($('note')).toBeNull();
  expect(calls).toHaveBeenCalledWith('screens.stream', expect.objectContaining({ screenId: second.id }));

  // A play that runs beside it comes forward, with a tab for each.
  const third = client.play(thread, './third'); await settle(200);
  expect([...document.querySelectorAll('[data-testid=screen-tab]')].map((tab) => [tab.textContent?.trim(), tab.getAttribute('aria-selected')])).toEqual([['./other', 'false'], ['./third', 'true']]);
  // One whose picture cannot be made says why, then shows once it can.
  third.fail('its film stopped.'); await settle(1500);
  expect(text('note')).toBe('The screen does not show: its film stopped. Boite tries again by itself.');
  expect($<HTMLButtonElement>('take')!.disabled).toBe(true);
  third.fail(null); await settle(9000);
  expect($('note')).toBeNull();
});

test('nothing done reaches the screen before the person takes control, and everything does until they give it back', async () => {
  await show();
  const play = client.play(thread, game); await settle(200);
  pointer('pointerdown', 150, 200, 1); pointer('pointerup', 150, 200, 0);
  expect(key('keydown', 'KeyW')).toBe(false);
  await settle(100);
  expect(play.inputs).toEqual([]);

  await click('take');
  expect(text('state')).toBe('You have control');
  expect(text('hint')).toContain('Press Escape twice');
  const sent = async () => { await settle(50); return (play.inputs as unknown[]).splice(0); };
  // Keys go down and up as they are held, those of the app included, and repeat nothing.
  const heard = vi.fn(); window.addEventListener('keydown', heard);
  for (const [type, code, more] of [['keydown', 'KeyW', {}], ['keydown', 'KeyW', { repeat: true }], ['keydown', 'ControlLeft', {}], ['keydown', 'KeyK', { ctrlKey: true }], ['keyup', 'KeyW', {}], ['keydown', 'Escape', {}]] as const) expect(key(type, code, more)).toBe(true);
  expect(heard).not.toHaveBeenCalled();
  window.removeEventListener('keydown', heard);
  expect(await sent()).toEqual([['w', true], ['Control_L', true], ['k', true], ['w', false], ['Escape', true]].map(([name, down]) => ({ kind: 'key', key: name, down })));

  // A right click and a drag out of the picture, whose bands are not the screen.
  pointer('pointermove', 10, 200, 0);
  pointer('pointerdown', 150, 200, 2); pointer('pointerup', 150, 200, 0);
  pointer('pointerdown', 60, 0, 1); pointer('pointermove', 900, 900, 1);
  expect(await sent()).toEqual([
    { kind: 'button', button: 3, down: true, x: 360, y: 800 }, { kind: 'button', button: 3, down: false, x: 360, y: 800 },
    { kind: 'button', button: 1, down: true, x: 0, y: 0 }, { kind: 'move', x: 719, y: 1599 },
  ]);
  const wheel = new WheelEvent('wheel', { deltaY: 200, clientX: 150, clientY: 200, ctrlKey: true, bubbles: true, cancelable: true });
  $('view')!.dispatchEvent(wheel);
  expect(wheel.defaultPrevented).toBe(true);
  expect(await sent()).toEqual([{ kind: 'scroll', x: 360, y: 800, dx: 0, dy: 2 }]);

  // Another window takes the focus: nothing stays down, and the person still has control.
  window.dispatchEvent(new Event('blur'));
  expect(await sent()).toEqual([...['Control_L', 'k', 'Escape'].map((name) => ({ kind: 'key', key: name, down: false })), { kind: 'button', button: 1, down: false, x: 360, y: 800 }]);
  expect(text('state')).toBe('You have control');
  // A click elsewhere gives the keys back to the app, one on the screen brings them back.
  document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); await settle();
  expect(text('hint')).toBe('Click the screen to type in it again.');
  expect(key('keydown', 'KeyW')).toBe(false);
  pointer('pointerdown', 150, 200, 1); pointer('pointerup', 150, 200, 0); await settle();
  expect(key('keydown', 'KeyW')).toBe(true);
  await sent();

  const calls = vi.spyOn(client, 'call');
  key('keydown', 'Escape'); key('keyup', 'Escape'); key('keydown', 'Escape'); await settle();
  expect(calls).toHaveBeenCalledWith('screens.release', { threadId: thread, screenId: play.id, hand: expect.any(String) });
  expect(text('state')).toBe('You are watching');
  expect(key('keydown', 'KeyW')).toBe(false);
});

test('a click on the screen takes the keyboard from the field the person wrote in', async () => {
  await show();
  const play = client.play(thread, game); await settle(200);
  await click('take');
  const field = document.body.appendChild(document.createElement('textarea'));
  field.focus(); field.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); await settle();
  expect(text('hint')).toBe('Click the screen to type in it again.');
  const press = () => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { code: 'KeyW', key: 'w', bubbles: true, cancelable: true }));
  press(); pointer('pointerdown', 150, 200, 1); pointer('pointerup', 150, 200, 0); await settle(50);
  (play.inputs as unknown[]).length = 0;
  expect(document.activeElement).toBe($('view'));
  press(); await settle(50);
  expect(play.inputs).toEqual([{ kind: 'key', key: 'w', down: true }]);
});

test('control is lost to somebody else, to a long rest and to the end of the play, and closing the panel gives it back', async () => {
  await show();
  const play = client.play(thread, game); await settle(200);
  await click('take');
  await client.call('screens.take', { threadId: thread, screenId: play.id }); await settle();
  expect(text('state')).toBe('Controlled from another device');
  expect($('hint')).toBeNull();
  await click('take');
  expect(text('state')).toBe('You have control');
  play.rest(); await settle();
  expect(text('state')).toBe('You are watching');
  await click('take');
  // Another play does not come from under the hand.
  const other = client.play(thread, './other'); await settle(200);
  expect(text('state')).toBe('You have control');
  play.end(); await settle(200);
  expect(text('state')).toBe('You are watching');
  await click('take');
  const calls = vi.spyOn(client, 'call');
  await unmount(app!); app = undefined; await settle();
  expect(calls).toHaveBeenCalledWith('screens.release', { threadId: thread, screenId: other.id, hand: expect.any(String) });
  calls.mockClear(); await settle(3000);
  expect(calls).not.toHaveBeenCalled();
});

test('an input that fails for another reason gives control back and says why, for a key may still be down', async () => {
  await show();
  const play = client.play(thread, game); await settle(200);
  await click('take');
  key('keydown', 'KeyW'); await settle(50);
  const call = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation((method, params, options) => method === 'screens.input' ? Promise.reject(new Error('the core took too long')) : call(method, params, options));
  key('keyup', 'KeyW'); await settle(50);
  expect([text('state'), text('error')]).toEqual(['You are watching', 'the core took too long']);
  expect(calls).toHaveBeenCalledWith('screens.release', { threadId: thread, screenId: play.id, hand: expect.any(String) });
});

test('a connection that comes back shows what runs now, and the hand of before is nobody else\'s', async () => {
  await show();
  const first = client.play(thread, game); await settle(200);
  await click('take');
  expect(text('state')).toBe('You have control');
  client.drop(); await settle(100);
  expect(text('note')).toBe('Reconnecting');
  // The core has not seen yet that the hand of before is gone, so its list still names it.
  let answer = () => {};
  const call = client.call.bind(client), held = new Promise<void>((resolve) => { answer = resolve; });
  const slow = vi.spyOn(client, 'call').mockImplementation(async (method, params, options) => { if (method.startsWith('screens.')) await held; return call(method, params, options); });
  await client.restore(); await settle(100);
  // Its last picture is from before: nobody knows yet whether the program runs.
  expect($('view')!.classList.contains('stale')).toBe(true);
  expect($<HTMLButtonElement>('take')!.disabled).toBe(true);
  answer(); await settle(200);
  slow.mockRestore();
  expect(text('state')).toBe('You are watching');
  expect($('note')).toBeNull();
  await client.call('screens.take', { threadId: thread, screenId: first.id }); await settle();
  expect(text('state')).toBe('Controlled from another device');

  // A program that ended meanwhile is over, and one that began is there.
  client.drop(); first.end(); await settle(100);
  await client.restore(); await settle(200);
  expect(text('note')).toBe(`${game} is over. The next one shows here by itself.`);
  expect($('take')).toBeNull();
  client.drop(); client.play(thread, './other'); await settle(100);
  await client.restore(); await settle(200);
  expect([text('state'), $('note'), $('view')!.getAttribute('aria-label')]).toEqual(['You are watching', null, 'Live screen of ./other']);

  // A socket that is replaced at once is never seen as gone, and told nothing of the meantime either.
  client.drop(); const last = client.play(thread, './last'); void client.restore();
  await settle(200);
  expect($('view')!.getAttribute('aria-label')).toBe('Live screen of ./last');
  client.drop(); last.end(); void client.restore(); await settle(200);
  expect($('view')!.getAttribute('aria-label')).toBe('Live screen of ./other');
});

test('the error of a picture that was on its way goes with the connection that was cut', async () => {
  await show();
  client.play(thread, game); await settle(200);
  const call = client.call.bind(client);
  const cut = vi.spyOn(client, 'call').mockImplementation((method, params, options) => method === 'screens.stream' ? Promise.reject(new Error('the connection was cut')) : call(method, params, options));
  await settle(1100);
  expect(text('error')).toBe('the connection was cut');
  client.drop(); await settle(100);
  cut.mockRestore();
  await client.restore(); await settle(200);
  expect([text('state'), $('error'), $('note')]).toEqual(['You are watching', null, null]);
});

test('while BoiteOS is away the panel says so, and never that the program is over', async () => {
  await show();
  const play = client.play(thread, game); await settle(200);
  play.fail('BoiteOS does not answer'); await settle(200);
  const away = 'The screen does not show: BoiteOS does not answer. Boite tries again by itself.';
  expect(text('note')).toBe(away);
  await setLocaleSetting('fr'); await settle();
  expect(text('note')).toBe("L'écran ne s'affiche pas : BoiteOS ne répond pas. Boite réessaie tout seul.");
  await setLocaleSetting('en'); await settle(500);
  expect(text('note')).toBe(away);
  // The list that comes as it is back brings the picture at once.
  play.fail(null); await settle(300);
  expect($('note')).toBeNull();
  // Nobody saw the end of a program that is gone from the list with BoiteOS.
  play.fail('BoiteOS does not answer'); await settle(200);
  play.end(); await settle();
  expect(text('note')).toContain('As soon as the agent starts a game');
  client.play(thread, game); await settle(200);
  expect($('note')).toBeNull();
});

test('on a phone a finger is the mouse, its keys are held and its text field writes', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  await setLocaleSetting('fr');
  await show();
  const play = client.play(thread, game); await settle(200);
  expect(text('state')).toBe('Vous regardez');
  expect($('text')).toBeNull();
  await click('take');
  expect(text('state')).toBe('Vous avez la main');
  pointer('pointerdown', 150, 200, 1); pointer('pointermove', 180, 200, 1); pointer('pointercancel', 180, 200, 0);
  pointer('pointerdown', 0, 0, 1, $('key-Left')!); await settle(500);
  const held = [...play.inputs];
  pointer('pointerup', 0, 0, 0, $('key-Left')!);
  const field = $<HTMLInputElement>('text')!;
  field.value = 'Léa'; field.dispatchEvent(new Event('input', { bubbles: true })); await settle();
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); await settle(50);
  expect(held).toEqual([
    { kind: 'button', button: 1, down: true, x: 360, y: 800 }, { kind: 'move', x: 479, y: 800 }, { kind: 'button', button: 1, down: false, x: 479, y: 800 },
    { kind: 'key', key: 'Left', down: true },
  ]);
  expect(play.inputs.slice(4)).toEqual([{ kind: 'key', key: 'Left', down: false }, { kind: 'text', text: 'Léa' }, { kind: 'key', key: 'Return', down: true }, { kind: 'key', key: 'Return', down: false }]);
  expect(field.value).toBe('');
});

test('on a phone a thumb holds a key while another finger is on the picture, whichever comes first', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  await show();
  const play = client.play(thread, game); await settle(200);
  await click('take');
  const sent = async () => { await settle(50); return (play.inputs as { kind: string; key?: string; button?: number; down?: boolean }[]).splice(0).map(({ kind, key, button, down }) => [key ?? button ?? kind, down]); };
  const thumb = (type: string, name: string, id: number) => pointer(type, 0, 0, type === 'pointerdown' ? 1 : 0, $(`key-${name}`)!, id);
  thumb('pointerdown', 'Left', 1); await settle(2000);
  expect(await sent()).toEqual([['Left', true]]);
  pointer('pointerdown', 150, 200, 1, undefined, 2); pointer('pointermove', 180, 200, 1, undefined, 2); await settle(50);
  thumb('pointerdown', 'space', 3); thumb('pointerup', 'space', 3);
  // A third finger on the picture is nobody's mouse.
  pointer('pointerdown', 120, 200, 1, undefined, 4); pointer('pointerup', 120, 200, 0, undefined, 4);
  expect(await sent()).toEqual([[1, true], ['move', undefined], ['space', true], ['space', false]]);
  thumb('pointerup', 'Left', 1); pointer('pointerup', 180, 200, 0, undefined, 2);
  expect(await sent()).toEqual([['Left', false], [1, false]]);
  pointer('pointerdown', 150, 200, 1); thumb('pointerdown', 'Left', 2); await settle(2000); thumb('pointerup', 'Left', 2); pointer('pointerup', 150, 200, 0);
  expect(await sent()).toEqual([[1, true], ['Left', true], ['Left', false], [1, false]]);

  // A tablet may have a real keyboard: its keys come up once it writes elsewhere, and the thumb keeps its own.
  pointer('pointerdown', 150, 200, 1); pointer('pointerup', 150, 200, 0);
  key('keydown', 'KeyW'); thumb('pointerdown', 'Left', 1);
  expect(await sent()).toEqual([[1, true], [1, false], ['w', true], ['w', false], ['Left', true]]);
  window.dispatchEvent(new Event('blur'));
  expect(await sent()).toEqual([['Left', false]]);
});

test('a screen reader presses the keys of a phone, and a finger does not press them twice', async () => {
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  await show();
  const play = client.play(thread, game); await settle(200);
  await click('take');
  const names = ['Escape', 'space', 'Return', 'BackSpace', 'Left', 'Up', 'Down', 'Right'];
  for (const name of names) $(`key-${name}`)!.click();
  await settle(50);
  const pressed = names.flatMap((name) => [true, false].map((down) => ({ kind: 'key', key: name, down })));
  expect((play.inputs as unknown[]).splice(0)).toEqual(pressed);
  const space = $('key-space')!;
  pointer('pointerdown', 0, 0, 1, space); pointer('pointerup', 0, 0, 0, space);
  space.dispatchEvent(new MouseEvent('click', { detail: 1, bubbles: true })); await settle(50);
  expect(play.inputs).toEqual(pressed.slice(2, 4));
});

test('the first play of a conversation brings the Screen tab forward, and the next ones leave the panel as it is', async () => {
  const panel = rightPanel.for(store.threadKey(thread));
  const here = () => panel.surfaces.filter((surface) => surface.kind === 'screen').length;
  // A play already there when the conversation opens only offers its panel.
  const early = client.play(thread, game);
  let stop = watchScreens(store, thread); await settle();
  expect([panel.isOpen, here()]).toEqual([false, 0]);
  expect(offeredCards(store.threadKey(thread))[0]).toEqual({ kind: 'screen', key: 'S' });
  expect(offeredCards('t-bench').some((card) => card.kind === 'screen')).toBe(false);
  early.end(); await settle();
  client.play(thread, game).end(); await settle();
  expect([panel.isOpen, panel.active?.kind, here()]).toEqual([true, 'screen', 1]);
  panel.hide();
  client.play(thread, game); await settle();
  expect([panel.isOpen, here()]).toEqual([false, 1]);
  stop();
});

test('a play that is told of before the list of them came does not count as a new one', async () => {
  const panel = rightPanel.for(store.threadKey(thread));
  let answer = () => {};
  const call = client.call.bind(client), held = new Promise<void>((resolve) => { answer = resolve; });
  vi.spyOn(client, 'call').mockImplementation(async (method, params, options) => { if (method === 'screens.list') await held; return call(method, params, options); });
  const early = client.play(thread, game);
  const stop = watchScreens(store, thread);
  await client.call('screens.take', { threadId: thread, screenId: early.id }); await settle();
  expect(panel.isOpen).toBe(false);
  answer(); await settle();
  client.play(thread, './other'); await settle();
  expect([panel.isOpen, panel.active?.kind]).toEqual([true, 'screen']);
  stop();
});
