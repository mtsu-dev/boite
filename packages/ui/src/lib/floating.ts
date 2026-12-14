import { mobileOverlay } from './mobile-history';
import { strings } from './strings';
import type { MenuFit } from './menu-fit';
/**
 * The menu's height to the fraction, without its transform (every box is border-box, app.css).
 * offsetHeight rounds: rows that add up to a half pixel, as Windows fonts give, left a sheet half
 * a pixel short of the bottom edge and a menu opened upward half a pixel off its chip.
 */
function usedHeight(node: HTMLElement): number {
  const style = getComputedStyle(node);
  const height = Number.parseFloat(style.height);
  if (!height) return node.offsetHeight;
  if (style.boxSizing === 'border-box') return height;
  const px = (name: string) => Number.parseFloat(style.getPropertyValue(name)) || 0;
  return height + px('padding-top') + px('padding-bottom') + px('border-top-width') + px('border-bottom-width');
}

/** The sheet's top band a finger takes the grabber by (styles/window.css draws it there), and how far a pull closes it. */
const GRAB_BAND = 32;
const CLOSE_PULL = 64;

/**
 * The grabber of a phone sheet does what it shows: pulled down, the sheet follows the finger, and let go past
 * CLOSE_PULL it closes as a press on the scrim does; short of it, it goes back. Only the top band takes the pull,
 * so the sheet's own rows still scroll, and a pull in progress keeps the page from scrolling under it.
 */
function grabber(node: HTMLElement, dismiss: () => void): () => void {
  let pull: { id: number; from: number; by: number } | null = null;
  const reset = () => { pull = null; node.style.translate = ''; };
  const down = (event: PointerEvent) => {
    if (event.button !== 0 || event.clientY - node.getBoundingClientRect().top > GRAB_BAND) return;
    pull = { id: event.pointerId, from: event.clientY, by: 0 };
    node.setPointerCapture?.(event.pointerId);
  };
  const move = (event: PointerEvent) => {
    if (pull?.id !== event.pointerId) return;
    pull.by = Math.max(0, event.clientY - pull.from);
    node.style.translate = `0 ${pull.by}px`;
  };
  const up = (event: PointerEvent) => {
    if (pull?.id !== event.pointerId) return;
    // Closing, it leaves from where the finger let go; reopened inside its exit, it comes back (`floating`).
    if (pull.by > CLOSE_PULL) { pull = null; dismiss(); } else reset();
  };
  const hold = (event: TouchEvent) => { if (pull) event.preventDefault(); };
  node.addEventListener('pointerdown', down);
  node.addEventListener('pointermove', move);
  node.addEventListener('pointerup', up);
  node.addEventListener('pointercancel', reset);
  node.addEventListener('touchmove', hold, { passive: false });
  return () => {
    node.removeEventListener('pointerdown', down);
    node.removeEventListener('pointermove', move);
    node.removeEventListener('pointerup', up);
    node.removeEventListener('pointercancel', reset);
    node.removeEventListener('touchmove', hold);
    reset();
  };
}

/**
 * The page under a phone sheet stays put: a wheel or a swipe on the scrim, or one the sheet cannot take (its rows
 * all shown, or already at that end), stops there instead of scrolling what lies behind.
 */
function holdPage(node: HTMLElement, scrim: HTMLElement): () => void {
  let lastY = 0;
  const takes = (target: EventTarget | null, dy: number): boolean => {
    for (let element = target instanceof Element ? target : null; element && node.contains(element); element = element.parentElement) {
      if (!/(auto|scroll)/.test(getComputedStyle(element).overflowY) || element.scrollHeight <= element.clientHeight) continue;
      if (dy < 0 ? element.scrollTop > 0 : element.scrollTop + element.clientHeight < element.scrollHeight - 1) return true;
    }
    return false;
  };
  const wheel = (event: WheelEvent) => { if (!takes(event.target, event.deltaY)) event.preventDefault(); };
  const start = (event: TouchEvent) => { lastY = event.touches[0]?.clientY ?? lastY; };
  const move = (event: TouchEvent) => {
    const y = event.touches[0]?.clientY ?? lastY;
    const dy = lastY - y;
    lastY = y;
    if (!takes(event.target, dy)) event.preventDefault();
  };
  for (const surface of [node, scrim]) {
    surface.addEventListener('wheel', wheel, { passive: false });
    surface.addEventListener('touchstart', start, { passive: true });
    surface.addEventListener('touchmove', move, { passive: false });
  }
  return () => {
    for (const surface of [node, scrim]) {
      surface.removeEventListener('wheel', wheel);
      surface.removeEventListener('touchstart', start);
      surface.removeEventListener('touchmove', move);
    }
  };
}

