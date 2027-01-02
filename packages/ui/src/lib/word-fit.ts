/**
 * A list label cut between words. When its text does not fit its lines (one,
 * or the label's line clamp), it ends on the last whole word that fits, then
 * "\u2026"; the browser's own ellipsis cuts inside a word ("contacts p").
 * Widths come from a canvas in the label's font, so a try lays nothing out,
 * and one ResizeObserver serves every label, read when layout is clean. A
 * cut label keeps its whole text for assistive tech in a hidden copy. Without
 * a ResizeObserver (tests), the label holds its whole text.
 *
 * A one-line label may be sized by its own text (a place line's project name,
 * `flex: 0 1 auto`, the machine and the time after it). Its width is then no
 * measure of the room it has: cut, it shrank to "Orbit\u2026", which seemed
 * to fit its whole name no longer, and whole, the canvas (a pixel wider than
 * the layout) cut it again, every frame. So a cut one-line label keeps its
 * whole text in its flow, unpainted, and draws the cut over it
 * (`.word-fit-whole`, `.word-fit-shown`, controls.css): its box is the same
 * whatever it shows, and the layout, not the canvas, says whether it fits.
 */
const ELLIPSIS = '\u2026';
/** Canvas and layout round differently: a cut keeps this much room spare. */
const SLACK = 1;

const texts = new WeakMap<Element, string>();
/** `inFlow`: a one-line label (no wrap, no clamp) whose cut keeps its whole text in its flow; `positioned`: it holds the
    drawn cut without a `position` of its own. */
type FitState = { text: string; width: number; shown: string; font: string; letterSpacing: string; lines: number; inFlow: boolean; positioned: boolean };
const fitted = new WeakMap<Element, FitState>();
const live = new Set<HTMLElement>();
const cutCache = new Map<string, string>();
const CUT_CACHE_MAX = 2000;
let observer: ResizeObserver | undefined;
let pen: CanvasRenderingContext2D | null | undefined;

/** Words with their trailing spaces. A match, not a lookbehind split: Safari 15.4 has no lookbehind (docs/phone.md). */
function words(text: string): string[] {
  return text.match(/\S+\s*|\s+/g) ?? [];
}

function canvas(): CanvasRenderingContext2D | null {
  pen ??= document.createElement('canvas').getContext('2d');
  return pen;
}

/** Whether `text` fits `width`. A start of it too wide settles it: a word of 22,000 characters is never measured whole. */
function fits(text: string, width: number, measure: (text: string) => number): boolean {
  for (let size = 256; size < text.length; size *= 2) if (measure(text.slice(0, size)) > width) return false;
  return measure(text) <= width;
}

/** How much of a word too wide for its line stays on it: at least one unit, found by doubling then halving. */
function lineBreak(word: string, width: number, measure: (text: string) => number): number {
  let cut = 1;
  let over = 2;
  while (over < word.length && measure(word.slice(0, over)) <= width) {
    cut = over;
    over *= 2;
  }
  over = Math.min(over, word.length);
  while (over - cut > 1) {
    const mid = (cut + over) >>> 1;
    if (measure(word.slice(0, mid)) <= width) cut = mid;
    else over = mid;
  }
  return cut;
}

/**
 * How many lines `text` takes at `width`, wrapped the way the label wraps: between words, inside one only when it alone
 * is too wide. Past `most` lines it stops counting.
 */
export function lineCount(text: string, width: number, measure: (text: string) => number, most = Infinity): number {
  let lines = 1;
  let line = '';
  for (const token of words(text)) {
    const next = line + token;
    if (fits(next.trimEnd(), width, measure)) {
      line = next;
      continue;
    }
    if (line.trim() !== '') lines += 1;
    let rest = token;
    while (lines <= most && rest.length > 1 && !fits(rest.trimEnd(), width, measure)) {
      rest = rest.slice(lineBreak(rest, width, measure));
      lines += 1;
    }
    if (lines > most) return lines;
    line = rest;
  }
  return lines;
}

