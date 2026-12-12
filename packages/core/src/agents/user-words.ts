/**
 * The user's own words, checked. A memory pass or a nightly tidy may write
 * that the user agreed to something, preferred something or declined
 * something only by quoting them: `user said "<words>" (YYYY-MM-DD)`, and for
 * an agreement `to "<the proposal>"`, quoted from the message those words
 * answered. The core then looks for the quote in what the pass read: the
 * words in a message of the user's of that day, the proposal in the mochi's
 * message right before it. A quote it cannot find is no fact: an agreement
 * becomes "waits for the user's answer", any other line holding one is left
 * out. Lines the file already had are not checked again.
 *
 * Born of a pass that noted a mockup "approved" because a "yes, go ahead"
 * that answered another proposal followed it in the conversation.
 */

/** One message a pass read, in order. */
export interface Said { role: 'user' | 'assistant'; at: number; text: string }

/** What a check changed, for the pass's summary and the tidy's note. */
export interface WordsChecked { text: string; demoted: string[]; dropped: string[] }

/** The rule both passes carry, `name` being the mochi's. */
export function userWordsRule(name: string): string {
  return `The user's own words: write that the user agreed to, approved, validated or chose something only as: user said "<their exact words>" (YYYY-MM-DD) to "<the proposal, quoted from ${name}'s message their words answered>". A reply such as "yes, go ahead" covers only what the message right before it proposed; when it could answer several things, or the proposal came earlier, write instead that it waits for their answer. A preference or a refusal takes the same form without "to": their words, not what you infer from them, and a one-off choice is no preference. Boite checks every quote against the conversation: an agreement it cannot find there becomes "waits for the user's answer", any other line with a quote it cannot find is left out.`;
}

const OPEN = '"“«';
const CLOSE = '"”»';
const QUOTE = new RegExp(`user said\\s+[${OPEN}]([^${CLOSE}\\n]{1,400})[${CLOSE}]\\s*\\((\\d{4}-\\d{2}-\\d{2})\\)(?:\\s+to\\s+[${OPEN}]([^${CLOSE}\\n]{1,400})[${CLOSE}])?`, 'gi');
const HAS_QUOTE = new RegExp(QUOTE.source, 'i');

/** Letters and digits only, lowercase, one space between words: punctuation and quotes do not decide. */
export const normalWords = (text: string): string => ` ${text.normalize('NFKC').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim()} `;
const contains = (text: string, quote: string): boolean => {
  const wanted = normalWords(quote);
  return wanted.trim().length > 0 && normalWords(text).includes(wanted);
};
const pad = (n: number): string => String(n).padStart(2, '0');
/** The day of `at` in UTC and in local time: a pass may date a message either way. */
function daysOf(at: number): string[] {
  const date = new Date(at);
  return [date.toISOString().slice(0, 10), `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`];
}

/** Whether the user said `quoted` on `day`, and, with `proposal`, right after a message of the mochi's that holds it. */
export function saidBy(said: readonly Said[], quoted: string, day: string, proposal?: string): boolean {
  for (let index = 0; index < said.length; index += 1) {
    const message = said[index]!;
    if (message.role !== 'user' || !daysOf(message.at).includes(day) || !contains(message.text, quoted)) continue;
    if (proposal === undefined) return true;
    let before = index - 1;
    while (before >= 0 && said[before]!.role !== 'assistant') before -= 1;
    if (before >= 0 && contains(said[before]!.text, proposal)) return true;
  }
  return false;
}

/** Whether `text` quotes the user with words found in `said`. */
export function quotesUser(text: string, said: readonly Said[]): boolean {
  return [...text.matchAll(QUOTE)].some(([, quoted, day, proposal]) => saidBy(said, quoted!, day!, proposal));
}

/**
 * `text` with every quote of the user on a line `before` lacks checked
 * against `said`: an agreement not found becomes "waits for the user's
 * answer to ...", any other line with a quote not found leaves.
 */
export function checkUserWords(text: string, before: string, said: readonly Said[]): WordsChecked {
  const known = new Set(before.split('\n').map(line => line.trim()).filter(Boolean));
  const demoted: string[] = [];
  const dropped: string[] = [];
  const lines: string[] = [];
  for (const line of text.split('\n')) {
    if (known.has(line.trim()) || !HAS_QUOTE.test(line)) { lines.push(line); continue; }
    let keep = true;
    const next = line.replace(QUOTE, (whole, quoted: string, day: string, proposal: string | undefined) => {
      if (saidBy(said, quoted, day, proposal)) return whole;
      if (proposal === undefined) { keep = false; return whole; }
      return `waits for the user's answer to "${proposal.trim()}"`;
    });
    if (!keep) { dropped.push(line.trim()); continue; }
    if (next !== line) demoted.push(line.trim());
    lines.push(next);
  }
  return { text: lines.join('\n'), demoted, dropped };
}

/** The few words a summary or a note adds for what a check changed; '' when nothing. */
export function wordsNote(checked: Pick<WordsChecked, 'demoted' | 'dropped'>, skipped = 0): string {
  const parts = [
    ...(checked.demoted.length ? [`${checked.demoted.length} agreement${checked.demoted.length === 1 ? '' : 's'} not found in the conversation, left waiting for the user's answer`] : []),
    ...(checked.dropped.length ? [`${checked.dropped.length} line${checked.dropped.length === 1 ? '' : 's'} quoting words the user did not say left out`] : []),
    ...(skipped ? [`${skipped} open change${skipped === 1 ? '' : 's'} skipped`] : []),
  ];
  return parts.length ? `Boite: ${parts.join('; ')}.` : '';
}
