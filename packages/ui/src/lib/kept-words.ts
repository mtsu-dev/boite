import { fill, strings } from './strings';
import { strings as english } from './strings/en/kept';
import { strings as refusals } from './strings/en/said';

/**
 * What the core keeps in its own English, such as why a turn failed, is read by agents too, by older clients, and a year
 * later: it has no code beside it, and is known by its words. The English catalogue holds each as the core writes it
 * (`kept-words.test.ts` finds them in its sources), with a name for what stands in it.
 */
const SHAPES = Object.entries(english.kept).map(([code, sentence]) => shaped(() => strings.kept[code as keyof typeof english.kept], sentence));

/** Refusals that the core keeps too, without the code beside them: why the install of a plugin failed. */
export const KEPT_REFUSALS = ['plugin-late', 'plugin-sha', 'plugin-failed', 'plugin-http', 'plugin-large', 'plugin-stalled', 'plugin-broke', 'plugin-larger', 'plugin-runtime'] as const;
SHAPES.push(...KEPT_REFUSALS.map(code => shaped(() => strings.said[code], refusals.said[code])));

function shaped(words: () => string, sentence: string) {
  return { words, parts: sentence.split(/\{(\w+)\}/) };
}

/**
 * What stands in a sentence, by name, or null when the text is another one. What is between two names is looked for
 * once, from left to right, so that a long text of another program costs no more than its length.
 */
function standsIn(text: string, parts: readonly string[]): Record<string, string> | null {
  const end = text.length - parts.at(-1)!.length;
  if (parts.length === 1) return text === parts[0] ? {} : null;
  if (!text.startsWith(parts[0]!) || !text.endsWith(parts.at(-1)!)) return null;
  const found: Record<string, string> = {};
  let from = parts[0]!.length;
  for (let at = 1; at < parts.length; at += 2) {
    const to = at + 2 === parts.length ? end : text.indexOf(parts[at + 1]!, from + 1);
    if (to <= from || to > end) return null;
    found[parts[at]!] = text.slice(from, to);
    from = to + parts[at + 1]!.length;
  }
  return found;
}

/** One of them in the reader's language, with what stands in it. */
function known(sentence: string): string | null {
  for (const { words, parts } of SHAPES) {
    const found = standsIn(sentence, parts);
    if (found) return fill(words(), Object.fromEntries(Object.entries(found).map(([name, said]) => [name, keptText(said)])));
  }
  return null;
}

/** Such a sentence in the reader's language, and as it came what another program said after it; any other words as they came. */
export function keptText(sentence: string): string {
  const whole = known(sentence);
  if (whole !== null) return whole;
  // Two sentences at most are the core's own ahead of another's words.
  for (let end = sentence.indexOf('. '), left = 2; end > 0 && left > 0; end = sentence.indexOf('. ', end + 1), left -= 1) {
    const own = known(sentence.slice(0, end + 1));
    if (own !== null) return own + sentence.slice(end + 1);
  }
  return sentence;
}
