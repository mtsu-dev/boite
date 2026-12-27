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

  /** `whole`: every message the thread holds, those a fold leaves out of `timeline` included. */
  constructor(private timeline: () => readonly Message[], private behind: () => boolean, saved?: ReadingPosition, private whole: () => readonly Message[] = timeline) {
    this.seenLast = saved?.pinned ? null : saved?.seenLast ?? null;
    this.replyId = saved?.firstUnreadMessageId;
  }

  /**
   * Where a message stands in the timeline. When it was only steps and their fold left it out, a reply (`reads`) is
   * at the next row of its turn, and what was seen last is at the row before it.
   */
  private place(id: string, reads: 'reply' | 'seen'): number {
    const list = this.timeline(), at = list.findIndex(message => message.id === id);
    if (at >= 0) return at;
    const whole = this.whole(), from = whole.findIndex(message => message.id === id);
    if (from < 0) return -1;
    const drawn = new Map(list.map((message, index) => [message.id as string, index]));
    const step = reads === 'reply' ? 1 : -1;
    for (let next = from + step; whole[next]; next += step) {
      if (reads === 'reply' && whole[next]!.turnId !== whole[from]!.turnId) return -1;
      const index = drawn.get(whole[next]!.id);
      if (index !== undefined && (reads === 'seen' || whole[next]!.role !== 'user')) return index;
    }
    return -1;
  }

  /** Count the visible start of a new batch as read. Once a reply is unread, later arrivals keep its divider. */
  seeArrivals(before: string | undefined, inView: (id: string) => boolean) {
    if (!before || before !== this.seenLast) return;
    const list = this.timeline();
    const at = this.place(before, 'seen');
    if (at < 0) return;
    let seen = at;
    while (seen + 1 < list.length && inView(list[seen + 1]!.id)) seen++;
    if (seen > at) this.seenLast = list[seen]!.id;
  }

  /** The same, measured in `box` as it read before the batch: the divider already drawn on its first row would push the next ones out of view. */
  seeArrivalsIn(before: string | undefined, box: HTMLElement, endRoom: number, row: (id: string) => HTMLElement | undefined) {
    const line = box.querySelector<HTMLElement>('[data-testid=unread-divider]'), top = box.scrollTop;
    line?.style.setProperty('display', 'none');
    const bottom = box.getBoundingClientRect().bottom - endRoom;
    this.seeArrivals(before, id => { const node = row(id); return !!node?.isConnected && node.getBoundingClientRect().top < bottom; });
    line?.style.removeProperty('display');
    // Without the divider the list can get shorter than its scroll offset: give the reader's position back.
    if (box.scrollTop !== top) box.scrollTop = top;
  }

  // Grouped calls and split paragraphs get one divider in the displayed order.
  private index = $derived.by(() => {
    const list = this.timeline();
    const reply = this.replyId ? this.place(this.replyId, 'reply') : -1;
    if (!this.behind() || !this.seenLast) return reply;
    const at = this.place(this.seenLast, 'seen');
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
