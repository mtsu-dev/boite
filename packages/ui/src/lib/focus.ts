/**
 * Where the keyboard goes when an overlay or an inline field closes. Left on
 * `<body>`, the next Escape reaches the window's own handler, which stops the
 * running turn: every close path hands the focus back to something instead.
 */

import { tick, untrack } from 'svelte';
import { touchScreen } from './device';
import { closeAgentMerge } from './agent-merge.svelte';
import { closeSnoozePicker } from './snooze-request.svelte';
import { closeThreadExport } from './thread-export-request.svelte';

/** A field text is written in. */
export const TEXT_FIELD = 'textarea, input:not([type=checkbox]):not([type=radio]):not([type=range]):not([type=button]):not([type=submit]):not([type=reset]):not([type=file]):not([type=color]):not([type=hidden]):not([type=image]), [contenteditable]:not([contenteditable=false])';

/** Automatic focus must not summon a touch keyboard. Keep existing typing uninterrupted. */
export function focusInitial(preferred: HTMLElement | null | undefined, fallback?: HTMLElement | null): boolean {
  if (preferred && document.activeElement === preferred) return true;
  const editsText = preferred?.matches(TEXT_FIELD);
  const target = touchScreen() && editsText ? fallback : preferred;
  target?.focus({ preventScroll: true });
  return !!target && document.activeElement === target;
}

/** Navigation returns to the composer frame on touch; explicit writing opens its text box. */
export function focusComposer({ typing = false }: { typing?: boolean } = {}): boolean {
  const box = document.querySelector<HTMLElement>('[data-testid=composer-input]');
  if (!box) return false;
  if (typing) { box.focus({ preventScroll: true }); return document.activeElement === box; }
  return focusInitial(box, box.closest<HTMLElement>('[data-testid=composer]'));
}

/**
 * Settings comes over the chat. What was open in the chat closes, as a press elsewhere closes it, or Escape for a
 * native modal, which would keep every press of Settings. The keyboard leaves it at once, for the next key belongs to
 * Settings.
 */
function leaveChat(): void {
  document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
  for (const open of document.querySelectorAll('dialog[open]')) open.dispatchEvent(new Event('cancel', { cancelable: true }));
  // Asked for, and its code still on its way: it would open over Settings.
  closeThreadExport();
  closeSnoozePicker();
  // No native modal, so no cancel reached it above.
  closeAgentMerge();
  const held = document.activeElement;
  if (held instanceof HTMLElement && !held.closest('.settings-layer')) held.blur();
}

/**
 * What an effect calls with whether Settings is over the chat. The composer has the keyboard again once it is not, if
 * `isBack` says that the chat is what shows. In the effect's body: its teardown still reads the page that was left.
 */
export function chatFocus(isBack: () => boolean): (covered: boolean) => void {
  let left = false;
  return (covered) => untrack(() => {
    if (covered === left) return;
    left = covered;
    if (covered) leaveChat();
    else if (isBack()) focusComposer();
  });
}

/**
 * The mousedown of a button beside the composer's box. A press moves the focus
 * there, and on a phone that blur closes the keyboard: Send then took a first
 * tap to close it and a second to send, and the keyboard dropped and came back
 * around removing an attachment. Prevented, the box keeps the focus it had.
 */
export function keepFocus(event: MouseEvent): void {
  event.preventDefault();
}

/**
 * The right panel shuts with the keyboard inside it, by its key or by its last tab closing: the "Panels" button that
 * opens it again takes the keys, as after its own close button, else the composer. Called before the panel changes.
 */
export function leavePanel(): void {
  if (!document.activeElement?.closest('[data-testid=right-panel]')) return;
  void tick().then(() => {
    const active = focusedElement();
    if (active && !active.closest('[data-testid=right-panel]')) return;
    const door = [...document.querySelectorAll<HTMLElement>('[data-testid=panel-toggle]')].find((button) => !button.closest('[data-testid=right-panel]') && button.checkVisibility?.() !== false);
    if (door) door.focus({ preventScroll: true });
    else focusComposer();
  });
}

/** True when the focus is inside `root`, the case a keyboard user is in. */
export function focusWithin(root: Element | null | undefined): boolean {
  return !!root && document.activeElement instanceof Element && root.contains(document.activeElement);
}

/**
 * Tab or Shift+Tab. Linux's WebKit does not call Shift+Tab's key 'Tab' (the
 * system sends ISO_Left_Tab), so the physical key's code counts too.
 */
export function isTab(event: KeyboardEvent): boolean {
  return event.key === 'Tab' || event.code === 'Tab';
}

