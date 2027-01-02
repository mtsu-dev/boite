/**
 * A surface's head sheds its words in the order of `data-squeeze` ("1" the diff layout's, "2" Review's, "3" the count's
 * word, "4" the files), until the count fits. The widths `RightPanel.svelte` goes by are those of short figures:
 * "15 fichiers, +18917" fills a head far wider than that, and a number cut in the middle reads as another one.
 */
export function squeezeHead(clipped: HTMLElement): void {
  const head = clipped.closest<HTMLElement>('.surface-head');
  if (!head) return;
  delete head.dataset['squeeze'];
  for (const step of ['1', '2', '3', '4']) {
    if (clipped.scrollWidth <= clipped.clientWidth) return;
    head.dataset['squeeze'] = step;
  }
}
