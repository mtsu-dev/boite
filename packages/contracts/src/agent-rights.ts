/*
 * A mochi's rights, in three lists the owner writes in its settings: what it
 * does alone, what it shows on a decision card and waits for, and what it
 * never does, even with the user's Go. They are instructions its context
 * block carries (agents/context.ts), not a sandbox: the core guarantees who
 * writes them and that no card removes a Never line (docs/internals/mochis.md, Rights).
 */

export interface AgentRights {
  /** It does these alone. */
  alone: string[];
  /** It shows these on a decision card and waits for the user's Go. */
  ask: string[];
  /** It never does these, even with the user's Go. */
  never: string[];
}

export const AGENT_RIGHTS_LISTS = ['alone', 'ask', 'never'] as const;
export type AgentRightsList = (typeof AGENT_RIGHTS_LISTS)[number];
export const AGENT_RIGHTS_LINES_MAX = 8;
export const AGENT_RIGHT_MAX = 120;

/**
 * The lists a new mochi starts from when its creation names none, as the core
 * writes them; the app proposes the same lines in its own language.
 */
export const AGENT_RIGHTS_PROPOSED: AgentRights = {
  alone: ['read', 'search', 'prepare a fix or a draft', 'commit locally'],
  ask: ['push', 'merge', 'send a message or a mail', 'write to an outside service', 'touch a server', 'spend money'],
  never: ['force-push', 'delete a thread', 'read a password'],
};

type Checked<T> = { ok: true; value: T } | { ok: false; message: string };

/** One line as a list stores it: trimmed, inner spaces folded. */
export const rightLine = (line: string): string => line.trim().replace(/\s+/g, ' ');
/** Two lines name the same right whatever their case and spacing. */
export const sameRight = (a: string, b: string): boolean => rightLine(a).toLowerCase() === rightLine(b).toLowerCase();

/** One list checked: at most 8 lines of 1 to 120 characters, each once. */
export function checkRightsList(raw: unknown, field: string): Checked<string[]> {
  const wrong = { ok: false as const, message: `${field}: expected at most ${AGENT_RIGHTS_LINES_MAX} lines of 1 to ${AGENT_RIGHT_MAX} characters` };
  if (!Array.isArray(raw) || raw.length > AGENT_RIGHTS_LINES_MAX) return wrong;
  const lines: string[] = [];
  for (const entry of raw) {
    if (typeof entry !== 'string') return wrong;
    const line = rightLine(entry);
    if (line.length === 0 || line.length > AGENT_RIGHT_MAX) return wrong;
    if (lines.some(kept => sameRight(kept, line))) return { ok: false, message: `${field}: ${JSON.stringify(line)} is listed twice` };
    lines.push(line);
  }
  return { ok: true, value: lines };
}

/** The three lists as a profile stores them, or why not; all empty reads as none. */
export function checkAgentRights(raw: unknown): Checked<AgentRights | null> {
  if (raw === null) return { ok: true, value: null };
  if (typeof raw !== 'object' || Array.isArray(raw)) return { ok: false, message: 'rights: expected { alone, ask, never }' };
  const lists = raw as Record<string, unknown>;
  const out: AgentRights = { alone: [], ask: [], never: [] };
  for (const list of AGENT_RIGHTS_LISTS) {
    const checked = checkRightsList(lists[list] ?? [], `rights.${list}`);
    if (!checked.ok) return checked;
    out[list] = checked.value;
  }
  return { ok: true, value: AGENT_RIGHTS_LISTS.some(list => out[list].length > 0) ? out : null };
}

/**
 * `rights` as a profile save stores it: a save that omits it keeps what the
 * record held, a new mochi of the owner's starts from the proposed lists, and a
 * built-in one from none.
 */
export function savedRights(sent: unknown, previous: { rights?: AgentRights | null } | null, builtin: boolean): Checked<AgentRights | null> {
  if (sent !== undefined) return checkAgentRights(sent);
  return { ok: true, value: previous !== null ? previous.rights ?? null : builtin ? null : { alone: [...AGENT_RIGHTS_PROPOSED.alone], ask: [...AGENT_RIGHTS_PROPOSED.ask], never: [...AGENT_RIGHTS_PROPOSED.never] } };
}

/**
 * The rights of a mochi made of several (`agents.merge`): a line keeps the
 * strictest list any of them gave it, and stays Alone only where every one
 * with rights has it there. One without rights adds no line; when none has
 * any, neither does the merged one.
 */
export function mergedAgentRights(all: readonly (AgentRights | null | undefined)[]): AgentRights | null {
  const holders = all.flatMap(rights => rights ? [rights] : []);
  if (!holders.length) return null;
  const merged: AgentRights = { alone: [], ask: [], never: [] };
  const has = (list: readonly string[], line: string) => list.some(kept => sameRight(kept, line));
  const add = (list: string[], line: string) => { if (!has(list, line)) list.push(line); };
  for (const rights of holders) for (const line of rights.never) add(merged.never, line);
  for (const rights of holders) for (const line of rights.ask) if (!has(merged.never, line)) add(merged.ask, line);
  for (const rights of holders) {
    for (const line of rights.alone) {
      if (has(merged.never, line) || has(merged.ask, line)) continue;
      add(holders.every(other => has(other.alone, line)) ? merged.alone : merged.ask, line);
    }
  }
  return merged;
}
