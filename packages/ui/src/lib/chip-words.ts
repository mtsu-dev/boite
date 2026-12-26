/** The class a chip row carries while the effort's level, without its "Effort", and the mode fit. */
export const CHIPS_SNUG = 'snug';
/** The class a chip row carries while its words cannot sit on one row. */
export const CHIPS_TIGHT = 'tight';

/**
 * Whether a chip row, its words shown, overflows: the row is wider than its
 * box, or the model's name, the one value that gives, is cut short.
 */
function squeezed(node: HTMLElement): boolean {
  if (node.scrollWidth > node.clientWidth) return true;
  return [...node.querySelectorAll<HTMLElement>('.picker > .trigger > .label')].some(label => label.scrollWidth > label.clientWidth || cut(label));
}

/** A name its ellipsis cuts by less than the pixel the widths round to. */
function cut(label: HTMLElement): boolean {
  const range = document.createRange();
  range.selectNodeContents(label);
  if (typeof range.getBoundingClientRect !== 'function') return false;
  const box = label.getBoundingClientRect().width;
  return box > 0 && range.getBoundingClientRect().width > box + 0.01;
}

/**
 * A narrow desktop composer keeps the effort and mode chips' words while they
 * fit, then the effort's level alone ("High", not "Effort High"), and drops
 * them to their icons only once the row cannot hold even that: each step is
 * measured shown, in the frame that draws it, so nothing flickers. Read again
 * when the row's width or its words change (a mode picked, another language).
 */
export function fitChipWords(node: HTMLElement): () => void {
  let frame = 0;
  const measure = (): void => {
    node.classList.remove(CHIPS_SNUG, CHIPS_TIGHT);
    if (!squeezed(node)) return;
    node.classList.add(CHIPS_SNUG);
    if (squeezed(node)) node.classList.replace(CHIPS_SNUG, CHIPS_TIGHT);
  };
  const schedule = (): void => {
    if (frame === 0) frame = requestAnimationFrame(() => { frame = 0; measure(); });
  };
  // A report comes once the row is laid out and before it is painted: read sooner, the widths made the page lay itself
  // out in the middle of a conversation's arrival, and a frame later the words that no longer fit were seen folding.
  const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
  if (resize) resize.observe(node); else measure();
  const words = new MutationObserver(schedule);
  words.observe(node, { subtree: true, childList: true, characterData: true });
  return () => {
    resize?.disconnect();
    words.disconnect();
    if (frame !== 0) cancelAnimationFrame(frame);
  };
}
