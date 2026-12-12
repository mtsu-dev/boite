import { ArrowRightToLine, ListX, SquareX, X } from '@lucide/svelte';
import { contextMenu } from './context-menu.svelte';
import { separator } from './menu';
import { closeTabs } from './panel-close';
import { baseName, type BoundPanel, type Surface } from './right-panel.svelte';
import { strings } from './strings';
import type { Store } from './store.svelte';
import { ADD_MENTION, addMentionFromPanel, mentionItems, mentionText, startMentionDrag, type MentionSource } from './composer-mention.svelte';

/** A file tab names its file in the message box (`composer-mention.svelte.ts`); other tabs name nothing. */
function mentionOf(store: Store, surface: Surface): Extract<MentionSource, { kind: 'file' }> | null {
  return surface.kind === 'file' && surface.path ? { kind: 'file', store, path: surface.path } : null;
}

/** Whether a tab's press belongs to its mention drag: a file the box on screen takes, else the press moves a floating panel. */
export function tabMentions(store: Store, surface: Surface): boolean {
  const source = mentionOf(store, surface);
  return source !== null && mentionText(source, store) !== null;
}

/**
 * A file tab dragged with the mouse onto the message box. A press on its close
 * corner stays a click. The tab wears `data-mention-drag`, so a floating
 * panel's title bar, which moves on a press (`floating-panel.ts`), leaves it
 * the press; the bar around the tabs and the tabs that name no file still move it.
 */
export function dragTab(event: PointerEvent, store: Store, surface: Surface): void {
  const source = mentionOf(store, surface);
  if (!source || event.pointerType !== 'mouse' || event.button !== 0) return;
  if (event.target instanceof Element && event.target.closest('button')) return;
  startMentionDrag(event, store, source, { label: baseName(source.path), kind: 'file' });
}

/**
 * A tab's menu, from a right click, a long press or the menu key: a file's
 * Add to message first, then the ways to close it and the tabs around it.
 */
export function openTabMenu(event: MouseEvent, store: Store, panel: BoundPanel, surfaces: Surface[], surface: Surface): void {
  const index = surfaces.findIndex((one) => one.id === surface.id);
  const source = mentionOf(store, surface);
  const mention = source ? mentionItems(store, source) : [];
  contextMenu.open(
    event,
    [
      ...(mention.length ? [...mention, separator('sep-mention')] : []),
      { id: 'close', label: strings.common.close, glyph: X },
      { id: 'others', label: strings.rightPanel.closeOthers, glyph: ListX, disabled: surfaces.length < 2 },
      { id: 'right', label: strings.rightPanel.closeToRight, glyph: ArrowRightToLine, disabled: index < 0 || index === surfaces.length - 1 },
      separator(),
      { id: 'all', label: strings.rightPanel.closeAll, glyph: SquareX }
    ],
    (action) => {
      if (action === ADD_MENTION && source) addMentionFromPanel(store, source, panel);
      if (action === 'close' || action === 'others' || action === 'right' || action === 'all') void closeTabs(panel, action, surface.id);
    }
  );
}

/** The arrows walk a panel's tab strip, the way a tablist is expected to answer them (RightPanel.svelte). */
export function walkTabs(event: KeyboardEvent, strip: HTMLElement | undefined): void {
  if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
  if (!strip) return;
  const list = Array.from(strip.querySelectorAll<HTMLElement>('[role="tab"]'));
  const index = list.indexOf(document.activeElement as HTMLElement);
  if (list.length === 0 || index < 0) return;
  event.preventDefault();
  const step = event.key === 'ArrowRight' ? 1 : -1;
  list[(index + step + list.length) % list.length]?.focus();
}
