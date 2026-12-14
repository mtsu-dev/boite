import { AGENT_RIGHTS_LINES_MAX, AGENT_RIGHTS_LISTS, AGENT_RIGHTS_PROPOSED, AGENT_RIGHT_MAX, rightLine, sameRight, type AgentRights } from '@boite/contracts';

/*
 * A proposed rule is stored as the core writes it (`AGENT_RIGHTS_PROPOSED`),
 * whatever language the app spoke when the mochi was made, and shown in the
 * one it speaks now. Two mochis started from the proposed lists then hold the
 * same lines, so merging them adds none, and a language switch relabels them.
 * A rule the owner wrote stays as written.
 */

type Lists = { readonly [list in keyof AgentRights]: readonly string[] };

/** Each proposed line as stored, beside the same line in `shown`, the app's language. */
function pairs(shown: Lists): [stored: string, shown: string][] {
  return AGENT_RIGHTS_LISTS.flatMap(list => AGENT_RIGHTS_PROPOSED[list].map((stored, index): [string, string] => [stored, shown[list][index] ?? stored]));
}

/** A stored line as the app shows it. */
export function shownRight(line: string, shown: Lists): string {
  return pairs(shown).find(([stored]) => sameRight(stored, line))?.[1] ?? line;
}

/** A line the owner typed as a list stores it: a proposed one in the app's language goes back to its stored form. */
export function storedRight(line: string, shown: Lists): string {
  const clean = rightLine(line);
  return pairs(shown).find(([, label]) => sameRight(label, clean))?.[0] ?? clean;
}

/** The proposed lists as a new mochi stores them. */
export const proposedRights = (): AgentRights => ({ alone: [...AGENT_RIGHTS_PROPOSED.alone], ask: [...AGENT_RIGHTS_PROPOSED.ask], never: [...AGENT_RIGHTS_PROPOSED.never] });

/** Why the lines of one list cannot be kept, for the words beside it, or null when they can. */
export type RightsListProblem = { kind: 'count'; count: number; max: number } | { kind: 'long'; max: number } | { kind: 'twice'; line: string };

export function rightsListProblem(lines: readonly string[]): RightsListProblem | null {
  if (lines.length > AGENT_RIGHTS_LINES_MAX) return { kind: 'count', count: lines.length, max: AGENT_RIGHTS_LINES_MAX };
  if (lines.some(line => rightLine(line).length > AGENT_RIGHT_MAX)) return { kind: 'long', max: AGENT_RIGHT_MAX };
  const seen: string[] = [];
  for (const line of lines) {
    if (seen.some(kept => sameRight(kept, line))) return { kind: 'twice', line: rightLine(line) };
    seen.push(line);
  }
  return null;
}