/** `text` without the spaces and punctuation that would hang before the ellipsis. */
function trimTail(text: string): string {
  let end = text.length;
  while (end > 0 && /[\s,;:.(-]/.test(text[end - 1]!)) end -= 1;
  return text.slice(0, end);
}

/**
 * The longest run of whole words that fits `lines` lines at `width` with the
 * ellipsis after it, or the whole text when it fits. A first word too wide to
 * fit alone gives the whole text back, for the CSS ellipsis to cut. A next
 * word too wide for any line is cut inside, so "Echo: averylongword" reads
 * "Echo: averyl..." rather than "Echo...".
 */
export function wordCut(text: string, width: number, lines: number, measure: (text: string) => number): string {
  const held = (shown: string): boolean => lineCount(shown, width, measure, lines) <= lines;
  if (held(text)) return text;
  const parts = words(text);
  const at = (count: number): string => trimTail(parts.slice(0, count).join('')) + ELLIPSIS;
  let low = 0;
  let high = parts.length - 1;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (held(at(mid))) low = mid;
    else high = mid - 1;
  }
  if (low === 0) return text;
  const next = parts[low];
  if (next === undefined || fits(next.trimEnd(), width, measure)) return at(low);
  // Characters, not UTF-16 units: an emoji is never split in half.
  const head = parts.slice(0, low).join('');
  const chars = Array.from(next.trimEnd());
  let keep = 0;
  let most = chars.length - 1;
  while (keep < most) {
    const mid = Math.ceil((keep + most) / 2);
    if (held(head + chars.slice(0, mid).join('') + ELLIPSIS)) keep = mid;
    else most = mid - 1;
  }
  return keep === 0 ? at(low) : head + chars.slice(0, keep).join('') + ELLIPSIS;
}

/** A cut one-line label holding its drawn cut with `position: relative`, and the inline position it gives back once whole. */
const holding = new WeakMap<HTMLElement, string>();

function release(node: HTMLElement): void {
  node.style.textOverflow = '';
  const before = holding.get(node);
  if (before === undefined) return;
  holding.delete(node);
  node.style.position = before;
}

function show(node: HTMLElement, text: string, shown: string, cut?: Pick<FitState, 'inFlow' | 'positioned'>): void {
  if (shown === text) {
    if (node.childElementCount > 0 || node.textContent !== text) node.textContent = text;
    release(node);
    return;
  }
  const visible = document.createElement('span');
  visible.setAttribute('aria-hidden', 'true');
  visible.textContent = shown;
  const whole = document.createElement('span');
  whole.textContent = text;
  if (cut?.inFlow) {
    // The whole text, read by assistive tech and laid out unpainted, keeps the box; the cut is drawn over it.
    whole.className = 'word-fit-whole';
    visible.className = 'word-fit-shown';
    // The label's own ellipsis would be drawn too, a second one at the end of its box.
    node.style.textOverflow = 'clip';
    if (!cut.positioned && !holding.has(node)) { holding.set(node, node.style.position); node.style.position = 'relative'; }
    node.replaceChildren(whole, visible);
    return;
  }
  release(node);
  whole.className = 'visually-hidden';
  node.replaceChildren(visible, whole);
}

function cachedCut(pen: CanvasRenderingContext2D, font: string, letterSpacing: string, lines: number, width: number, text: string): string {
  const key = `${font}\0${letterSpacing}\0${lines}\0${Math.round(width * 2)}\0${text}`;
  const hit = cutCache.get(key);
  if (hit !== undefined) return hit;
  pen.font = font;
  if ('letterSpacing' in pen) pen.letterSpacing = letterSpacing;
  const shown = wordCut(text, width - SLACK, lines, (part: string) => pen.measureText(part).width);
  if (cutCache.size >= CUT_CACHE_MAX) cutCache.clear();
  cutCache.set(key, shown);
  return shown;
}

type PendingWrite = { node: HTMLElement; state: FitState };

/** Whether a one-line label's whole text, always in its flow, fits its box: the layout's word, not the canvas's. */
function wholeFits(node: HTMLElement): boolean {
  return node.scrollWidth <= node.clientWidth;
}

