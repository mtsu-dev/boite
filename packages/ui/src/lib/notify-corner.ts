import './notify-corner.css';
import { phoneLayout } from './viewport';

/**
 * One home for every notice: the undo and error toasts (`toastSlot`) and the
 * arriving cards (contact mail and requests, plugin updates, memory notes,
 * `class="notify-corner" use:notifyCorner`), all one form (Notice.svelte,
 * floating). Phones keep room above the composer or tab bar. Desktops use
 * the top-right corner under the title bar (and the thread tabs) without moving the conversation:
 * toasts first, the newest card under them.
 */
/** Bottom-edge owners on a phone. A composer centred in an empty thread is not one. */
const FLOORS = '[data-testid=composer],[data-testid=thread-activity],[data-testid=mobile-tabs]';
/** The bars a desktop's corner starts under. */
const HEADS = '[data-testid=titlebar],[data-testid=thread-tabs],[data-testid=panel-titlebar]';
/** The pages that give way at their foot, and the skeleton that holds the notices back. */
const PAGES = '[data-corner-anchor],[data-testid=mobile-list],[data-testid=timeline],[data-testid=thread-loading]';
const PLACES = `${PAGES},${FLOORS},${HEADS}`;
const cards: HTMLElement[] = [];
const toasts: HTMLElement[] = [];
const followed = new Set<Element>();
let frame = 0;
let roomed: HTMLElement | null = null;
let sizes: ResizeObserver | undefined;
let changes: MutationObserver | undefined;

/** Follows the size of all a place is read from. A page's own changes with the room it gives: its parent stands for it. */
function follow(): void {
  if (typeof ResizeObserver === 'undefined') return;
  sizes ??= new ResizeObserver(() => { if (cards.length || toasts.length) place(); });
  const next = new Set<Element>([...toasts, ...cards]);
  for (const node of document.querySelectorAll(PLACES)) next.add((node.matches(PAGES) ? node.parentElement : node.closest('.composer-wrap')) ?? node);
  for (const node of followed) if (!next.has(node)) { sizes.unobserve(node); followed.delete(node); }
  for (const node of next) if (!followed.has(node)) { sizes.observe(node); followed.add(node); }
}

const holdsPlace = (node: Node): boolean => node instanceof Element && (node.matches(PLACES) || node.querySelector(PLACES) !== null);

/** A page that came, left or slid: the notices take their new place in the very frame that draws it. */
function changed(records: MutationRecord[]): void {
  if (frame || !records.some((record) => record.type === 'attributes' || [...record.addedNodes, ...record.removedNodes].some(holdsPlace))) return;
  frame = requestAnimationFrame(() => { frame = 0; follow(); place(); });
}

function setProp(node: HTMLElement, name: string, value: string | null): void {
  if (value === null) {
    if (node.style.getPropertyValue(name) !== '') node.style.removeProperty(name);
  } else if (node.style.getPropertyValue(name) !== value) {
    node.style.setProperty(name, value);
  }
}

function setData(node: HTMLElement, key: string, value: string | undefined): void {
  if (value === undefined) {
    if (node.dataset[key] !== undefined) delete node.dataset[key];
  } else if (node.dataset[key] !== value) {
    node.dataset[key] = value;
  }
}

/** A notice glides within its slot, as others come and go around it. Into another slot it goes at once: gliding there crossed the page. */
function settle(node: HTMLElement, slot: 'end' | 'bottom' | undefined): void {
  setData(node, 'stays', node.dataset.slot === slot ? '' : undefined);
  setData(node, 'slot', slot);
}

/** The page in front the last time room was kept, undefined while no notice is up. */
let front: HTMLElement | null | undefined;

/**
 * Room for the toasts at the bottom of `at` (`--corner-room`, drawn by
 * notify-corner.css), so the page under them gives way and nothing sits
 * under them. A page that stays in front opens and closes it in a glide
 * (`data-stays`). One that comes or leaves has changed at once: gliding, a
 * conversation was laid out again at each frame of its own slide.
 */
