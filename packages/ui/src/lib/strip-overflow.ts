/**
 * Whether the right panel's tab strip needs its scroll chevrons. The chevrons
 * sit beside the tabs, so while they show the tabs are `chevronRoom` narrower
 * than they would be without them. Measuring the narrowed box alone kept the
 * chevrons up at a width where every tab fits once they are gone.
 */
export function stripOverflows(scrollWidth: number, clientWidth: number, chevronRoom: number, showing: boolean): boolean {
  return scrollWidth - (clientWidth + (showing ? chevronRoom : 0)) > 1;
}

/** Measure the tabs now and whenever the strip resizes, including when its chevrons appear. */
export function observeStripOverflow(tabs: HTMLElement, update: (overflows: boolean) => void): (() => void) | void {
  let width = 0;
  function measure(): void {
    width = tabs.clientWidth;
    // A phone sheet can start at zero width. The observer calls again once it has room.
    if (!width) return;
    const strip = tabs.parentElement ?? tabs;
    const gap = parseFloat(getComputedStyle(strip).columnGap) || 0;
    const chevrons = strip.querySelectorAll<HTMLElement>(':scope > .chev');
    const room = [...chevrons].reduce((sum, chevron) => sum + chevron.offsetWidth + gap, 0);
    update(stripOverflows(tabs.scrollWidth, width, room, chevrons.length > 0));
  }

  measure();
  if (typeof ResizeObserver === 'undefined') return;
  // Toggling chevrons inside the observer would resize its target in the same frame.
  let frame = 0;
  const observer = new ResizeObserver(() => {
    // The initial notification repeats the opening measurement. Revealing the
    // tab again would undo a manual scroll. Keep any real resize already queued.
    if (tabs.clientWidth === width) return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(measure);
  });
  observer.observe(tabs);
  return () => {
    cancelAnimationFrame(frame);
    observer.disconnect();
  };
}
