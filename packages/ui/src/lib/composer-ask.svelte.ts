import { untrack } from 'svelte';
import type { Store } from './store.svelte';

/**
 * The palette's Stash and Send rows (`composerRequest`): each ask runs once,
 * on the composer of the store that asked. A Store swapped under the
 * composer brings its own serial, which is not an ask. Call during component
 * setup: it registers an effect.
 */
export function answerComposerAsks(store: () => Store, run: (command: Store['composerRequest']['command']) => void): void {
  let seen = untrack(() => ({ store: store(), serial: store().composerRequest.serial }));
  $effect(() => {
    const owner = store();
    const request = owner.composerRequest;
    const fresh = seen.store === owner && request.serial !== seen.serial;
    seen = { store: owner, serial: request.serial };
    if (fresh) untrack(() => run(request.command));
  });
}