/**
 * Two-phase batch: read every node's style and measure on canvas before writing any DOM,
 * so a burst of mounted rows never interleaves getComputedStyle with replaceChildren.
 */
function fitBatch(items: Array<{ node: HTMLElement; width: number }>, force = false): void {
  const ctx = canvas();
  const writes: PendingWrite[] = [];
  for (const { node, width } of items) {
    if (!node.isConnected) continue;
    const text = texts.get(node) ?? '';
    const prev = fitted.get(node);
    if (!force && prev && prev.text === text && Math.abs(prev.width - width) < 0.5) continue;
    let shown = text;
    let font = '';
    let letterSpacing = '0px';
    let lines = Infinity;
    let inFlow = false;
    let positioned = false;
    if (ctx && width > 0) {
      const style = getComputedStyle(node);
      const clamp = Number.parseInt(style.getPropertyValue('-webkit-line-clamp'), 10);
      inFlow = !(Number.isFinite(clamp) && clamp > 0) && style.whiteSpace === 'nowrap';
      lines = inFlow ? 1 : Number.isFinite(clamp) && clamp > 0 ? clamp : Infinity;
      positioned = style.position !== 'static' && !holding.has(node);
      if (lines !== Infinity) {
        font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
        letterSpacing = style.letterSpacing === 'normal' ? '0px' : style.letterSpacing;
        shown = inFlow && wholeFits(node) ? text : cachedCut(ctx, font, letterSpacing, lines, width, text);
      }
    }
    writes.push({ node, state: { text, width, shown, font, letterSpacing, lines, inFlow, positioned } });
  }
  for (const { node, state } of writes) {
    const prev = fitted.get(node);
    fitted.set(node, state);
    if (!prev || prev.shown !== state.shown || prev.text !== state.text || prev.inFlow !== state.inFlow) show(node, state.text, state.shown, state);
  }
}

function refitAll(): void {
  cutCache.clear();
  const items: Array<{ node: HTMLElement; width: number }> = [];
  for (const node of live) {
    if (node.isConnected) items.push({ node, width: node.clientWidth });
  }
  if (items.length > 0) fitBatch(items, true);
}

export function wordFit(node: HTMLElement, text: string): { update(text: string): void; destroy(): void } {
  texts.set(node, text);
  fitted.delete(node);
  node.textContent = text;
  if (typeof ResizeObserver === 'undefined') return { update: (next) => { texts.set(node, next); node.textContent = next; }, destroy() {} };
  if (!observer) {
    observer = new ResizeObserver((entries) => {
      const items: Array<{ node: HTMLElement; width: number }> = [];
      for (const entry of entries) items.push({ node: entry.target as HTMLElement, width: entry.contentRect.width });
      if (items.length > 0) fitBatch(items);
    });
    // A web font that lands after the first fit changes every width.
    document.fonts?.addEventListener?.('loadingdone', refitAll);
  }
  live.add(node);
  observer.observe(node);
  return {
    update(next) {
      if (next === texts.get(node)) return;
      texts.set(node, next);
      const prev = fitted.get(node);
      const ctx = canvas();
      if (ctx && prev && prev.width > 0 && !prev.inFlow && prev.lines !== Infinity) {
        const shown = cachedCut(ctx, prev.font, prev.letterSpacing, prev.lines, prev.width, next);
        fitted.set(node, { ...prev, text: next, shown });
        if (prev.shown !== shown || prev.text !== next) show(node, next, shown, prev);
      } else if (prev?.inFlow) {
        // The layout fits a one-line label: whole now, then read on the next frame, as when it mounted.
        fitted.delete(node);
        show(node, next, next);
        observer?.unobserve(node);
        observer?.observe(node);
      } else {
        if (prev) fitted.set(node, { ...prev, text: next, shown: next });
        show(node, next, next);
      }
    },
    destroy() {
      observer?.unobserve(node);
      live.delete(node);
      fitted.delete(node);
    }
  };
}
