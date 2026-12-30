/**
 * What `answers.ts --limits` fails for: a change that held the journal, or an answer that a person waits for.
 *
 * Another program on the machine makes anything slow once, so what counts is the best of the repeats: a change that held
 * the journal too long in every one of them, an answer that was never quick. Only answers with the journal in memory
 * count (`warm`, `write`), and the two waits of a start. Those from the disk (`cold`) or beside agents at work (`crowd`)
 * say how fast the machine is.
 */

/** What was asked, its times in milliseconds, one for each repeat. */
export interface Answered { what: string; ms: number[] }
/** One time that a phase of the bench was gone through. */
export interface Repeat { phase: string; from: number; until: number }
/** A change that held the journal for more than 10 ms, as the core says in its log, and when that was half over. */
export interface Held { place: string; ms: number; at: number }

/** `store/tx.rs` names a change in the log from here on, so a shorter one is not known. No change was over it in each repeat. */
export const HOLD = 10;
/** `router.rs` calls an answer slow from here on. The slowest one that is not below took 7.9 ms on six of GitHub's machines. */
export const ANSWER = 20;

/**
 * The answers that are slower and that nobody has made quick yet, each with what it may take: about twice what it took on
 * the slowest of those machines. One that was made quick leaves this list.
 */
export const KNOWN: Record<string, number> = {
  'threads.get (5,000 messages, whole parts)': 140,
  'threads.search (a word said everywhere)': 75,
  'threads.search (two words)': 75,
  'threads.search (the middle of a word)': 60,
  'threads.search (a rare word)': 60,
  'diagnostics.summary': 35,
  // Before a person sees anything, with the journal out of memory: medians of 28 to 45 and 28 to 85 on eight machines,
  // and up to 237 and 851 once where the disk was busy.
  'start to the first connection': 200,
  'start, all it asks at once': 250,
};

/** What `store/tx.rs` says in the log of a change that held the journal over `HOLD`. */
export function heldFor(message: string): { place: string; ms: number } | null {
  const [, place, time, unit] = /the change at (\S+) held the journal for ([\d.]+)(m?s)/.exec(message) ?? [];
  return place ? { place, ms: Number(time) * (unit === 's' ? 1000 : 1) } : null;
}

/** What the made-up journal has nothing for, and what a core says then: it is off there, or is not there. */
const REFUSED: Record<string, string> = {
  'threads.agentShape': 'this thread runs echo',
  'panelApps.list': 'Panel apps are off',
  'incidents.list': 'incidents are off',
  'projects.icon': 'this project has no image icon',
  'worktrees.list': 'is not a git repository',
  'git.status': 'is not inside a git repository',
  'push.status': 'for a paired device',
};

const ASKED = /^(?:warm|write) /;
const JUDGED = /^(?:warm |write |start to |start, )/;

export function tooSlow(answers: Answered[], known = KNOWN): string[] {
  return answers.filter(({ what, ms }) => JUDGED.test(what) && ms.length > 0).flatMap(({ what, ms }) => {
    const [best, most] = [Math.min(...ms), known[what.replace(ASKED, '')] ?? ANSWER];
    return best > most ? [`${what} took ${best.toFixed(1)} ms at best in ${ms.length} times, and may take ${most}`] : [];
  });
}

/** What a core refused, each as its side, the question and why. One that it answers no more would never be slow again. */
export function unanswered(problems: string[]): string[] {
  const asked = problems.map((problem) => problem.slice(problem.indexOf(' ') + 1));
  return asked.filter((problem) => {
    const words = REFUSED[/^[\w.]+/.exec(problem)?.[0] ?? ''];
    return !words || !problem.includes(words);
  });
}

/** The core names a change by its file and line, and the same one can hold the journal more than once in a repeat: its longest counts. */
export function tooLong(held: Held[], repeats: Repeat[]): string[] {
  const places = [...new Set(held.map(({ place }) => place))];
  return [...new Set(repeats.map(({ phase }) => phase))].flatMap((phase) => {
    const all = repeats.filter((repeat) => repeat.phase === phase);
    return places.flatMap((place) => {
      const longest = all.map(({ from, until }) => Math.max(0, ...held.filter((one) => one.place === place && one.at >= from && one.at <= until).map(({ ms }) => ms)));
      const best = Math.min(...longest);
      return best > HOLD ? [`the change at ${place} held the journal for ${best.toFixed(1)} ms at best in ${all.length} times (${phase}), and may for ${HOLD}`] : [];
    });
  });
}
