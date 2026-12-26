import { onTestFinished, vi } from 'vitest';

/**
 * A page opened over plain HTTP, such as a phone on the local network: no
 * `navigator.clipboard`, only the copy command, which takes the selected text.
 * Returns what was copied.
 */
export function plainHttp(): string[] {
  const copied: string[] = [];
  const clipboard = Object.getOwnPropertyDescriptor(navigator, 'clipboard');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: undefined });
  document.execCommand = vi.fn(() => {
    const field = document.activeElement;
    if (field instanceof HTMLTextAreaElement) copied.push(field.value.slice(field.selectionStart, field.selectionEnd));
    return true;
  });
  onTestFinished(() => {
    if (clipboard) Object.defineProperty(navigator, 'clipboard', clipboard);
    else Reflect.deleteProperty(navigator, 'clipboard');
    Reflect.deleteProperty(document, 'execCommand');
  });
  return copied;
}
