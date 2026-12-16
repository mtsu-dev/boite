import type { Message } from '@boite/contracts';
import type { ReadingPosition } from './store/reading-pages.svelte';

/*
 * The timeline's way back to its end, drawn in the strip above the composer
 * rather than over the messages: the open timeline says whether the reader is
 * scrolled up and how many messages arrived since, and lends its jump.
 */
export const latest = $state<{ behind: boolean; unseen: number; jump: (() => void) | null }>({ behind: false, unseen: 0, jump: null });

/** One boundary per mounted timeline, independent of the sidebar's read acknowledgement. */
export class UnreadMessages {
  seenLast = $state<string | null>(null);
  replyId = $state<string>();
  // A cached page can reach its end before the first unread row arrives.
  positioned = false;

  constructor(private timeline: () => readonly Message[], private behind: () => boolean, saved?: ReadingPosition) {
    this.seenLast = saved?.pinned ? null : saved?.seenLast ?? null;
    this.replyId = saved?.firstUnreadMessageId;
  }

  // Grouped calls and split paragraphs get one divider in the displayed order.
  private index = $derived.by(() => {
    const list = this.timeline();
    const reply = this.replyId ? list.findIndex(message => message.id === this.replyId) : -1;
    if (!this.behind() || !this.seenLast) return reply;
    const at = list.findIndex(message => message.id === this.seenLast);
    return at < 0 || at + 1 >= list.length || (reply >= 0 && reply <= at) ? reply : at + 1;
  });
  first = $derived.by(() => this.timeline()[this.index]?.id);
  count = $derived.by(() => this.behind() && this.index >= 0 ? this.timeline().length - this.index : 0);

  /** On reopening, reveal an offscreen reply once. An explicit jump or a saved anchor wins. */
  reveal(viewport: () => HTMLElement | undefined, cutBelow: () => boolean, row: (id: string) => HTMLElement | undefined, jump: (id: string) => boolean) {
    let offscreen = $state(false);
    $effect(() => {
      if (this.positioned || !this.replyId) return;
      const id = this.first, box = viewport();
      if (!id || !box) return;
      // A page cut around the reply must leave follow mode before its first
      // scroll event. Otherwise the list starts paging towards the end.
      // Jump inside the effect so a missing row subscribes to the next layout.
      if (cutBelow() || offscreen) { this.positioned = jump(id); return; }
      const frame = requestAnimationFrame(() => {
        if (viewport() !== box || this.first !== id) return;
        const node = row(id);
        if (!node || node.getBoundingClientRect().top < box.getBoundingClientRect().top) offscreen = true;
        else this.positioned = true;
      });
      return () => cancelAnimationFrame(frame);
    });
  }
}
