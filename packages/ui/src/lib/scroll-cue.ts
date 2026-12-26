/**
 * Tells whether a scroller holds more below its fold, on scroll and on any change of size of it or of what it holds.
 * WebKitGTK's overlay scrollbar shows only while scrolling: without a cue, a row cut at the fold reads as the end.
 */
export function watchMoreBelow(scroller: HTMLElement, heard: (more: boolean) => void): () => void {
  const measure = () => heard(scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop > 1);
  scroller.addEventListener('scroll', measure, { passive: true });
  const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
  // What is newly observed is told of in the same frame, once laid out: asking here would lay a page out half drawn.
  const follow = () => {
    if (!resize) return measure();
    resize.unobserve(scroller);
    for (const box of [scroller, ...scroller.children]) resize.observe(box);
  };
  follow();
  // A page drawn later (a loaded section) brings new children: they are measured too.
  const added = typeof MutationObserver === 'undefined' ? null : new MutationObserver(follow);
  added?.observe(scroller, { childList: true });
  return () => { scroller.removeEventListener('scroll', measure); resize?.disconnect(); added?.disconnect(); heard(false); };
}

/** An attachment: `data-more-below` on the scroller while it holds more below its fold, which app.css fades. */
export function moreBelow(scroller: HTMLElement): () => void {
  return watchMoreBelow(scroller, more => scroller.toggleAttribute('data-more-below', more));
}
