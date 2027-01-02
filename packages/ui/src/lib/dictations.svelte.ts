import type { Dictation } from './dictation.svelte';
import type { Store } from './store.svelte';

/** What is being said, or was and is not written yet: it goes on wherever the person goes in the app. */
class Dictations {
  /** The latest last. One microphone at a time; the others are still being written, or failed and can be heard again. */
  all = $state.raw<readonly Dictation[]>([]);
  /** How many message boxes are there to show it beside. */
  boxes = $state(0);
  /** A phone's list, the settings or the panel are over them. */
  covered = $state(false);

  /** That of one box. */
  of(store: Store, name: string): Dictation | null { return this.all.findLast(one => one.store === store && one.of === name) ?? null; }
  /** That whose microphone is open: a person who is heard sees it, whatever else waits. */
  get open(): Dictation | null { return this.all.findLast(one => one.phase === 'opening' || one.phase === 'recording') ?? null; }
  get latest(): Dictation | null { return this.open ?? this.all.at(-1) ?? null; }
  /** One microphone is open at a time, and none once the person wants no voice. */
  rest(): void { for (const one of this.all) one.rest(); }
  /** Those of a machine that leaves the list go with it. */
  leave(store: Store): void { for (const one of this.all) if (one.store === store) one.cancel(); }
  /** Whether no message box shows it. */
  get alone(): boolean { return this.boxes === 0 || this.covered; }
}
export const dictations = new Dictations();
