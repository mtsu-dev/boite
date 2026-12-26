/** How often a page looks after itself while nobody looks at it. */
export const REST_BEAT_MS = 10_000;

/**
 * Runs `look` every `every` ms while the page is shown and used, every
 * `REST_BEAT_MS` once it is at rest (`data-at-rest`, lib/at-rest.ts: behind
 * another application, or nobody at the PC), and never while it is hidden: a
 * window left open all day must not wake the processor each second for a check
 * nobody would see. The return of the person is a beat of its own, so what
 * waited is right at once. `look` is told how many ms this beat waited, and
 * null at the start and each time a hidden page shows again, when nothing
 * before can be compared. Returns the way to stop.
 */
export function beat(look: (waited: number | null) => void, every: number, root: HTMLElement = document.documentElement): () => void {
  let timer: ReturnType<typeof setInterval> | undefined;
  let pace = 0;
  const follow = (): void => {
    const before = pace;
    pace = document.visibilityState === 'hidden' ? 0 : root.hasAttribute('data-at-rest') ? Math.max(every, REST_BEAT_MS) : every;
    if (pace === before) return;
    clearInterval(timer);
    timer = undefined;
    if (pace === 0) return;
    const waited = pace;
    timer = setInterval(() => look(waited), waited);
    if (before === 0) look(null);
    else if (waited < before) look(before);
  };
  const rest = new MutationObserver(follow);
  rest.observe(root, { attributes: true, attributeFilter: ['data-at-rest'] });
  document.addEventListener('visibilitychange', follow);
  follow();
  return () => {
    rest.disconnect();
    document.removeEventListener('visibilitychange', follow);
    clearInterval(timer);
  };
}
