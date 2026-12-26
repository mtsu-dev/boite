import { afterEach, expect, test, vi } from 'vitest';
import { notifyCorner, toastSlot } from './notify-corner';

function box(testid: string, rect: Partial<DOMRect>): HTMLElement {
  const node = document.createElement('div');
  node.dataset.testid = testid;
  const full = { x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, ...rect } as DOMRect;
  node.getBoundingClientRect = () => full;
  node.getClientRects = () => [full] as unknown as DOMRectList;
  document.body.append(node);
  return node;
}

afterEach(() => { document.body.replaceChildren(); window.innerWidth = 1024; window.innerHeight = 768; });

test('on a desktop a toast sits in the top-right corner under the title bar without taking room from the timeline', () => {
  window.innerWidth = 1440;
  box('titlebar', { top: 0, bottom: 48, left: 300, right: 1440, height: 48, width: 1140 });
  const timeline = box('timeline', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
  const strip = box('composer-strip', { top: 700, bottom: 734, left: 400, right: 1200, height: 34, width: 800 });
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  expect(toast.dataset.slot).toBe('end');
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
  expect(timeline.dataset.cornerRoom).toBeUndefined();
  expect(strip.style.getPropertyValue('--corner-room')).toBe('');
  // 12 under the title bar's bottom at 48.
  expect(toast.style.getPropertyValue('--toast-top')).toBe('60px');
  expect(toast.style.getPropertyValue('--toast-left')).toBe('');
  slot.destroy();
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
});

test('on a desktop with threads open as tabs a toast starts under the tab strip, never over the tabs', () => {
  window.innerWidth = 900;
  box('titlebar', { top: 0, bottom: 48, left: 300, right: 900, height: 48, width: 600 });
  box('thread-tabs', { top: 48, bottom: 90, left: 300, right: 900, height: 42, width: 600 });
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  // 12 under the strip's bottom at 90.
  expect(toast.style.getPropertyValue('--toast-top')).toBe('102px');
  slot.destroy();
});

test('on a desktop with the side panel open a toast starts under the panel\'s bar, never over its close', () => {
  window.innerWidth = 1440;
  box('titlebar', { top: 0, bottom: 48, left: 300, right: 1440, height: 48, width: 1140 });
  box('panel-titlebar', { top: 56, bottom: 96, left: 1000, right: 1432, height: 40, width: 432 });
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  // 12 under the panel bar's bottom at 96.
  expect(toast.style.getPropertyValue('--toast-top')).toBe('108px');
  slot.destroy();
});

test('on a phone list a toast sits in room at the bottom of the list, above the tab bar, never under the header over a row', () => {
  window.innerWidth = 390;
  box('mobile-header', { top: 0, bottom: 56, left: 0, right: 390, height: 56, width: 390 });
  // The thread still lays out under the list screen that covers it.
  const timeline = box('timeline', { top: 56, bottom: 700, left: 0, right: 390, height: 644, width: 390 });
  const list = box('mobile-list', { top: 56, bottom: 780, left: 0, right: 390, height: 724, width: 390 });
  box('mobile-tabs', { top: 780, bottom: 844, left: 0, right: 390, height: 64, width: 390 });
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  expect(toast.dataset.slot).toBe('bottom');
  // The list gives way at its bottom: 8 above the toast, the toast, 8 under it.
  expect(list.dataset.cornerRoom).toBe('bottom');
  expect(list.style.getPropertyValue('--corner-room')).toBe('56px');
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
  expect(toast.style.getPropertyValue('--toast-top')).toBe('732px');
  expect(toast.style.getPropertyValue('--toast-left')).toBe('195px');
  slot.destroy();
  expect(list.dataset.cornerRoom).toBeUndefined();
});

test('on a phone thread an arriving card takes the room at the bottom of the timeline too, under the toast, never over a line', () => {
  window.innerWidth = 390;
  window.innerHeight = 844;
  const timeline = box('timeline', { top: 56, bottom: 700, left: 0, right: 390, height: 644, width: 390 });
  box('composer', { top: 700, bottom: 844, left: 0, right: 390, height: 144, width: 390 });
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  // 8 above the card, the card, 8 under it, then the composer.
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('96px');
  // Its top at 612, so its bottom sits 8 above the timeline's end at 700.
  expect(card.style.getPropertyValue('--toast-top')).toBe('612px');
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('144px');
  expect(toast.style.getPropertyValue('--toast-top')).toBe('564px');
  expect(card.style.getPropertyValue('--toast-top')).toBe('612px');
  slot.destroy();
  window.innerWidth = 1440;
  window.dispatchEvent(new Event('resize'));
  expect(card.dataset.slot).toBe('end');
  expect(card.style.getPropertyValue('--toast-left')).toBe('');
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
  corner.destroy();
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
});

test('on a desktop thread an arriving card sits in the top-right corner without taking room from the timeline', () => {
  window.innerWidth = 1440;
  window.innerHeight = 768;
  const timeline = box('timeline', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
  box('composer', { top: 700, bottom: 768, left: 400, right: 1200, height: 68, width: 800 });
  const card = document.createElement('div');
  let height = 80;
  Object.defineProperty(card, 'offsetHeight', { get: () => height });
  document.body.append(card);
  const corner = notifyCorner(card);
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
  expect(card.dataset.slot).toBe('end');
  expect(card.style.getPropertyValue('--toast-left')).toBe('');
  expect(card.style.getPropertyValue('--toast-top')).toBe('12px');
  // A card whose text lands after it is placed grows down from its top, never up over the title bar.
  height = 300;
  window.dispatchEvent(new Event('resize'));
  expect(card.style.getPropertyValue('--toast-top')).toBe('12px');
  corner.destroy();
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
});

test('a desktop page with no thread keeps the arriving card in the top-right corner, under the title bar', () => {
  window.innerWidth = 1440;
  window.innerHeight = 768;
  box('titlebar', { top: 0, bottom: 36, left: 0, right: 1440, height: 36, width: 1440 });
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  expect(card.dataset.slot).toBe('end');
  // 12 under the title bar at 36.
  expect(card.style.getPropertyValue('--toast-top')).toBe('48px');
  corner.destroy();
});

test('while a thread loads, a card and a toast wait out of sight with no room kept, then take their slot once the timeline is there', () => {
  window.innerWidth = 1440;
  window.innerHeight = 768;
  const loading = box('thread-loading', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
  box('composer', { top: 700, bottom: 768, left: 400, right: 1200, height: 68, width: 800 });
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  // Not in the corner over the composer the skeleton leads to: held, unplaced.
  expect(card.dataset.held).toBe('');
  expect(toast.dataset.held).toBe('');
  expect(card.style.getPropertyValue('--toast-top')).toBe('');
  loading.remove();
  const timeline = box('timeline', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
  slot.destroy();
  expect(card.dataset.held).toBeUndefined();
  expect(card.dataset.slot).toBe('end');
  expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
  corner.destroy();
});

test('a desktop page with no thread stacks the arriving card under a toast in the corner, never over it', () => {
  window.innerWidth = 1440;
  window.innerHeight = 768;
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  expect(toast.dataset.slot).toBe('end');
  // The toast from 12 to 52: the card's top 8 under it, at 60.
  expect(toast.style.getPropertyValue('--toast-top')).toBe('12px');
  expect(card.style.getPropertyValue('--toast-top')).toBe('60px');
  slot.destroy();
  expect(card.style.getPropertyValue('--toast-top')).toBe('12px');
  corner.destroy();
});

test('desktop corner cards stack under toasts at the top, away from the composer strip, queue and permission', () => {
  window.innerWidth = 1440;
  window.innerHeight = 768;
  box('titlebar', { top: 0, bottom: 48, left: 0, right: 1440, height: 48, width: 1440 });
  const timeline = box('timeline', { top: 48, bottom: 460, left: 300, right: 1440, height: 412, width: 1140 });
  const wrap = box('composer-wrap', { top: 460, bottom: 768, left: 384, right: 1440, height: 308, width: 1056 });
  wrap.className = 'composer-wrap';
  wrap.append(
    box('composer-strip', { top: 460, bottom: 500, left: 400, right: 1424, height: 40, width: 1024 }),
    box('composer-strip-lines', { top: 500, bottom: 668, left: 400, right: 1424, height: 168, width: 1024 }),
    box('composer-foot', { top: 668, bottom: 700, left: 400, right: 1424, height: 32, width: 1024 }),
    box('composer', { top: 700, bottom: 768, left: 400, right: 1424, height: 68, width: 1024 })
  );
  const toast = box('toast', { left: 1084, right: 1424, width: 340 });
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  const slot = toastSlot(toast);
  const card = box('card', { left: 1084, right: 1424, width: 340 });
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  const corner = notifyCorner(card);
  try {
    expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
    expect(toast.dataset.slot).toBe('end');
    // 12 under the title bar at 48, the card's top 8 under the toast, at 108.
    expect(toast.style.getPropertyValue('--toast-top')).toBe('60px');
    expect(card.style.getPropertyValue('--toast-top')).toBe('108px');
  } finally { slot.destroy(); corner.destroy(); }
});

test('on a phone Settings overlay a notice anchors to the viewport bottom instead of the hidden timeline underneath', () => {
  window.innerWidth = 390;
  window.innerHeight = 844;
  // The chat timeline and composer still sit in the DOM under Settings.
  const timeline = box('timeline', { top: 56, bottom: 520, left: 0, right: 390, height: 464, width: 390 });
  box('composer', { top: 520, bottom: 844, left: 0, right: 390, height: 324, width: 390 });
  const settings = box('settings-layer', { top: 56, bottom: 844, left: 0, right: 390, height: 788, width: 390 });
  settings.className = 'settings-layer over';
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  try {
    expect(timeline.style.getPropertyValue('--corner-room')).toBe('');
    expect(card.dataset.slot).toBeUndefined();
    expect(card.style.getPropertyValue('--toast-top')).toBe('');
    // Placed at the viewport bottom via CSS bottom + 0px lift, never lifted above the hidden composer.
    expect(card.style.getPropertyValue('--corner-lift')).toBe('0px');
  } finally { corner.destroy(); }
});

test('Settings keeps an error at the foot of its page, which gives way for it, never over its header or a switch', () => {
  window.innerWidth = 1440;
  box('titlebar', { top: 0, bottom: 48, left: 300, right: 1440, height: 48, width: 1140 });
  const page = box('settings-page', { top: 48, bottom: 792, left: 300, right: 1432, height: 744, width: 1132 });
  page.dataset.cornerAnchor = 'settings';
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  let slot = toastSlot(toast);
  try {
    // Centred under the page, which ends 8 above the toast and keeps 8 under it: 40 + 8 + 8.
    expect(toast.dataset.slot).toBe('bottom');
    expect(page.dataset.cornerRoom).toBe('bottom');
    expect(page.style.getPropertyValue('--corner-room')).toBe('56px');
    expect(toast.style.getPropertyValue('--toast-top')).toBe('744px');
    expect(toast.style.getPropertyValue('--toast-left')).toBe('866px');
    slot.destroy();
    expect(page.style.getPropertyValue('--corner-room')).toBe('');

    // A phone's Settings layer does the same at its own foot.
    window.innerWidth = 390;
    window.innerHeight = 844;
    page.remove();
    const layer = box('settings-layer', { top: 0, bottom: 844, left: 0, right: 390, height: 844, width: 390 });
    layer.className = 'settings-layer over';
    const screen = box('settings', { top: 0, bottom: 844, left: 0, right: 390, height: 844, width: 390 });
    screen.dataset.cornerAnchor = 'settings';
    slot = toastSlot(toast);
    expect(screen.style.getPropertyValue('--corner-room')).toBe('56px');
    expect(toast.style.getPropertyValue('--toast-top')).toBe('796px');
  } finally { slot.destroy(); }
});

/** What one frame of the page does: the changes reach their watcher, then the frame's own work runs. */
const nextFrame = async (): Promise<void> => {
  await Promise.resolve();
  await new Promise((done) => requestAnimationFrame(done));
};

test('a page that comes, loads or leaves moves the notice in the frame that draws it, and nothing is read in between', async () => {
  window.innerWidth = 1440;
  const timers = vi.spyOn(window, 'setInterval');
  const bar = box('titlebar', { top: 0, bottom: 48, left: 300, right: 1440, height: 48, width: 1140 });
  const read = vi.spyOn(bar, 'getBoundingClientRect');
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 40 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  try {
    expect(toast.dataset.slot).toBe('end');
    const page = box('settings-page', { top: 48, bottom: 792, left: 300, right: 1432, height: 744, width: 1132 });
    page.dataset.cornerAnchor = 'settings';
    await nextFrame();
    expect(toast.dataset.slot).toBe('bottom');
    expect(page.style.getPropertyValue('--corner-room')).toBe('56px');
    page.remove();
    await nextFrame();
    expect(toast.dataset.slot).toBe('end');
    expect(toast.style.getPropertyValue('--toast-top')).toBe('60px');

    const loading = box('thread-loading', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
    await nextFrame();
    expect(toast.dataset.held).toBe('');
    loading.remove();
    const timeline = box('timeline', { top: 48, bottom: 700, left: 300, right: 1300, height: 652, width: 1000 });
    await nextFrame();
    expect(toast.dataset.held).toBeUndefined();

    // An answer that streams and a scroll through it ask nothing.
    const asked = read.mock.calls.length;
    for (let word = 0; word < 5; word += 1) {
      timeline.append(document.createElement('p'));
      window.dispatchEvent(new Event('scroll'));
      await nextFrame();
    }
    expect(read.mock.calls.length).toBe(asked);
    expect(timers).not.toHaveBeenCalled();
  } finally { slot.destroy(); timers.mockRestore(); }
});

test('on a phone the notice goes with the conversation that slides in, never over its composer', async () => {
  window.innerWidth = 390;
  window.innerHeight = 844;
  const header = box('mobile-header', { top: 0, bottom: 56, left: 0, right: 390, height: 56, width: 390 });
  header.className = 'mobile-header';
  const list = box('mobile-list', { top: 56, bottom: 780, left: 0, right: 390, height: 724, width: 390 });
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 80 });
  document.body.append(card);
  const corner = notifyCorner(card);
  try {
    expect(list.style.getPropertyValue('--corner-room')).toBe('96px');
    expect(list.dataset.stays).toBe('');
    // The first frame of the slide: both screens are drawn, the conversation still a screen's width to the right.
    header.dataset.slide = 'push';
    const timeline = box('timeline', { top: 56, bottom: 700, left: 390, right: 780, height: 644, width: 390 });
    box('composer', { top: 700, bottom: 844, left: 390, right: 780, height: 144, width: 390 });
    await nextFrame();
    expect(list.style.getPropertyValue('--corner-room')).toBe('');
    expect(timeline.style.getPropertyValue('--corner-room')).toBe('96px');
    expect(card.style.getPropertyValue('--toast-top')).toBe('612px');
    expect(card.style.getPropertyValue('--toast-left')).toBe('195px');
    // Only a page that stays in front glides its foot: in the slide, each step laid the conversation out again.
    expect(list.dataset.stays).toBeUndefined();
    expect(timeline.dataset.stays).toBeUndefined();
    delete header.dataset.slide;
    timeline.remove();
    await nextFrame();
    expect(list.style.getPropertyValue('--corner-room')).toBe('96px');
    expect(list.dataset.stays).toBeUndefined();
  } finally { corner.destroy(); }
  expect(list.style.getPropertyValue('--corner-room')).toBe('');
  expect(list.dataset.stays).toBe('');
});

test('a phone keeps arriving cards out of a decision when the keyboard takes the timeline', () => {
  window.innerWidth = 390;
  const timeline = box('timeline', { top: 60, bottom: 100, width: 390, height: 40 });
  const composer = box('composer', { top: 100, bottom: 470, width: 390, height: 370 });
  const card = document.createElement('div');
  Object.defineProperty(card, 'offsetHeight', { value: 100 });
  const corner = notifyCorner(card);
  try {
    expect(card.dataset.held).toBe('');
    expect(timeline.dataset.cornerRoom).toBeUndefined();
    composer.getBoundingClientRect = () => ({ top: 400 } as DOMRect);
    timeline.getBoundingClientRect = () => ({ top: 60, bottom: 400, height: 340, width: 390, left: 0 } as DOMRect);
    window.dispatchEvent(new Event('resize'));
    expect(card.dataset.held).toBeUndefined();
  } finally { corner.destroy(); }
});

test('on a phone on its side a toast taller than what is left over the composer stays whole on the screen', () => {
  window.innerWidth = 390;
  window.innerHeight = 390;
  box('timeline', { top: 60, bottom: 94, left: 0, right: 390, height: 34, width: 390 });
  box('composer', { top: 94, bottom: 390, left: 0, right: 390, height: 296, width: 390 });
  const toast = document.createElement('div');
  Object.defineProperty(toast, 'offsetHeight', { value: 106 });
  document.body.append(toast);
  const slot = toastSlot(toast);
  expect(toast.style.getPropertyValue('--toast-top')).toBe('8px');
  slot.destroy();
});
