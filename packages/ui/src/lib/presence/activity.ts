/*
 * The words of the rich presence, from the conversations at work on every
 * machine this app follows. Pure, so the Settings preview and the chat app
 * read the same lines.
 */
import { markFeature, PRESENCE_TEXT, type PresenceActivity } from '@boite/contracts';
import { fill } from '../strings';

markFeature('boite-feature:discord-presence');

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

/**
 * What the chat apps show: how many agents and subagents work, on which
 * project when allowed, then the tokens every machine burned today, with a
 * timer from the moment the work began. Idle when nothing runs.
 */
export function presenceActivity(work: readonly PresenceWork[], options: { projects: boolean; startedAt: number | null; tokensToday: number | null }): PresenceActivity {
  const button = WORDS.button;
  const tokens = options.tokensToday !== null ? fill(WORDS.tokensToday, { tokens: tokenCount.format(options.tokensToday) }) : null;
  const state = tokens !== null && [...tokens].length >= PRESENCE_TEXT.min ? { state: line(tokens) } : {};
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
