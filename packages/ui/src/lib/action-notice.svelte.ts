/**
 * A toast for something that happened off screen, with the one action that
 * leads there: a message Ctrl+Enter sent to a thread the window left, or a
 * choice the tour closed on before it was made. It goes on its own after a
 * while; a new one replaces it.
 */
export interface ActionNoticeText {
  title: string;
  detail?: string;
  /** The button's words, and what it does; none for a toast that only tells. */
  action?: string;
  run?: () => void;
  key: number;
}

/** How long it stays, as long as the undo toast's way back. */
export const ACTION_NOTICE_MS = 8000;

class ActionNotice {
  current = $state<ActionNoticeText | null>(null);
  #key = 0;

  show(notice: Omit<ActionNoticeText, 'key'>): void {
    this.current = { ...notice, key: ++this.#key };
  }

  /** Runs its action once; the toast goes either way. */
  take(): void {
    const notice = this.current;
    this.current = null;
    notice?.run?.();
  }

  dismiss(): void {
    this.current = null;
  }
}

export const actionNotice = new ActionNotice();
