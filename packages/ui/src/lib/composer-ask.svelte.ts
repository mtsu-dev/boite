import { untrack } from 'svelte';
import type { Store } from './store.svelte';

/**
 * The palette's Stash and Send rows (`composerRequest`): each ask runs once,
 * on the composer of the store that asked. An ask made where no composer is
 * drawn (Settings alone) waits for the one the palette brings back. Call
 * during component setup: it registers an effect.
 */
export function answerComposerAsks(store: () => Store, run: (command: Store['composerRequest']['command']) => void): void {
  $effect(() => {
    const request = store().composerRequest;
    if (!request.pending) return;
    untrack(() => { request.pending = false; run(request.command); });
  });
}
