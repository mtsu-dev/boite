import { messageSearchTerms, type Message } from '@boite/contracts';
import { tick, untrack } from 'svelte';
import { clearMessageSearch, messageSearchPosition, paintMessageSearch } from './find';
import type { Store } from './store.svelte';

/** How long a row's late drawing (a long message's markdown, its rest of blocks) is still marked again. */
const SETTLE_MS = 3000;

/**
 * Wait for the surrounding page and its virtual row before revealing a palette result. `reveal` gets the first
 * marked words, each time the row draws them again, for the list to bring them into view.
 */
export function useMessageSearchJump(
  current: () => { store: Store; threadId: string; messages: Message[]; ready: boolean },
  jump: (id: string, part?: number, offset?: number) => boolean,
  targetRow: () => string | null,
  nodeOf: (row: string) => HTMLElement | undefined,
  reveal: (words: Range) => void = () => {},
): void {
  let watch: MutationObserver | undefined;
  let stop: ReturnType<typeof setTimeout> | undefined;
  const settle = (): void => { watch?.disconnect(); watch = undefined; clearTimeout(stop); };
  $effect(() => {
    const { store, threadId, messages, ready } = current();
    const target = store.messageSearchJump;
    if (!ready || target?.threadId !== threadId) return;
    const message = messages.find(message => message.id === target.messageId);
    if (!message) return;
    const terms = messageSearchTerms(target.query);
    const hit = messageSearchPosition(message, terms);
    // Keep waiting for a row if the timeline has not finished shaping the page.
    if (!jump(message.id, hit?.part, hit?.offset)) return;
    untrack(() => {
      store.messageSearchJump = null;
      settle();
      const row = targetRow();
      if (!row) return;
      const paint = (): boolean => {
        const node = nodeOf(row);
        if (targetRow() !== row || !node?.isConnected) return false;
        const words = paintMessageSearch(node, terms);
        if (words) reveal(words);
        return true;
      };
      const begin = (retry: boolean): void => {
        if (targetRow() !== row) return;
        if (!paint()) {
          if (retry && typeof requestAnimationFrame === 'function') requestAnimationFrame(() => begin(false));
          return;
        }
        // A long message draws in steps after the jump: its words are marked and found again as they land.
        const node = nodeOf(row);
        if (!node || typeof MutationObserver === 'undefined') return;
        watch = new MutationObserver(() => { if (!paint()) settle(); });
        watch.observe(node, { childList: true, subtree: true, characterData: true });
        stop = setTimeout(settle, SETTLE_MS);
      };
      void tick().then(() => begin(true));
    });
  });
  $effect(() => () => { settle(); clearMessageSearch(); });
}
