/**
 * What a phone's page tells the navigation around it. A page that opens a
 * conversation of its own, as Agents does, sets `detail` while it shows one:
 * the bottom bar steps aside for its composer, as it does for a thread.
 */
export const mobileChrome = $state({ detail: false });

/** Place the cached list once, leaving notification links and later navigation alone. */
export function placeStartupList(available: () => boolean, show: () => void): () => void {
  let placed = false;
  $effect.pre(() => {
    if (!placed && available()) { placed = true; show(); }
  });
  return () => { placed = true; };
}
