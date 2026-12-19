/**
 * Whether the engine sizes the composer to its text itself
 * (`field-sizing: content`, capped at the eight lines `fitHeight` stops at in
 * the composer's style), in the frame's own layout. Elsewhere `fitHeight`
 * measures it, which lays the page out twice more inside every input event.
 * Asked once per composer, so a test can stand in an engine without it.
 */
export function selfSizing(): boolean {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('field-sizing', 'content');
}

/**
 * Whether the composer's field and its paint layer both keep a scrollbar's
 * room (`scrollbar-gutter: stable`, in the composer's style): their text then
 * wraps at the same width by construction. Elsewhere the paint layer leaves
 * out the gutter the field measured, a whole pixel count read at its last
 * resize, and a stale or rounded one broke lines a word apart from the field's.
 */
export function stableGutter(): boolean {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('scrollbar-gutter', 'stable');
}

/** The box as tall as its text, up to `maxLines`. Reading the style before the auto write forces one layout, not two. */
export function fitHeight(box: HTMLTextAreaElement, maxLines: number): void {
  const line = parseFloat(getComputedStyle(box).lineHeight) || 20;
  box.style.height = 'auto';
  box.style.height = `${Math.min(box.scrollHeight, line * maxLines + 16)}px`;
}

/**
 * After an edit that only added text: grows the box when its text no longer
 * fits, below its cap. A key that still fits reads the box's own layout and
 * writes nothing, where `fitHeight`'s `auto` laid the whole page out twice per
 * key; on the Linux webview, which sizes no field itself, that was the lag of
 * fast typing in a long thread. Shrinking needs `fitHeight`.
 */
export function growHeight(box: HTMLTextAreaElement, maxLines: number): void {
  if (box.scrollHeight <= box.clientHeight) return;
  const line = parseFloat(getComputedStyle(box).lineHeight) || 20;
  if (box.offsetHeight >= line * maxLines + 16) return;
  fitHeight(box, maxLines);
}

/** Whether `after` is `before` with characters put in at one place and none taken out. */
export function addedOnly(before: string, after: string): boolean {
  const added = after.length - before.length;
  if (added <= 0) return false;
  let start = 0;
  while (start < before.length && before.charCodeAt(start) === after.charCodeAt(start)) start++;
  return after.endsWith(before.slice(start)) && after.length - (before.length - start) >= start;
}
