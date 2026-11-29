/*
 * The words of the rich presence, from the conversations at work on every
 * machine this app follows. Pure, so the Settings preview and the chat app
 * read the same lines.
 */
import { markFeature, PRESENCE_TEXT, type PresenceActivity, type ThreadStatus } from '@boite/contracts';
import { formatTokens } from '../format';
import { fill, strings } from '../strings';

markFeature('boite-feature:discord-presence');

/** One conversation as the presence counts it. */
export interface PresenceWork {
  status: ThreadStatus;
  /** Its project's name, null outside a project. */
  project: string | null;
  /** A subagent: another conversation delegated it. */
  child: boolean;
  /** When it last changed: the latest names the project first. */
  at: number;
}

function line(text: string): string {
  const chars = [...text.trim()];
  return chars.length > PRESENCE_TEXT.max ? `${chars.slice(0, PRESENCE_TEXT.max - 1).join('')}.` : chars.join('');
}

/** `2 agents - 3 sub agents`; a count at zero is left out. */
function counts(agents: number, subagents: number): string {
  const parts: string[] = [];
  if (agents > 0) parts.push(agents === 1 ? strings.presence.agent : fill(strings.presence.agents, { count: String(agents) }));
  if (subagents > 0) parts.push(subagents === 1 ? strings.presence.subagent : fill(strings.presence.subagents, { count: String(subagents) }));
  return parts.join(' - ');
}

/**
 * What the chat apps show: how many agents and subagents work, on which
 * project when allowed, then the tokens every machine burned today, with a
 * timer from the moment the work began. Idle when nothing runs.
 */
export function presenceActivity(work: readonly PresenceWork[], options: { projects: boolean; startedAt: number | null; tokensToday: number | null }): PresenceActivity {
  const button = strings.presence.button;
  const tokens = options.tokensToday !== null && options.tokensToday > 0 ? fill(strings.presence.tokensToday, { tokens: formatTokens(options.tokensToday) }) : null;
  const state = tokens !== null && [...tokens].length >= PRESENCE_TEXT.min ? { state: line(tokens) } : {};
  const active = work.filter(each => each.status === 'running' || each.status === 'queued' || each.status === 'waiting').sort((a, b) => b.at - a.at);
  if (active.length === 0) return { details: strings.presence.idle, ...state, button };
  const subagents = active.filter(each => each.child).length;
  const who = counts(active.length - subagents, subagents);
  const projects = [...new Set(active.map(each => each.project).filter((name): name is string => !!name))];
  const details = options.projects && projects.length > 0
    ? projects.length === 1 ? fill(strings.presence.onProject, { counts: who, project: projects[0]! }) : fill(strings.presence.onProjectMore, { counts: who, project: projects[0]!, more: String(projects.length - 1) })
    : who;
  return {
    details: line(details),
    ...state,
    ...(options.startedAt !== null ? { startedAt: options.startedAt } : {}),
    button,
  };
}
