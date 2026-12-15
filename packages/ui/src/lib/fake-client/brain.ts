/** The brain folder: its configuration, what it holds and its sync. */
import { RpcErrorCode } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { BrainSkillCoverage, BrainSkillHarness } from '@boite/contracts';
import type { FakeContext, FakeMethods } from './context';

const SKILL_HARNESSES: readonly BrainSkillHarness[] = ['claude', 'codex', 'opencode', 'pi', 'grok'];

/**
 * What each harness's own skills folder holds of the fake brain's skills:
 * Claude Code and Codex all of them, OpenCode one, pi none (its folder is
 * absent). Grok is not installed, so it has no row, as in the core.
 */
function skillCoverage(names: string[]): BrainSkillCoverage[] {
  const rows: [BrainSkillHarness, string, string, string[]][] = [
    ['claude', 'Claude Code', '.claude/skills', names],
    ['codex', 'Codex', '.codex/skills', names],
    ['opencode', 'OpenCode', '.config/opencode/skills', names.slice(0, 1)],
    ['pi', 'pi', '.pi/agent/skills', []],
  ];
  return rows.map(([harness, name, path, present]) => ({
    harness, name, path: `/home/user/${path}`, total: names.length, present: present.length,
    missing: names.filter(skill => !present.includes(skill)).sort(), error: null,
  }));
}

export function brainMethods(ctx: FakeContext) {
  return {
    'brain.commands': async () => ctx.brain.config.path ? ctx.brain.entries
      .filter(entry => entry.kind === 'skill' && !entry.error && entry.disableModelInvocation)
      .filter((entry, index, entries) => entries.findIndex(other => other.name === entry.name) === index)
      .map(entry => ({ name: entry.name, description: entry.description, hint: null })) : [],
    'brain.status': async () => structuredClone(ctx.brain),
    'brain.configure': async (config) => {
        if (typeof config.enabled !== 'boolean' || (config.enabled && !config.path) || (config.path !== null && (typeof config.path !== 'string' || !/^(?:[A-Za-z]:[\\/]|\/)/.test(config.path)))) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'brain.path must be an absolute folder path or null; enabled must be a boolean' });
        const autoPull = config.autoPull === undefined ? ctx.brain.config.autoPull : config.autoPull;
        const globalInstructions = config.globalInstructions === undefined ? ctx.brain.config.globalInstructions : config.globalInstructions;
        if (globalInstructions !== undefined && typeof globalInstructions !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'brain.globalInstructions must be a boolean' });
        const boiteGuide = config.boiteGuide === undefined ? ctx.brain.config.boiteGuide : config.boiteGuide;
        if (boiteGuide !== undefined && typeof boiteGuide !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'brain.boiteGuide must be a boolean' });
        if (autoPull !== undefined && (!autoPull || typeof autoPull.onStartup !== 'boolean' || !Number.isInteger(autoPull.intervalMinutes) || autoPull.intervalMinutes < 0 || autoPull.intervalMinutes > 1440)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'brain.autoPull.onStartup must be a boolean; intervalMinutes must be an integer from 0 to 1440' });
        const pathChanged = ctx.brain.config.path !== config.path;
        if (pathChanged) ctx.brain.lastSync = null;
        ctx.brain.config = { ...config, ...(autoPull ? { autoPull: { ...autoPull } } : {}), ...(globalInstructions !== undefined ? { globalInstructions } : {}), ...(boiteGuide !== undefined ? { boiteGuide } : {}) };
        ctx.brain.links = config.path && config.enabled && globalInstructions ? [
          ['Claude Code', '.claude/CLAUDE.md'], ['Codex', '.codex/AGENTS.md'], ['OpenCode', '.config/opencode/AGENTS.md'],
          ['pi', '.pi/agent/AGENTS.md'], ['Grok', '.grok/AGENTS.md'], ['Gemini / Antigravity', '.gemini/GEMINI.md'], ['Muse', '.config/muse/AGENTS.md'],
        ].map(([name, path]) => ({ name: name!, path: `/home/user/${path}`, state: 'linked' as const, error: null })) : [];
        // A folder named no-agents has no AGENTS.md: every harness row is blocked by that one cause, as in the core.
        const noAgents = !!config.path?.includes('no-agents');
        if (noAgents) ctx.brain.links = ctx.brain.links.map(link => ({
          ...link, state: 'blocked', error: `${config.path}/AGENTS.md: expected a readable AGENTS.md for global instructions`, remedy: 'brain-agents-md',
        }));
        else if (ctx.brainLinkPermission) ctx.brain.links = ctx.brain.links.map(link => ({
          ...link, state: 'blocked', error: `EPERM: symlink at ${link.path}`, remedy: 'windows-developer-mode',
        }));
        ctx.brain.entries = config.path ? [
          ...noAgents ? [] : [{ kind: 'instructions' as const, name: 'AGENTS.md', path: 'AGENTS.md', description: '', error: null }],
          { kind: 'skill', name: 'code-review', path: 'skills/code-review/SKILL.md', description: 'Review changes and check the affected behavior.', error: null },
          { kind: 'skill', name: 'focus', path: 'skills/focus/SKILL.md', description: 'Work through one task at a time.', error: null, disableModelInvocation: true },
          { kind: 'plugin', name: 'team-tools', path: 'plugins/team-tools/.claude-plugin/plugin.json', description: 'Shared tools for the team.', error: null },
        ] : [];
        const skillFolders = ctx.brain.entries.filter(entry => entry.kind === 'skill' && !entry.error).map(entry => entry.path.split('/').at(-2)!);
        if (!config.path) delete ctx.brain.skills;
        else if (!ctx.brain.skills || pathChanged) ctx.brain.skills = skillCoverage(skillFolders);
        ctx.brain.git = config.path ? { branch: 'main', upstream: 'origin/main', ahead: 0, behind: 0, dirty: false } : null;
        ctx.emit('brain.configured', structuredClone(ctx.brain.config));
        return structuredClone(ctx.brain);
    },
    'brain.linkSkills': async ({ harness }) => {
        if (!SKILL_HARNESSES.includes(harness)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `brain.linkSkills.harness ${String(harness)}: expected one of ${SKILL_HARNESSES.join(', ')}`, data: { field: 'harness' } });
        if (!ctx.brain.config.path) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'brain.linkSkills: connect a brain folder first; its skills are what gets linked' });
        const row = ctx.brain.skills?.find(candidate => candidate.harness === harness);
        if (!row) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `brain.linkSkills: ${harness} has no profile folder and is not installed on this machine`, data: { field: 'harness' } });
        Object.assign(row, { present: row.total, missing: [], error: null });
        return structuredClone(ctx.brain);
    },
    'brain.sync': async () => {
        if (!ctx.brain.git) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'brain.path must point to the root of a Git checkout to synchronize' });
        ctx.brain.lastSync = Date.now();
        return structuredClone(ctx.brain);
    },
  } satisfies Partial<FakeMethods>;
}
