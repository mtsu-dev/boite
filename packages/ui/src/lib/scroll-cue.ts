/**
 * Tells whether a scroller holds more below its fold, on scroll and on any change of size of it or of what it holds.
 * WebKitGTK's overlay scrollbar shows only while scrolling: without a cue, a row cut at the fold reads as the end.
 */
export function watchMoreBelow(scroller: HTMLElement, heard: (more: boolean) => void): () => void {
  const measure = () => heard(scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop > 1);
  measure();
  scroller.addEventListener('scroll', measure, { passive: true });
  const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
  const follow = () => { resize?.observe(scroller); for (const child of scroller.children) resize?.observe(child); };
  follow();
  // A page drawn later (a loaded section) brings new children: they are measured too.
  const added = typeof MutationObserver === 'undefined' ? null : new MutationObserver(() => { follow(); measure(); });
  added?.observe(scroller, { childList: true });
  return () => { scroller.removeEventListener('scroll', measure); resize?.disconnect(); added?.disconnect(); heard(false); };
}

/** An attachment: `data-more-below` on the scroller while it holds more below its fold, which app.css fades. */
export function moreBelow(scroller: HTMLElement): () => void {
  return watchMoreBelow(scroller, more => scroller.toggleAttribute('data-more-below', more));
}
