import { flushSync } from 'svelte';
import { afterEach, expect, test } from 'vitest';
import { answerComposerAsks } from './composer-ask.svelte';
import { runCommand } from './command-table';
import type { Store } from './store.svelte';

let stop: (() => void) | undefined;
afterEach(() => { stop?.(); stop = undefined; });

function fakeStore() {
  const layout = $state({ composerRequest: { command: 'stash', pending: false } as Store['composerRequest'] });
  return {
    get composerRequest() { return layout.composerRequest; },
    set composerRequest(value) { layout.composerRequest = value; },
    showChat() {},
  } as unknown as Store;
}

function mountComposer(store: Store, ran: string[]) {
  stop = $effect.root(() => answerComposerAsks(() => store, command => ran.push(command)));
  flushSync();
}

test('an ask made from Settings runs once on the composer the palette brings back, and not again on the next mount', () => {
  const store = fakeStore();
  const ran: string[] = [];
  // Settings alone draws no composer: the ask comes first, the box mounts after it.
  runCommand(store, 'stash', false);
  mountComposer(store, ran);
  expect(ran).toEqual(['stash']);
  runCommand(store, 'send-and-draft', false);
  flushSync();
  expect(ran).toEqual(['stash', 'send-and-draft']);
  stop?.();
  mountComposer(store, ran);
  expect(ran).toEqual(['stash', 'send-and-draft']);
});
