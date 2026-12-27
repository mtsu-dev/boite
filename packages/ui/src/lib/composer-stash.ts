/*
 * The composer's stash chord: the text in the box is set aside for this
 * thread, under the one already there, and the same chord on an empty box takes it back. A toast says where
 * the text went and gives it back.
 */

import { actionNotice } from './action-notice.svelte';
import { clearStash, readStash, writeStash } from './prefs';
import { fill, strings } from './strings';
import type { Store } from './store.svelte';

export interface StashHost {
  store: () => Store;
  /** The composer's key: the open thread's id, or the draft's. */
  key: () => string;
  text: () => string;
  /** Preview comments in the box: a stash keeps plain text only, so it refuses them. */
  references: () => number;
  /** The box leaves the recalled prompt it showed. */
  forget: () => void;
  /** Empties the box as one undo step, leaving any edit of a sent prompt. */
  empty: () => void;
  put: (text: string) => void;
}

export function composerStash(host: StashHost): () => void {
  const stash = (): void => {
    const store = host.store(), text = host.text();
    if (host.references()) { store.error = strings.previewComments.stashUnsupported; return; }
    const stashKey = store.threadKey(host.key());
    if (text.trim().length > 0) {
      const before = readStash(stashKey);
      writeStash(stashKey, before === null ? text : `${before}\n\n${text}`);
      host.forget();
      host.empty();
      const keys = store.keyLabel('stash');
      actionNotice.show({
        title: strings.composer.stashed,
        ...(keys ? { detail: fill(strings.composer.stashedDetail, { keys }) } : {}),
        action: strings.composer.unstash,
        run: () => { if (host.store().threadKey(host.key()) === stashKey && host.text().trim().length === 0) stash(); }
      });
      return;
    }
    const stashed = readStash(stashKey);
    if (stashed === null) return;
    clearStash(stashKey);
    host.forget();
    host.put(stashed);
    if (actionNotice.current?.title === strings.composer.stashed) actionNotice.dismiss();
  };
  return stash;
}
