/** Where a link goes, in Markdown: characters its finished text does not show. */
const LINK_TARGET = /\]\([^)\s]*\)/g;
/** The smallest text looked for on its own: a word of a paragraph stands in many others. */
const BLOCK = 'p, li, pre, tr, h1, h2, h3, h4, h5, h6';
const LETTER = /[\p{L}\p{N}]/u;
const RELEASES = ['pointerup', 'pointercancel'] as const;

/**
 * Keeps what a person selected in `list` as the nodes under it are drawn again:
 * an answer replaces its last block by the finished one as it completes, a long
 * answer hands its last lines to a row of its own, a long output is drawn in
 * pieces once its command ends. Without it the browser dropped the selection
 * at the end of the paragraph, before it could be copied. While the button is
 * down the place it was pressed at is kept the same way, before a word is
 * selected: the drag goes on from there. `hold` is told which nodes of the
 * list the selection ends in, none once nothing is selected.
 */
export function keptSelection(list: HTMLElement, hold: (ends: Node[]) => void = () => {}): { destroy(): void } {
  let ends: { node: Node; offset: number }[] = [];
  let isPressed = false;
  const redrawn = new MutationObserver(records => {
    if (ends.every(end => end.node.isConnected)) return;
    const added = records.flatMap(record => [...record.addedNodes]).filter((node): node is HTMLElement => node instanceof HTMLElement && node.isConnected);
    const around = records.map(record => record.target).filter((node): node is HTMLElement => node instanceof HTMLElement && node.isConnected);
    const places = ends.map(end => end.node.isConnected ? end : placeIn(added, around, end));
    const [anchor, focus] = places;
    if (anchor && focus) document.getSelection()?.setBaseAndExtent(anchor.node, anchor.offset, focus.node, focus.offset);
    ends = anchor && focus ? [anchor, focus] : [];
    if (!ends.length) redrawn.disconnect();
  });
  const selected = () => {
    const selection = document.getSelection();
    redrawn.disconnect();
    ends = [];
    hold(selection && !selection.isCollapsed ? [selection.anchorNode, selection.focusNode].filter((node): node is Node => list.contains(node)) : []);
    if (!selection || (selection.isCollapsed && !isPressed) || !list.contains(selection.anchorNode) || !list.contains(selection.focusNode)) return;
    ends = [{ node: selection.anchorNode!, offset: selection.anchorOffset }, { node: selection.focusNode!, offset: selection.focusOffset }];
    redrawn.observe(list, { childList: true, subtree: true });
  };
  const pressed = (event: PointerEvent) => { isPressed = event.isPrimary && event.button === 0; };
  const released = () => {
    if (!isPressed) return;
    isPressed = false;
    if (document.getSelection()?.isCollapsed === false) return;
    redrawn.disconnect();
    ends = [];
  };
  document.addEventListener('selectionchange', selected);
  list.addEventListener('pointerdown', pressed, true);
  for (const type of RELEASES) document.addEventListener(type, released, true);
  return { destroy() {
    document.removeEventListener('selectionchange', selected);
    list.removeEventListener('pointerdown', pressed, true);
    for (const type of RELEASES) document.removeEventListener(type, released, true);
    redrawn.disconnect();
  } };
}

/**
 * The place in `added`, or else `around` them when the text came back in
 * pieces, of a point whose nodes left the page. What left is looked for whole,
 * then by the smaller and smaller blocks the point is in: a long answer that
 * left as one row comes back cut in several.
 */
function placeIn(added: readonly HTMLElement[], around: readonly HTMLElement[], { node, offset }: { node: Node; offset: number }): { node: Node; offset: number } | null {
  const holders = [node];
  while (holders[0]!.parentNode) holders.unshift(holders[0]!.parentNode);
  let last = '';
  for (const holder of holders) {
    const text = holder.textContent ?? '';
    if (!text.trim() || text === last) continue;
    last = text;
    const before = document.createRange();
    before.setStart(holder, 0);
    before.setEnd(node, offset);
    const place = placeOf(text, before.toString().length, added, around);
    if (place) return place;
    if (holder instanceof HTMLElement && holder.matches(BLOCK)) return null;
  }
  return null;
}

/** Where the character `at` of `text` stands in `added`, or else `around` them. */
function placeOf(text: string, at: number, added: readonly HTMLElement[], around: readonly HTMLElement[]): { node: Node; offset: number } | null {
  const whole = (elements: readonly HTMLElement[]) => {
    for (const element of elements) {
      const from = (element.textContent ?? '').indexOf(text);
      if (from >= 0) return pointAt(element, from + at);
    }
    return null;
  };
  const words = text.replace(LINK_TARGET, target => '*'.repeat(target.length));
  const finished = () => {
    for (const element of added) {
      const rendered = element.textContent ?? '';
      if (renderedOffset(words, rendered, words.length) !== null) return pointAt(element, renderedOffset(words, rendered, at)!);
    }
    return null;
  };
  return whole(added) ?? finished() ?? whole(around);
}

/** Where the character `at` of `written` stands in `rendered`, the same words without their marks; null when they are other words. */
export function renderedOffset(written: string, rendered: string, at: number): number | null {
  let to = 0;
  const overSpace = () => { while (to < rendered.length && /\s/.test(rendered[to]!)) to += 1; };
  for (let from = 0; from < at; from += 1) {
    const letter = written[from]!;
    if (/\s/.test(letter)) { overSpace(); continue; }
    if (LETTER.test(letter)) overSpace();
    if (rendered[to] === letter) to += 1;
    else if (LETTER.test(letter)) return null;
  }
  return to;
}

function pointAt(element: HTMLElement, offset: number): { node: Node; offset: number } | null {
  const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  let left = offset;
  for (let text = texts.nextNode() as Text | null; text; text = texts.nextNode() as Text | null) {
    if (left <= text.length) return { node: text, offset: left };
    left -= text.length;
  }
  return null;
}