/** Walk Tab round an application dialog, including from its frame. */
export function trapModalTab(event: KeyboardEvent, dialog: HTMLElement | undefined): void {
  if (!isTab(event) || event.defaultPrevented || !dialog) return;
  const active = document.activeElement;
  const other = active?.closest('[aria-modal=true], dialog[open]');
  if (other && other !== dialog) return;
  wrapTab(event, dialog);
}

/**
 * Tab and Shift+Tab walk `root`, an open popover or dialog, round its own
 * stops in document order, so the keyboard never reaches what it covers. The
 * walk is the app's, never the browser's: an engine that orders a top-layer
 * popover's controls its own way let Tab leave from a stop before the last.
 */
export function wrapTab(event: KeyboardEvent, root: HTMLElement): void {
  if (!isTab(event) || event.defaultPrevented) return;
  event.preventDefault();
  const stops = [...root.querySelectorAll<HTMLElement>('button, input, select, textarea, a[href], summary, [tabindex], [contenteditable]:not([contenteditable=false])')].filter(element =>
    element.tabIndex >= 0 && !element.matches(':disabled, input[type=hidden]') && !element.closest('[hidden], [inert]') && element.checkVisibility?.() !== false);
  const step = event.shiftKey ? -1 : 1;
  const here = stops.indexOf(document.activeElement as HTMLElement);
  // From the frame or from outside, the first stop (the last going back).
  const start = here === -1 ? (event.shiftKey ? stops.length - 1 : 0) : here + step;
  for (let index = 0; index < stops.length; index++) {
    const stop = stops[(start + index * step + stops.length * 2) % stops.length]!;
    stop.focus({ preventScroll: true });
    if (document.activeElement === stop) return;
  }
  root.focus({ preventScroll: true });
}

/** What had the focus before an overlay took it, or null when that was nothing worth coming back to. */
export function focusedElement(): HTMLElement | null {
  const active = document.activeElement;
  return active instanceof HTMLElement && active !== document.body ? active : null;
}

/** Back to what held the focus before, while it is still in the page, else the composer. */
export function restoreFocus(previous: HTMLElement | null): void {
  if (previous?.isConnected && focusInitial(previous)) return;
  focusComposer();
}

/**
 * A press on the composer card's bare surface, beside the field or between the chips, lands in the field. The card
 * holds a focus of its own for a touch screen's script (`focusInitial`): a click there took it, lit the ring, and every
 * key after it went nowhere.
 */
export function reachField(event: MouseEvent, card: HTMLElement | undefined, field: HTMLElement | undefined): void {
  const target = event.target as Element;
  if (event.button !== 0 || !field || target.closest('button, a, input, textarea, select, label, [role], [tabindex], [contenteditable]') !== card) return;
  if (target !== card && !target.closest('[data-composer-bar]')) return; // Text in the deck above stays selectable.
  event.preventDefault();
  field.focus();
}

/**
 * A segmented choice is one radio group, as Settings' `.segmented` tracks:
 * one Tab stop on the value in use, the arrows pick the next one and keep the focus on it.
 * A disabled option is stepped over. With `pick` false the arrows only move the focus, for a
 * choice whose pick starts something heavy, such as a download. Home and End go to the first and the last.
 */
export function stepChoice(event: KeyboardEvent, pick = true): void {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const step = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : event.key === 'ArrowLeft' || event.key === 'ArrowUp' ? -1 : 0;
  const edge = event.key === 'Home' ? 'first' : event.key === 'End' ? 'last' : null;
  if (step === 0 && edge === null) return;
  const radio = event.currentTarget as HTMLButtonElement;
  const radios = [...(radio.closest('[role=radiogroup]')?.querySelectorAll<HTMLButtonElement>('[role=radio]') ?? [])].filter((option) => option === radio || !option.disabled);
  const next = edge === 'first' ? radios[0] : edge === 'last' ? radios.at(-1) : radios[(radios.indexOf(radio) + step + radios.length) % radios.length];
  if (!next || next === radio) return;
  event.preventDefault();
  if (pick) next.click();
  next.focus();
}

/**
 * The top row picks by position with or without Shift (French AZERTY).
 * The keypad picks only when it types a digit, since NumLock off turns
 * the same keys into navigation keys.
 */
export function choiceDigit(event: KeyboardEvent): string | null {
  const physical = /^Digit([1-9])$/.exec(event.code)?.[1];
  if (physical !== undefined) return physical;
  return /^[1-9]$/.test(event.key) ? event.key : null;
}
