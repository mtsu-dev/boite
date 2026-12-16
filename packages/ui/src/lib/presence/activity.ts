/*
 * The words of the rich presence, from the conversations at work on every
 * machine this app follows. Pure, so the Settings preview and the chat app
 * read the same lines.
 */
import { PRESENCE_TEXT, type PresenceActivity } from '@boite/contracts';
import { fill } from '../strings';

/** One conversation as the presence counts it. */
export interface PresenceWork {
  /** Its project's name, null outside a project. */
  project: string | null;
  /** A subagent: another conversation delegated it. */
  child: boolean;
  /** When it last changed: the latest names the project first. */
  at: number;
}

/**
 * The words, in English whatever language the app speaks: every friend reads
 * the profile, in their own language, so it stays in the one Discord's
 * heading and Boite's page use, like the build's name above it.
 */
const WORDS = {
  idle: 'Idle',
  agent: '1 agent',
  agents: '{count} agents',
  subagent: '1 sub agent',
  subagents: '{count} sub agents',
  onProject: '{counts} on {project}',
  onProjectMore: '{counts} on {project} +{more}',
  tokensToday: '{tokens} tokens burned today',
  whip: '1 whip',
  whips: '{count} whips',
  whipsToday: '{whips} today',
  // Without burned, so the joined line fits the width of a Discord card.
  tokensAndWhips: '{tokens} tokens today - {whips}',
  button: 'Get Boite',
} as const;

/** `4.2M`, never the app language's `4,2 M`. */
const tokenCount = new Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 });

function line(text: string): string {
  const chars = [...text.trim()];
  return chars.length > PRESENCE_TEXT.max ? `${chars.slice(0, PRESENCE_TEXT.max - 1).join('')}.` : chars.join('');
}

/** `2 agents - 3 sub agents`; a count at zero is left out. */
function counts(agents: number, subagents: number): string {
  const parts: string[] = [];
  if (agents > 0) parts.push(agents === 1 ? WORDS.agent : fill(WORDS.agents, { count: String(agents) }));
  if (subagents > 0) parts.push(subagents === 1 ? WORDS.subagent : fill(WORDS.subagents, { count: String(subagents) }));
  return parts.join(' - ');
}

/** `1 whip`, `12 whips`, `1.2K whips`. */
function whipCount(count: number): string {
  return count === 1 ? WORDS.whip : fill(WORDS.whips, { count: tokenCount.format(count) });
}

/** The second line: the day's tokens, its whips when they are shown, or both. */
function secondLine(tokensToday: number | null, whipsToday: number | null): string | null {
  const tokens = tokensToday !== null ? tokenCount.format(tokensToday) : null;
  if (whipsToday === null) return tokens === null ? null : fill(WORDS.tokensToday, { tokens });
  const whips = whipCount(whipsToday);
  return tokens === null ? fill(WORDS.whipsToday, { whips }) : fill(WORDS.tokensAndWhips, { tokens, whips });
}

/**
 * What the chat apps show: how many agents and subagents work, on which
 * project when allowed, then the tokens every machine burned today and, when
 * asked, the whips cracked today, with a timer from the moment the work began.
 * Idle when nothing runs. `whipsToday` null leaves the whips out.
 */
export function presenceActivity(work: readonly PresenceWork[], options: { projects: boolean; startedAt: number | null; tokensToday: number | null; whipsToday?: number | null }): PresenceActivity {
  const button = WORDS.button;
  const second = secondLine(options.tokensToday, options.whipsToday ?? null);
  const state = second !== null && [...second].length >= PRESENCE_TEXT.min ? { state: line(second) } : {};
  const active = [...work].sort((a, b) => b.at - a.at);
  if (active.length === 0) return { details: WORDS.idle, ...state, button };
  const subagents = active.filter(each => each.child).length;
  const who = counts(active.length - subagents, subagents);
  const projects = [...new Set(active.map(each => each.project).filter((name): name is string => !!name))];
  const details = options.projects && projects.length > 0
    ? projects.length === 1 ? fill(WORDS.onProject, { counts: who, project: projects[0]! }) : fill(WORDS.onProjectMore, { counts: who, project: projects[0]!, more: String(projects.length - 1) })
    : who;
  return {
    details: line(details),
    ...state,
    ...(options.startedAt !== null ? { startedAt: options.startedAt } : {}),
    button,
  };
}
