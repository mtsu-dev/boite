import { focusedElement } from './focus';

/**
 * What is typed between Ctrl+K and the palette's search field. The palette's
 * code can still be on its way the first time it opens: the keys typed
 * meanwhile are held for its field instead of landing in the message box under
 * it, and the box is left as it was, so Escape puts the keyboard back there.
 * Add a project's dialog holds them the same way for its Folder field.
 */
let held = '';
let returnTo: HTMLElement | null = null;
let cancel: (() => void) | null = null;
let wanted: () => boolean = () => false;
/** A search typed elsewhere before the palette opened (a phone list's filter): its field starts with it. */
let seeded = '';

function onKey(event: KeyboardEvent): void {
  // Closed before it ever drew (its code could not load): the keys go where they always did.
  if (!wanted()) { dropPaletteKeys(); return; }
  if (event.isComposing || event.ctrlKey || event.metaKey || event.altKey) return;
  if (event.key === 'Escape') {
    const close = cancel;
    const back = takePaletteKeys();
    close?.();
    back.returnTo?.focus({ preventScroll: true });
  } else if (event.key === 'Backspace') held = held.slice(0, -1);
  else if (event.key.length === 1) held += event.key;
  else return;
  event.preventDefault();
  event.stopPropagation();
}

/**
 * From Ctrl+K until the palette takes the keys: the field that had them lets go.
 * `open` says the palette is still asked for, `onescape` closes it.
 */
export function holdPaletteKeys(open: () => boolean, onescape: () => void): void {
  if (cancel) return;
  wanted = open;
  cancel = onescape;
  held = '';
  returnTo = focusedElement();
  returnTo?.blur();
  window.addEventListener('keydown', onKey, true);
}

/** Opens the palette on a query typed elsewhere: "Search all" carries the list filter's words. */
export function seedPaletteQuery(text: string): void {
  seeded = text;
}

/** The palette's search field, open: what was typed for it and what had the keyboard before. */
export function takePaletteKeys(): { text: string; returnTo: HTMLElement | null } {
  const taken = { text: seeded + held, returnTo };
  seeded = '';
  if (cancel) window.removeEventListener('keydown', onKey, true);
  cancel = null;
  wanted = () => false;
  held = '';
  returnTo = null;
  return taken;
}

/** The palette shut before its field took the keys: nothing held or seeded is kept, and the keyboard goes back where it was. */
export function dropPaletteKeys(): void {
  const holding = cancel !== null;
  const back = takePaletteKeys().returnTo;
  if (holding) back?.focus({ preventScroll: true });
}

/** Whether keys are held for a palette still on its way. */
export function holdingPaletteKeys(): boolean {
  return cancel !== null;
}
