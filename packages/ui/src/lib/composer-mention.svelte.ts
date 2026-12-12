import { tick, untrack } from 'svelte';
import type { Attachment } from 'svelte/attachments';
import { AtSign } from '@lucide/svelte';
import type { MenuItem } from './menu';
import { touchScreen } from './device';
import { startPointerDrag, type DragGrip } from './pointer-drag';
import { rightPanel } from './right-panel.svelte';
import { strings } from './strings';
import type { Store } from './store.svelte';
import './composer-mention.css';

/**
 * What a mention names, given to the box beside it: a file of the open
 * thread's folder, or a conversation. The box writes the same plain text its
 * own flows write: `@path` for a file, as the `@` menu picks it, and `@` before
 * the thread's address for a conversation, the address `boite threads read`
 * takes (`thr_x` here, `<core-id>/thr_x` on another machine), its title after
 * it in parentheses so the message reads. The agent reads the file or the
 * conversation itself; nothing of either is copied in. `title` is for a
 * conversation its machine's list does not hold (a done row, a subagent).
 */
export type MentionSource =
  | { kind: 'file'; store: Store; path: string }
  | { kind: 'thread'; store: Store; threadId: string; coreId?: string | null; title?: string };

/** The id of the "Add to message" row every menu that offers it uses. */
export const ADD_MENTION = 'add-to-message';

/** The attribute the box wears: a drag released over it lands there. */
export const MENTION_DROP = 'data-mention-drop';

/**
 * A message box on screen: the machine it writes for and the draft it writes
 * to now, null while its field is locked (`Composer.svelte`'s `stopped` and
 * `accountGone`): a notice stands in its place or its account is gone.
 */
interface Box { store: Store; key: () => string | null; node: HTMLElement }

/**
 * The boxes `mentionDropTarget` marks, the newest last. A page without one (a
 * finished conversation, a team's, a locked or covered card) takes no mention.
 * `mounted` makes a `$derived` that asks follow a box coming and going.
 */
const boxes: Box[] = [];
let mounted = $state(0);

/**
 * The key of the box `store` shows, the conversation's or the draft's, or null
 * when no box of that machine is on screen to take a mention. A phone's box
 * stays mounted under its list and panel, so both can still give to it.
 */
export function mentionKey(store: Store): string | null {
  return boxOf(store)?.key() ?? null;
}

/** The newest box on screen that `store` writes to. */
function boxOf(store: Store): Box | null {
  void mounted;
  for (let at = boxes.length - 1; at >= 0; at--) if (boxes[at]!.store === store) return boxes[at]!;
  return null;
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
    return source.store === target && source.path !== '' ? `@${source.path}` : null;
  }
  const here = source.store === target;
  // A thread of another machine needs that machine's core to be named; one here does not.
  const core = source.coreId ?? (here ? null : source.store.core?.coreId ?? null);
  if (!here && !core) return null;
  if (!core && source.threadId === key) return null;
  const address = core ? `@${core}/${source.threadId}` : `@${source.threadId}`;
  const title = (source.title ?? source.store.threads.find(thread => thread.id === source.threadId)?.title)?.replace(/\s+/g, ' ').trim();
  return title ? `${address} (${title})` : address;
}

/**
 * Writes `source` into `target`'s box at its caret, the way the `@` menu's
 * pick does. A desktop's box takes the keyboard after it, so typing goes on
 * from there; a phone's stays shut, its keyboard with it. False when the box
 * cannot take it (`mentionText`).
 */
export function addMention(target: Store, source: MentionSource): boolean {
  const box = boxOf(target);
  const key = box?.key() ?? null;
  const text = mentionText(source, target);
  if (box === null || key === null || text === null) return false;
  target.insertComposerMention(key, text);
  // A desktop panel maximized over the chat gives the chat its column back, and one lying over it
  // (a narrow window) steps aside as a phone's sheet does, so the box with the mention shows.
  if (rightPanel.maximized) rightPanel.maximized = false;
  if (rightPanel.over) target.panel.hide();
  if (!touchScreen()) void tick().then(() => {
    const field = box.node.querySelector<HTMLTextAreaElement>('[data-testid=composer-input]');
    const draft = target.composerStates[key];
    const caret = draft?.selection;
    if (!field || !draft || !caret) return;
    // Focus records the field's own caret, which a new value moved to the end: put back the one past the mention.
    field.focus({ preventScroll: true });
    field.setSelectionRange(caret.start, caret.end);
    draft.selection = { ...caret };
  });
  return true;
}

/**
 * `addMention` from a side panel's row or tab. A phone's sheet covers the
 * conversation: it hides, as Back does, so the box with the mention shows.
 */
