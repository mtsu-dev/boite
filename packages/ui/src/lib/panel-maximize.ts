/**
 * A docked panel maximized over the chat. The chat keeps its column behind it, so neither its words nor its terminal
 * are laid out again: the panel reaches over it by `--chat-room`, the chat's width, followed while it lasts.
 */
import { move } from './arrival';

/** Past the cards' edge and shadow, which a clip at the box would cut while it moves. */
const ROOM = 12;
const clip = (right: string, left: string): Keyframe => ({ clipPath: `inset(-${ROOM}px ${right} -${ROOM}px ${left})` });
const WHOLE = clip(`-${ROOM}px`, `-${ROOM}px`);

/** Covers the chat beside `panel`, and gives it back with the function returned. `moves` is false as the panel arrives, whose entrance is its motion. */
export function coverChat(panel: HTMLElement, moves: boolean): () => void {
  const chat = panel.parentElement?.querySelector<HTMLElement>('main');
  if (!chat) return () => {};
  // Opened by its key, the panel leaves the keyboard in the message box: covered, that box takes no key, and an Escape
  // pressed on nothing would stop the running turn.
  const held = document.activeElement;
  if (held === document.body || chat.contains(held)) (panel.querySelector<HTMLElement>('[role=tab][aria-selected=true]') ?? panel.querySelector<HTMLElement>('[data-testid=panel-maximize]'))?.focus({ preventScroll: true });
  const follow = () => panel.style.setProperty('--chat-room', `${chat.offsetWidth}px`);
  follow();
  const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(follow);
  sizes?.observe(chat);
  if (moves) {
    move(panel, [clip(`-${ROOM}px`, `${chat.offsetWidth}px`), WHOLE]);
    move(chat, [WHOLE, clip('100%', `-${ROOM}px`)]);
  }
  return () => {
    sizes?.disconnect();
    if (chat.isConnected && panel.isConnected && !panel.classList.contains('closing')) move(chat, [clip('100%', `-${ROOM}px`), WHOLE]);
  };
}
