import { tick } from 'svelte';
import { AtSign } from '@lucide/svelte';
import type { MenuItem } from './menu';
import { touchScreen } from './device';
import { DRAFT_STASH_KEY } from './prefs';
import { startPointerDrag, type DragGrip } from './pointer-drag';
import { strings } from './strings';
import type { Store } from './store.svelte';

/**
 * What a mention names, given to the box beside it: a file of the open
 * thread's folder, or a conversation. The box writes the same plain text its
 * own flows write: `@path` for a file, as the `@` menu picks it, and `@` before
 * the thread's address for a conversation, the address `boite threads read`
 * takes (`thr_x` here, `<core-id>/thr_x` on another machine). The agent reads
 * the file or the conversation itself; nothing of either is copied in.
 */
export type MentionSource =
  | { kind: 'file'; store: Store; path: string }
  | { kind: 'thread'; store: Store; threadId: string; coreId?: string | null };

/** The id of the "Add to message" row every menu that offers it uses. */
export const ADD_MENTION = 'add-to-message';

/** The attribute the box wears: a drag released over it lands there. */
export const MENTION_DROP = 'data-mention-drop';

/**
 * The key of the box `store` shows, the conversation's or the draft's, or null
 * when no box is on its chat page to take a mention.
 */
export function mentionKey(store: Store): string | null {
  if (store.page !== 'chat') return null;
  if (store.openThread) return store.openThread.id;
  return store.draft ? DRAFT_STASH_KEY : null;
}

/**
 * The text `source` becomes in `target`'s box, or null when it names nothing
 * there: a file of another machine's folder, a conversation whose machine is
 * unknown, or the conversation the box itself writes to.
 */
export function mentionText(source: MentionSource, target: Store): string | null {
  const key = mentionKey(target);
  if (key === null) return null;
  if (source.kind === 'file') {
    const path = source.path.trim();
    return source.store === target && path !== '' ? `@${path}` : null;
  }
  const here = source.store === target;
  // A thread of another machine needs that machine's core to be named; one here does not.
  const core = source.coreId ?? (here ? null : source.store.core?.coreId ?? null);
  if (!here && !core) return null;
  if (!core && source.threadId === key) return null;
  return core ? `@${core}/${source.threadId}` : `@${source.threadId}`;
}

/**
 * Writes `source` into `target`'s box at its caret, the way the `@` menu's
 * pick does. A desktop's box takes the keyboard after it, so typing goes on
 * from there; a phone's stays shut, its keyboard with it. False when the box
 * cannot take it (`mentionText`).
 */
export function addMention(target: Store, source: MentionSource): boolean {
  const key = mentionKey(target);
  const text = mentionText(source, target);
  if (key === null || text === null) return false;
  target.insertComposerMention(key, text);
  if (!touchScreen()) void tick().then(() => document.querySelector<HTMLTextAreaElement>(`[${MENTION_DROP}] [data-testid=composer-input]`)?.focus({ preventScroll: true }));
  return true;
}

/**
 * `addMention` from a side panel's row or tab. A phone's panel covers the
 * conversation: it steps aside so the box with the mention shows, as Back does.
 */
export function addMentionFromPanel(target: Store, source: MentionSource, panel: { hide(): void }): boolean {
  const added = addMention(target, source);
  if (added && window.matchMedia(PHONE_LAYOUT).matches) panel.hide();
  return added;
}

/** The phone layout, where the side panel is a sheet over the conversation. */
const PHONE_LAYOUT = '(max-width: 720px)';

/** The "Add to message" row of a menu, or none when the box cannot take `source`. */
export function mentionItems(target: Store, source: MentionSource): MenuItem[] {
  return mentionText(source, target) === null ? [] : [{ id: ADD_MENTION, label: strings.mention.addToMessage, glyph: AtSign }];
}

/** The box under a point, from its own mark. */
export function composerAt(x: number, y: number): boolean {
  return document.elementFromPoint(x, y)?.closest(`[${MENTION_DROP}]`) != null;
}

/** The card that follows the pointer: what it names and which glyph leads it. */
export interface MentionGhost extends DragGrip {
  label: string;
  kind: 'file' | 'dir' | 'thread';
}

/**
 * A row or tab on its way to the box. `current` is the card that follows the
 * pointer (a thread row draws its own); `awaited` says a drag the box would
 * take is running, from a thread row too; `armed` that it is over the box now.
 */
export const mentionDrag = $state<{ current: MentionGhost | null; awaited: boolean; armed: boolean; x: number; y: number }>({ current: null, awaited: false, armed: false, x: 0, y: 0 });

/**
 * The box's mark (`{@attach}`): a drop lands on it, and its `data-mention`
 * says when a drag is on its way (`awaited`) and when it would take it now
 * (`armed`), for the edge `DragGhost.svelte` draws.
 */
export function mentionDropTarget(node: HTMLElement): void {
  node.setAttribute(MENTION_DROP, '');
  $effect(() => {
    if (mentionDrag.awaited) node.dataset.mention = mentionDrag.armed ? 'armed' : 'awaited';
    else delete node.dataset.mention;
  });
}

/**
 * Drags a file or a conversation onto the box with the mouse, from the
 * element's `pointerdown`: pointer events, as the sidebar's drags
 * (`pointer-drag.ts` says why). A finger never drags here: its long press
 * opens the menu that has "Add to message". A press that does not travel stays
 * a click; Escape cancels.
 */
export function startMentionDrag(event: PointerEvent, target: Store, source: MentionSource, look: Pick<MentionGhost, 'label' | 'kind'>): void {
  if (mentionText(source, target) === null) return;
  startPointerDrag(event, {
    rootClass: 'mention-dragging',
    begin: (grip) => {
      mentionDrag.current = { ...look, ...grip };
      mentionDrag.awaited = true;
    },
    aim: (x, y) => {
      mentionDrag.x = x;
      mentionDrag.y = y;
      mentionDrag.armed = composerAt(x, y);
    },
    end: (drop) => {
      mentionDrag.current = null;
      mentionDrag.awaited = false;
      mentionDrag.armed = false;
      if (drop && composerAt(drop.x, drop.y)) addMention(target, source);
    },
  });
}
