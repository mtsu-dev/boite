// Owns what a line under the conversation leaves behind when it goes by itself, as the one that says a machine is away.

const chatOf = (line: HTMLElement): { list: HTMLElement; column: HTMLElement } | null => {
  const list = line.closest('[data-testid=chat]')?.querySelector<HTMLElement>('[data-testid=timeline]');
  const column = list?.firstElementChild;
  return list && column instanceof HTMLElement ? { list, column } : null;
};
const below = (list: HTMLElement): number => list.scrollHeight - list.scrollTop - list.clientHeight;
const heightOf = (node: HTMLElement): number => node.getBoundingClientRect().height;

/** The line is there: it takes the room that the one before it left. */
export function takesRoom(line: HTMLElement): void {
  chatOf(line)?.column.style.removeProperty('min-height');
}

/**
 * The line goes, and whoever reads the last words would see them drop by its height. The room it had stays under them
 * instead: what comes next is written there, and a reader who scrolls away gives it back.
 */
export function leavesRoom(line: HTMLElement): { duration: number } {
  const chat = chatOf(line), room = heightOf(line);
  if (chat && chat.list.scrollHeight > chat.list.clientHeight && below(chat.list) < room) {
    const { list, column } = chat, height = heightOf(column) + room;
    column.style.minHeight = `${height}px`;
    const scrolled = (): void => {
      if (below(list) < room && heightOf(column) < height + 1) return;
      column.style.removeProperty('min-height');
      list.removeEventListener('scroll', scrolled);
    };
    list.addEventListener('scroll', scrolled, { passive: true });
  }
  return { duration: 0 };
}