function reserve(at: HTMLElement | null, room: number): void {
  const next = room > 0 ? at : null, stays = front === undefined || front === at ? '' : undefined;
  front = at;
  if (roomed && roomed !== next) {
    setData(roomed, 'stays', roomed === at ? stays : undefined);
    setProp(roomed, '--corner-room', null);
    setData(roomed, 'cornerRoom', undefined);
  }
  roomed = next;
  if (roomed) {
    setData(roomed, 'stays', stays);
    setProp(roomed, '--corner-room', `${room}px`);
    setData(roomed, 'cornerRoom', 'bottom');
  }
}

function shown(selector: string): HTMLElement | null {
  const found = document.querySelector<HTMLElement>(selector);
  return found && found.getClientRects().length > 0 ? found : null;
}

/** Height of controls beneath a phone's corner, shared by its toasts and cards; they span its width. */
function cornerFloor(): number {
  let lift = 0;
  for (const owner of document.querySelectorAll(FLOORS)) {
    const box = owner.getBoundingClientRect();
    // The wrapper includes the strip, queued messages and permissions above the field.
    if (box.height && box.bottom > innerHeight - 160) lift = Math.max(lift, innerHeight - (owner.closest('.composer-wrap')?.getBoundingClientRect().top ?? box.top));
  }
  return lift;
}

/** A phone's list of conversations, unless one is sliding over it: the notices go with the screen that comes. */
function frontList(phone: boolean): HTMLElement | null {
  return phone && !document.querySelector('.mobile-header[data-slide=push]') ? shown('[data-testid=mobile-list]') : null;
}

/**
 * While a thread's page is on its way (ThreadLoading.svelte) there is no timeline to keep room in, and a card in the
 * corner would sit over the composer the skeleton leads to: every card and toast waits, hidden, until the page has
 * landed, then takes its reserved slot. On a phone the list screen over a loading thread is its own page.
 */
function holding(phone: boolean): boolean {
  return !!shown('[data-testid=thread-loading]') && !frontList(phone);
}

/**
 * Phones reserve room at the bottom of the screen in front. Desktops stack
 * toasts then cards down from the top-right corner. Reads every box before
 * writing any style so an unchanged frame forces no layout.
 */
