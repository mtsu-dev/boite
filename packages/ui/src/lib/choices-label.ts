import { fill, strings } from './strings';

/**
 * What the pill of the note under an answer says: how many choices it holds
 * (`UnaskedChoices.svelte`, and find, which reads the note as drawn). Apart
 * from `unasked-choices.ts` so that module stays free of the app's strings for
 * the benches that load the timeline's text helpers.
 */
export function choicesLabel(count: number): string {
  return count === 1 ? strings.chat.choices.one : fill(strings.chat.choices.many, { count: String(count) });
}
