/**
 * Over the chat, the right panel and its scrim stop above the chat's composer: its text, its mode and its send stay
 * in reach (RightPanel.svelte). The room under the composer's top, remeasured as the composer grows or the chat's card
 * moves. Called while the panel component initialises: `read` gives the panel's frame and whether it lies over the chat.
 */
export function composerLift(read: () => { frame: HTMLElement | null | undefined; over: boolean }): { readonly current: number } {
  let lift = $state(0);
  $effect(() => {
    const { frame, over } = read();
    const card = frame?.querySelector<HTMLElement>(':scope > main > .thread-chat');
    if (!over || !frame || !card || typeof ResizeObserver === 'undefined') { lift = 0; return; }
    const observer = new ResizeObserver(() => measure());
    let composer: HTMLElement | null = null;
    function measure(): void {
      const shown = card!.querySelector<HTMLElement>('[data-testid="composer"]:not([hidden])');
      if (shown !== composer) { if (composer) observer.unobserve(composer); composer = shown; if (shown) observer.observe(shown); }
      const top = composer?.getBoundingClientRect().top ?? 0;
      lift = top > 0 ? Math.max(0, Math.round(frame!.getBoundingClientRect().bottom - top)) : 0;
    }
    observer.observe(card);
    observer.observe(frame);
    measure();
    return () => observer.disconnect();
  });
  return { get current() { return lift; } };
}
