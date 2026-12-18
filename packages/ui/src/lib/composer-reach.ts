import { getContext, setContext } from 'svelte';

/**
 * Whether the conversation on screen shows a composer, for a message that
 * writes into it (the note's other reading, `UnaskedChoices`). `ChatView`
 * provides it from the same condition that draws the composer: a team chat,
 * a done or locked conversation and one moving to another machine have none.
 */
const KEY = Symbol('composer-reach');

export function provideComposerReach(shown: () => boolean): void {
  setContext(KEY, shown);
}

/** True outside a `ChatView` (a test mounting a message alone). */
export function composerShown(): () => boolean {
  return getContext<(() => boolean) | undefined>(KEY) ?? (() => true);
}
