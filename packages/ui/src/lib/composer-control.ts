// Opens one control of the message box on screen from a command or a key.

/** The message box that has the keyboard, else the first one drawn. */
function composer(): HTMLElement | null {
  const active = document.activeElement?.closest<HTMLElement>('[data-testid=composer]');
  if (active && !active.hidden) return active;
  return [...document.querySelectorAll<HTMLElement>('[data-testid=composer]')].find(box => !box.hidden) ?? null;
}

/**
 * Presses the control `testid` of the message box on screen: a chip opens its
 * popover, the hidden file field its chooser. False when there is no such
 * control or it is off, so the command does nothing rather than open the wrong one.
 */
export function openComposerControl(testid: 'composer-picker' | 'composer-effort' | 'composer-mode' | 'composer-file'): boolean {
  const control = composer()?.querySelector<HTMLElement>(`[data-testid="${testid}"]`);
  if (!control || (control instanceof HTMLButtonElement && control.disabled)) return false;
  control.click();
  return true;
}
