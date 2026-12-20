import type { BoundPanel } from './right-panel.svelte';
import { observeStripOverflow } from './strip-overflow';

/** The strip's scroll position determines which ends fade and which chevrons can move. */
export function panelStrip(tabs: () => HTMLElement | undefined, panel: () => BoundPanel) {
  const edges = $state({ overflowing: false, start: false, end: false });

  function readEdges(): void {
    const node = tabs();
    if (!node) return;
    edges.start = node.scrollLeft > 1;
    edges.end = node.scrollLeft < node.scrollWidth - node.clientWidth - 1;
  }

  $effect(() => {
    const node = tabs();
    if (!node) return;
    // Remeasure when the tab list changes, including when the showing tab gets its name.
    const { surfaces, activeSurfaceId } = panel().state;
    void surfaces.length;
    return observeStripOverflow(node, (overflows) => {
      edges.overflowing = overflows;
      // A quick drag out and back can leave the width unchanged but clamp
      // scrollLeft. Reveal on each measurement, never on a manual scroll.
      if (activeSurfaceId) {
        const tab = node.querySelector<HTMLElement>(`[data-surface-id="${CSS.escape(activeSurfaceId)}"]`);
        tab?.scrollIntoView?.({ block: 'nearest', inline: 'center', behavior: 'instant' });
      }
      readEdges();
    });
  });

  function scrollBy(direction: -1 | 1): void {
    const node = tabs();
    if (!node) return;
    const step = Math.max(120, Math.round(node.clientWidth * 0.75));
    node.scrollBy({ left: step * direction, behavior: 'smooth' });
  }

  function onwheel(event: WheelEvent): void {
    const node = tabs();
    if (!node || Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
    event.preventDefault();
    node.scrollLeft += event.deltaY;
  }

  return { edges, readEdges, scrollBy, onwheel };
}