/**
 * A press on the scrim belongs to the scrim. The menus close on a window pointerdown, which lets the scrim
 * go before the press's click: that click then landed on the row under the finger and opened it. The click
 * that ends the press is dropped unless it reaches the scrim itself, whose own click closes the sheet.
 */
function swallowClick(backdrop: HTMLElement): void {
  const end = () => {
    window.removeEventListener('click', drop, true);
    window.removeEventListener('pointerdown', end, true);
  };
  const drop = (event: MouseEvent) => {
    end();
    if (event.target === backdrop) return;
    event.preventDefault();
    event.stopPropagation();
  };
  window.addEventListener('click', drop, true);
  // A press that never clicks (a drag, a cancel) leaves nothing armed for the next one.
  window.addEventListener('pointerdown', end, true);
}

/** Position desktop popovers at their anchor and phone menus above the keyboard. */
export function floating(node: HTMLElement, options: { anchor: () => HTMLElement | null; side?: 'right'; sideAnchor?: () => HTMLElement | null; layoutAnchor?: () => HTMLElement | null; placement?: 'top' | 'bottom'; floor?: () => HTMLElement | null; align?: 'start' | 'end'; sheet?: boolean; matchWidth?: boolean; cap?: number; fit?: (anchor: DOMRect, height: number, topInset: number, cap: number) => MenuFit; dismiss?: () => void }) {
  let backdrop: HTMLButtonElement | null = null;
  let backdropMotion: MutationObserver | null = null;
  let closeHistory = () => {};
  let releaseGrabber = () => {};
  let sheet = false;
  let placed = false;
  let desktopWidth = '';
  let desktopOrigin = '';
  function setSheet(next: boolean) {
    if (sheet === next) return;
    sheet = next;
    if (sheet) {
      desktopWidth = node.style.width;
      desktopOrigin = node.style.transformOrigin;
      node.dataset.mobileSheet = 'true';
      if (!options.dismiss) return;
      backdrop = document.createElement('button');
      backdrop.className = 'mobile-sheet-backdrop';
      backdrop.setAttribute('popover', 'manual');
      backdrop.setAttribute('aria-label', strings.common.close);
      backdrop.onclick = options.dismiss;
      const scrim = backdrop;
      backdrop.onpointerdown = () => swallowClick(scrim);
      document.body.append(backdrop);
      backdrop.showPopover?.();
      // A newly opened backdrop must stay below the menu already in the top layer.
      const focused = node.contains(document.activeElement) ? document.activeElement as HTMLElement : null;
      node.hidePopover?.();
      node.showPopover?.();
      focused?.focus({ preventScroll: true });
      const dismiss = options.dismiss;
      const releasePull = grabber(node, dismiss);
      const releasePage = holdPage(node, backdrop);
      releaseGrabber = () => { releasePull(); releasePage(); };
      let held = true;
      backdropMotion = new MutationObserver(() => {
        const closing = node.classList.contains('closing');
        backdrop?.classList.toggle('closing', closing);
        // A sheet playing its exit gives Back to what lies under it at once: a Back during that exit closes the
        // panel or screen below, not the sheet already leaving. Reopened inside the exit, it takes an entry again.
        if (closing && held) { held = false; closeHistory(); closeHistory = () => {}; }
        else if (!closing && !held) { held = true; node.style.translate = ''; closeHistory = mobileOverlay(dismiss); }
      });
      backdropMotion.observe(node, { attributes: true, attributeFilter: ['class'] });
      if (placed) {
        // On a resize the sheet can react before the phone's screen. Wait for
        // its media query to update so Back reaches the sheet first.
        let release = () => {};
        const frame = requestAnimationFrame(() => { release = mobileOverlay(dismiss); });
        closeHistory = () => { cancelAnimationFrame(frame); release(); };
      } else closeHistory = mobileOverlay(dismiss);
    } else {
      closeHistory();
      closeHistory = () => {};
      releaseGrabber();
      releaseGrabber = () => {};
      backdropMotion?.disconnect();
      backdropMotion = null;
      backdrop?.remove();
      backdrop = null;
      delete node.dataset.mobileSheet;
      node.style.width = desktopWidth;
      node.style.transformOrigin = desktopOrigin;
    }
  }
  // The composer's glass blur establishes a containing block for fixed children.
  // The top layer keeps viewport coordinates valid without moving the DOM node,
  // so the picker's outside-click and keyboard handlers still own both menus.
  node.setAttribute('popover', 'manual');
  node.style.position = 'fixed';
  node.style.margin = '0';
  node.style.inset = 'auto';
  // Placement is set, never animated: a stylesheet's `transition: all` (reduced
  // motion's 0.01ms included) would let the first measure read the old padding.
  node.style.transitionProperty = 'none';
  node.showPopover?.();
  const gap = 6;
  const margin = 12;
  let titlebar = document.querySelector('.titlebar');
  function place() {
    setSheet(window.matchMedia('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches && options.sheet !== false);
    placed = true;
    const anchor = options.anchor();
    if (!anchor) return;
    const width = window.innerWidth;
    const viewport = window.visualViewport;
    const height = viewport?.height ?? window.innerHeight;
    const offset = viewport?.offsetTop ?? 0;
    // A phone sheet docks to the bottom edge, full width, over the tab bar: a
    // margin under it let the tab labels show through.
    if (sheet) {
      node.style.width = `${width}px`;
      // Whole pixels: offsetHeight rounds, and a fractional cap left the sheet short of the bottom edge.
      node.style.maxHeight = `${Math.floor(Math.max(0, height - margin * 2) * .85)}px`;
      node.style.top = `${Math.max(offset + margin, offset + height - usedHeight(node))}px`;
      node.style.left = '0px';
      node.style.transformOrigin = 'bottom center';
      return;
    }
    const box = anchor.getBoundingClientRect();
    let top: number;
    let panelWidth: number;
    let left: number;
    if (options.matchWidth) node.style.width = `${Math.min(options.cap ?? 420, box.width, width - margin * 2)}px`;
    if (options.side === 'right') {
      node.style.maxHeight = `${Math.max(0, Math.min(height - margin * 2, options.cap ?? Infinity))}px`;
      const edge = options.sideAnchor?.()?.getBoundingClientRect() ?? box;
      panelWidth = node.offsetWidth;
      left = edge.right + gap;
      if (left + panelWidth > width - margin) left = edge.left - panelWidth - gap;
      // `end`: the card's foot on its anchor's, growing upward, as a button low on a rail wants.
      top = options.align === 'end' ? Math.max(margin, box.bottom - node.offsetHeight) : Math.min(box.top, height - node.offsetHeight - margin);
    } else {
      // A chip of the message box opens over the whole card, never over the words being written in it.
      const card = options.placement === 'top' ? anchor.closest<HTMLElement>('[data-testid=composer]') : null;
      const cardTop = card && card !== anchor ? Math.min(box.top, card.getBoundingClientRect().top) : box.top;
      // A floor ends the room below at its own bottom edge: a panel never spills onto what sits under that box.
      const floor = options.floor?.()?.getBoundingClientRect().bottom ?? Infinity;
      const below = Math.min(height - margin, floor) - box.bottom - gap;
      if (!titlebar?.isConnected) titlebar = document.querySelector('.titlebar');
      const titleBottom = titlebar?.getBoundingClientRect().bottom ?? 0;
      const ceiling = Math.max(margin, titleBottom);
      const cap = options.cap ?? Math.min(360, height * .45);
      const fit = options.fit?.(box, height, titleBottom, cap);
      const ideal = fit ? 0 : Math.min(node.scrollHeight, cap);
      // In a short window the room over a tall card cannot hold the panel: it opens from the chip's own edge
      // instead, over the draft, rather than as a sliver whose last rows only scroll into view.
      const top0 = cardTop - gap - ceiling < ideal ? box.top : cardTop;
      const above = top0 - gap - ceiling;
      const up = fit ? !fit.below : options.placement === 'top' ? above >= ideal || above > below : below < ideal && above > below;
      node.style.maxHeight = `${fit?.maxHeight ?? Math.max(0, Math.min(cap, up ? above : below))}px`;
      top = up ? top0 - gap - usedHeight(node) : box.bottom + gap;
      panelWidth = node.offsetWidth;
      left = options.align === 'end' ? box.right - panelWidth : box.left;
      node.dataset.direction = up ? 'up' : 'down';
      node.style.transformOrigin = up ? 'bottom left' : 'top left';
    }
    node.style.top = `${Math.max(margin, top)}px`;
    node.style.left = `${Math.max(margin, Math.min(left, width - panelWidth - margin))}px`;
  }
  const observer = new ResizeObserver(place);
  // The border box: a sheet's padding changes its height without touching its content box.
  observer.observe(node, { box: 'border-box' });
  // Rows or a title added after the first place (Menu.svelte titles a sheet once it sees it is one) move the
  // sheet in the same task: the size observer waits for the next frame, and a read before it saw the sheet
  // standing on its old height, past the bottom edge.
  const content = new MutationObserver(place);
  content.observe(node, { childList: true, subtree: true, characterData: true });
  const anchor = options.anchor();
  if (anchor) observer.observe(anchor);
  // A chip's menu stands over the whole message box: the box growing or shrinking under it (a resized window) moves the chip.
  const card = options.placement === 'top' ? anchor?.closest<HTMLElement>('[data-testid=composer]') : null;
  if (card && card !== anchor) observer.observe(card);
  const sideAnchor = options.sideAnchor?.();
  if (sideAnchor) observer.observe(sideAnchor);
  // A control arriving in the list's foot moves the trigger without resizing it or the rail.
  const layoutAnchor = options.layoutAnchor?.();
  if (layoutAnchor) observer.observe(layoutAnchor);
  // A control arriving beside the trigger in a foot that keeps its size slides the trigger along it: a card
  // opened on the trigger (Menu.svelte's anchored panel) follows it.
  const arrivals = new MutationObserver(place);
  if (layoutAnchor) arrivals.observe(layoutAnchor, { childList: true, subtree: true });
  anchor?.addEventListener('animationend', place);
  place();
  let frame: number | undefined;
  function schedule(event: Event) {
    // Scrolling the menu itself never moves its anchor. An ancestor menu
    // can still move a submenu's anchor.
    if (event.type === 'scroll' && event.target instanceof Node && node.contains(event.target)) return;
    frame ??= requestAnimationFrame(() => { frame = undefined; place(); });
  }
  window.addEventListener('resize', schedule);
  window.addEventListener('scroll', schedule, true);
  window.visualViewport?.addEventListener('resize', schedule);
  window.visualViewport?.addEventListener('scroll', schedule);
  return { destroy() {
    if (frame !== undefined) cancelAnimationFrame(frame);
    setSheet(false);
    observer.disconnect();
    content.disconnect();
    arrivals.disconnect();
    anchor?.removeEventListener('animationend', place);
    window.removeEventListener('resize', schedule);
    window.removeEventListener('scroll', schedule, true);
    window.visualViewport?.removeEventListener('resize', schedule);
    window.visualViewport?.removeEventListener('scroll', schedule);
  } };
}