function place(): void {
  const phone = phoneLayout();
  if (holding(phone)) {
    for (const node of cards) setData(node, 'held', '');
    for (const node of toasts) setData(node, 'held', '');
    reserve(null, 0);
    return;
  }

  // Pass 1 (READ ONLY): collect heights and anchor geometry before any DOM write.
  const heights = new Map<HTMLElement, number>();
  for (const node of toasts) heights.set(node, node.offsetHeight);
  for (const node of cards) heights.set(node, node.offsetHeight);

  const up = toasts.filter((toast) => (heights.get(toast) ?? 0) > 0);
  // Phone Settings covers the thread and tabs as a full-screen layer: never anchor to the covered timeline or composer.
  const settingsOver = phone && !!shown('.settings-layer.over');
  // Settings, at every width, keeps the notices at the foot of its page, which gives way for them: in the corner
  // they covered its header and its switches. The list and the panel cover the thread, whose timeline still lays
  // out under them.
  const over = shown('[data-corner-anchor=settings]') ?? (phone && !settingsOver
    ? frontList(phone) ?? shown('[data-corner-anchor=panel]') ?? shown('[data-testid=timeline]')
    : null);
  // Last first: on a phone the first card to arrive sits lowest; on a desktop the newest sits under the toasts.
  const slotted = over || !phone ? cards.filter((card) => (heights.get(card) ?? 0) > 0).reverse() : [];
  const slottedSet = new Set(slotted);
  const unslotted = cards.filter((card) => (heights.get(card) ?? 0) > 0 && !slottedSet.has(card));

  // The keyboard or a decision can leave almost no conversation above the composer.
  // Measure the composer itself: the timeline's margin already includes the old reservation.
  const composer = phone && over?.dataset.testid === 'timeline' ? shown('[data-testid=composer]') : null;
  const edge = (composer?.closest('.composer-wrap') ?? composer)?.getBoundingClientRect().top;
  const available = edge !== undefined && over ? edge - over.getBoundingClientRect().top : Infinity;
  const deferCards = [...up, ...slotted].reduce((n, node) => n + (heights.get(node) ?? 0) + 8, 8) > available;
  const stacked = deferCards ? up : [...up, ...slotted];
  const stackedSet = new Set(stacked);
  const room = stacked.reduce((sum, node) => sum + (heights.get(node) ?? 0) + 8, 0);

  let top: number;
  let centre: number | null;
  let floor = 0;
  if (over) {
    const box = over.getBoundingClientRect();
    // The scroller's own bottom, before the room it keeps (its margin, even mid-transition).
    top = Math.min(edge ?? Infinity, box.bottom + (parseFloat(getComputedStyle(over).marginBottom) || 0)) - room;
    // A phone on its side has less over its composer than a notice is tall: the notice then stands on it, never off the top with its close button.
    if (phone) top = Math.max(8, top);
    // A phone's page is as wide as its screen, and may still be sliding in from the side.
    centre = phone ? innerWidth / 2 : box.left + box.width / 2;
  } else {
    if (phone) {
      floor = settingsOver ? 0 : cornerFloor();
      top = innerHeight - 12 - room + 8 - floor;
    } else {
      // A desktop corner starts 12 under the title bar, which holds the thread's header, and under the tab strip when
      // threads are open as tabs: over it, a toast hid the tabs and took their clicks. The side panel's bar too: its
      // maximize and close sit in the same corner.
      top = Math.max(0, ...[...document.querySelectorAll(HEADS)].map((head) => head.getBoundingClientRect().bottom)) + 12;
    }
    centre = null;
  }

  let lift = 0;
  if (unslotted.length > 0) {
    lift = phone && !over ? floor : settingsOver ? 0 : cornerFloor();
    if (centre === null) {
      lift += up.reduce((sum, toast) => sum + (heights.get(toast) ?? 0) + 8, 0);
    }
  }

  // Pass 2 (WRITE ONLY): mutate styles and attributes only when values change.
  for (const node of cards) setData(node, 'held', deferCards ? '' : undefined);
  for (const node of toasts) setData(node, 'held', undefined);
  reserve(over, room > 0 ? room + 8 : 0);

  for (const node of [...toasts, ...cards]) {
    if (stackedSet.has(node)) continue;
    settle(node, undefined);
    setProp(node, '--toast-left', null);
    setProp(node, '--toast-top', null);
  }

  // Toasts then cards, each by its top: one whose text lands after this grows down into its room, never up.
  const leftValue = centre !== null ? `${Math.round(centre)}px` : null;
  const slotValue = centre === null ? 'end' : 'bottom';
  for (const node of stacked) {
    setProp(node, '--toast-top', `${Math.round(top)}px`);
    setProp(node, '--corner-lift', null);
    setProp(node, '--toast-left', leftValue);
    settle(node, slotValue);
    top += (heights.get(node) ?? 0) + 8;
  }

  for (const card of unslotted) {
    setProp(card, '--corner-lift', `${lift}px`);
    lift += (heights.get(card) ?? 0) + 8;
  }
}

/**
 * A place holds until something it is read from changes: a page, a bar or the
 * composer comes, leaves or slides (`changed`), or grows (`follow`), or the
 * window does. Nothing is watched while no notice is up.
 */
function track(list: HTMLElement[], node: HTMLElement): { destroy(): void } {
  if (list.push(node) + (list === cards ? toasts : cards).length === 1) {
    window.addEventListener('resize', place);
    changes ??= new MutationObserver(changed);
    changes.observe(document.body, { childList: true, subtree: true, attributeFilter: ['data-testid', 'data-corner-anchor', 'data-slide'] });
  }
  follow();
  place();
  return {
    destroy() {
      const at = list.indexOf(node);
      if (at >= 0) list.splice(at, 1);
      if (cards.length || toasts.length) { follow(); place(); return; }
      window.removeEventListener('resize', place);
      changes?.disconnect();
      sizes?.disconnect();
      followed.clear();
      cancelAnimationFrame(frame);
      frame = 0;
      reserve(front ?? null, 0);
      front = undefined;
    }
  };
}

export function notifyCorner(node: HTMLElement): { destroy(): void } {
  return track(cards, node);
}

/** The undo and error toasts' one home; pair with `class="toast-slot"`. */
export function toastSlot(node: HTMLElement): { destroy(): void } {
  return track(toasts, node);
}
