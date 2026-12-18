import { boiteInstruction, CHAT_VISUALS, UNASKED_CHOICES, OWN_DONE, OWN_ROUTE, OWN_SETTINGS, SHORT_ANSWERS, type BoiteInstructions, type EditableBoiteInstructionId } from '@boite/contracts';
import { REPORT_ISSUE_SKILL } from './builtin-skills.ts';

/**
 * The fixed text lives in contracts (`boite-instructions.ts`), where Settings
 * reads its defaults: here each block is placed, under its condition, with
 * the owner's edit in place of its default and nothing where they emptied it.
 */
export { CHAT_VISUALS, UNASKED_CHOICES, OWN_DONE, OWN_ROUTE, OWN_SETTINGS, SHORT_ANSWERS };

type ListedSkill = { name: string; description: string; path: string };

/** The owner's edit of one block, or its default; '' leaves it out. */
const text = (edits: BoiteInstructions | undefined, id: EditableBoiteInstructionId) => boiteInstruction(edits, id);

/** Sections join with a blank line; an emptied one leaves none behind. */
const sections = (...parts: string[]) => parts.filter(Boolean).join('\n\n');

/**
 * The mochi's prompt less Boite's tools section, the part the Boite guide
 * switch is about: what its context block carries while that guide is off.
 */
export function botGuide(edits?: BoiteInstructions): string {
  return sections(...mochiHead(edits), text(edits, 'mochi.settings'));
}

/** Who the mochi is, how it talks, what it does alone, its memory, its wakes and its threads (`mochi.*` blocks). */
function mochiHead(edits: BoiteInstructions | undefined, teams = false): string[] {
  const threads = [text(edits, 'mochi.threads'), teams ? text(edits, 'mochi.teams') : ''].filter(Boolean).join('\n');
  return [text(edits, 'mochi.intro'), text(edits, 'mochi.who'), text(edits, 'mochi.talk'), text(edits, 'mochi.alone'), text(edits, 'mochi.memory'), text(edits, 'mochi.wakes'), threads];
}

/** The default mochi prompt less its tools section. */
export const BOT_GUIDE = botGuide();

/** A bot's part in teams of bots (`docs/internals/teams.md`). */
export const TEAM_GUIDE = text(undefined, 'mochi.teams');

/** Listed skills as the guide shows them: the body stays on disk until the agent reads it. Only the heading is the owner's to edit. */
function skillLines(skills: readonly ListedSkill[], edits: BoiteInstructions | undefined): string[] {
  return skills.length ? [text(edits, 'agent.skills'), ...skills.map(skill => `${skill.name}: ${skill.description}\nFile: ${skill.path}`)].filter(Boolean) : [];
}

/** Where Boite's own logs are, while the owner lets agents read them; a skill that could not be written leaves the hint. */
function logLine(report: ListedSkill | undefined): string {
  return `Boite itself failing (turn, window, phone)? \`boite logs problems\`${report ? `; skill ${report.name}: ${report.path}` : ''}`;
}

/**
 * A mochi's whole prompt: `BOT_GUIDE`'s sections with Teams at the end of the
 * threads section, and the machine's skills, logs hint and plugins at the end
 * of the tools section. The same for every mochi of a core.
 */
export function mochiGuide(logAccess = false, skills: readonly ListedSkill[] = [], pluginLines: readonly string[] = [], teams = false, edits?: BoiteInstructions): string {
  const report = skills.find(skill => skill.name === REPORT_ISSUE_SKILL.name);
  const tools = [
    text(edits, 'mochi.tools'),
    ...skillLines(skills.filter(skill => skill !== report), edits),
    ...(logAccess ? [logLine(report)] : []),
    ...pluginLines,
  ].filter(Boolean).join('\n');
  const body = sections(...mochiHead(edits, teams), tools, text(edits, 'mochi.settings'));
  return body ? `${body}\n\n` : '';
}

/**
 * What a mochi's context block carries while the Boite guide is off: its
 * prompt less the tools section, and where its own skills are, so the names
 * its sections point to still have a file. Their descriptions stay out, as
 * the rest of Boite's guide does.
 */
export function unguidedMochiGuide(skills: readonly ListedSkill[], edits?: BoiteInstructions): string {
  return [botGuide(edits), ...(skills.length ? [`Your skills, read before using one: ${skills.map(skill => `${skill.name} (${skill.path})`).join(', ')}.`] : [])].filter(Boolean).join('\n');
}

/**
 * Session context supplied by Boite, independent of the user's brain files.
 * `bot`: a bot's thread, which gets its own prompt (`mochiGuide`) instead.
 * `teams`: the core can run Teams in this build.
 * `ownDone`: a top-level conversation, told to put itself in Done once its PRs merged.
 * `edits`: the owner's `Settings.boiteInstructions`.
 * `decisions`: the `decisions-note` experiment is on, so the agent may end with a `decisions` fence.
 */
export function agentGuide(asyncQuestions: boolean, logAccess = false, skills: readonly ListedSkill[] = [], bot = false, goalTrack = false, pluginLines: readonly string[] = [], ownDone = false, teams = false, edits?: BoiteInstructions, decisions = false): string {
  if (bot) return mochiGuide(logAccess, skills, pluginLines, teams, edits);
  const report = skills.find(skill => skill.name === REPORT_ISSUE_SKILL.name);
  const others = skills.filter(skill => skill !== report);
  const lines = [
    text(edits, 'agent.intro'),
    text(edits, 'agent.where'),
    text(edits, 'agent.pr'),
    ownDone ? text(edits, 'agent.done') : '',
    text(edits, 'agent.panel'),
    text(edits, 'agent.web'),
    // Only Linux has a virtual desktop (docs/internals/desktop.md): elsewhere the line would point at a refusal.
    [text(edits, 'agent.windows'), process.platform === 'linux' ? text(edits, 'agent.desktop') : ''].filter(Boolean).join(' '),
    text(edits, 'agent.visuals'),
    text(edits, 'agent.view'),
    // Only while the owner has the `decisions-note` experiment on (docs/internals/experiments.md).
    decisions ? text(edits, 'agent.decisions') : '',
    asyncQuestions ? text(edits, 'agent.ask') : '',
    text(edits, 'agent.secrets'),
    text(edits, 'agent.state'),
    text(edits, 'agent.tasks'),
    // Only while the user has Automatic goals on (`docs/internals/goals.md`).
    goalTrack ? text(edits, 'agent.goals') : '',
    text(edits, 'agent.projects'),
    // Only while the owner lets agents read diagnostics; a skill that could not be written leaves the hint.
    logAccess ? logLine(report) : '',
    // Same shape as the brain's list: the body stays on disk until the agent reads it.
    ...skillLines(others, edits),
    // What installed plugins add (plugins/extensions.ts): their commands, skills and prompts.
    ...pluginLines,
  ].filter(Boolean);
  return lines.length ? lines.join('\n') + '\n\n' : '';
}
