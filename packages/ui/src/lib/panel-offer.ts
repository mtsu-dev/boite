import { TEXT_FIELD } from './focus';
import { rightPanel, type BoundPanel } from './right-panel.svelte';
import { phoneLayout } from './viewport';

/**
 * Whether the panel would take the place the person writes in: a field of the
 * panel itself, the live page that has the keyboard, or a field with text that
 * a panel opening over the whole chat (a phone's, a maximized one) covers,
 * a phone's list over that chat included.
 */
function writing(panel: BoundPanel): boolean {
  if (panel.isOpen && document.querySelector('[data-region=panel] .page-keys')) return true;
  const field = document.activeElement;
  if (!(field instanceof HTMLElement) || !field.matches(TEXT_FIELD)) return false;
  if (field.closest('[data-region=panel]')) return true;
  const text = field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement ? field.value : field.textContent;
  const covered = phoneLayout() ? !panel.isOpen || document.querySelector('.mobile-covered') !== null : !panel.isOpen && rightPanel.maximized;
  return covered && !!text?.trim();
}

/** What an agent shows comes forward, or waits as a marked tab while the person writes where it would land: then true. */
export function offerSurface(panel: BoundPanel, show: () => void): boolean {
  return panel.offer(show, writing(panel));
}