export function addMentionFromPanel(target: Store, source: MentionSource, panel: { hide(): void }): boolean {
  const added = addMention(target, source);
  if (added && window.matchMedia(PHONE_LAYOUT).matches) panel.hide();
  return added;
}

/**
 * A request a side panel writes for the user to send, put in `target`'s box
 * after what it already holds, a blank line between. The box shows and takes
 * the keyboard as it does for `addMentionFromPanel`; nothing is sent. False
 * when no box of that machine writes to `key`.
 */
export function addRequestFromPanel(target: Store, key: string, text: string, panel: { hide(): void }): boolean {
  const box = boxOf(target);
  if (box === null || box.key() !== key) return false;
  const held = target.composerStates[key]?.text ?? '';
  const value = held.trim() ? `${held.trimEnd()}\n\n${text}` : text;
  target.editComposerText(key, value);
  const draft = target.composerStates[key];
  if (draft) draft.selection = { start: value.length, end: value.length };
  if (rightPanel.maximized) rightPanel.maximized = false;
  if (rightPanel.over || window.matchMedia(PHONE_LAYOUT).matches) panel.hide();
  if (!touchScreen()) void tick().then(() => {
    const field = box.node.querySelector<HTMLTextAreaElement>('[data-testid=composer-input]');
    if (!field) return;
    field.focus({ preventScroll: true });
    field.setSelectionRange(value.length, value.length);
  });
  return true;
}

/** The phone layout, where the side panel is a sheet over the conversation. */
const PHONE_LAYOUT = '(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)';

/** The "Add to message" row of a menu, or none when the box cannot take `source`. */
export function mentionItems(target: Store, source: MentionSource): MenuItem[] {
  return mentionText(source, target) === null ? [] : [{ id: ADD_MENTION, label: strings.mention.addToMessage, glyph: AtSign }];
}

/** The box under a point, from its own mark. A veil marked `data-drop-through` (the panel's over a narrow window's chat) lets the box under it take the drop. */
export function composerAt(x: number, y: number): boolean {
  let hit = document.elementFromPoint(x, y);
  if (hit?.hasAttribute('data-drop-through')) hit = document.elementsFromPoint(x, y).find(element => !element.hasAttribute('data-drop-through')) ?? null;
  return hit?.closest(`[${MENTION_DROP}]`) != null;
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
 * The box's mark (`{@attach mentionDropTarget(store, () => key)}`): it takes
 * mentions for `store` at `key` while it is on screen and `key` names one, a drop lands on it, and
 * its `data-mention` says when a drag is on its way (`awaited`) and when it
 * would take it now (`armed`), for the edge `DragGhost.svelte` draws.
 */
export function mentionDropTarget(store: Store, key: () => string | null): Attachment<HTMLElement> {
  return (node) => {
    node.setAttribute(MENTION_DROP, '');
    const box: Box = { store, key, node };
    boxes.push(box);
    // Read and written: untracked, or the attachment would run again on its own write.
    untrack(() => mounted++);
    $effect(() => {
      if (mentionDrag.awaited) node.dataset.mention = mentionDrag.armed ? 'armed' : 'awaited';
      else delete node.dataset.mention;
    });
    return () => {
      boxes.splice(boxes.indexOf(box), 1);
      untrack(() => mounted++);
    };
  };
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
  const aim = mentionAim(target);
  startPointerDrag(event, {
    rootClass: 'mention-dragging',
    begin: (grip) => {
      mentionDrag.current = { ...look, ...grip };
      mentionDrag.awaited = true;
      aim.begin();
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
      aim.settle(drop !== null && aim.holds() && composerAt(drop.x, drop.y) && addMention(target, source));
    },
  });
}

/**
 * What a drag toward `target`'s box holds from its press, for every drag that
 * names something there (a file, a conversation of the list): the draft it aims
 * at and the folder a file's path hangs from. Another conversation opened on
 * the way, or this one moved to another folder, takes nothing (`holds`). A
 * maximized panel leaves the chat no room: it steps back once the drag begins,
 * and `settle` puts it back unless the box took the mention.
 */
export function mentionAim(target: Store): { begin: () => void; holds: () => boolean; settle: (added: boolean) => void } {
  const key = mentionKey(target);
  const cwd = target.openThread?.cwd;
  let unmaximized = false;
  return {
    begin: () => { if (rightPanel.maximized) { rightPanel.maximized = false; unmaximized = true; } },
    holds: () => mentionKey(target) === key && target.openThread?.cwd === cwd,
    settle: (added) => { if (unmaximized && !added) rightPanel.maximized = true; },
  };
}
