import { lstatSync, mkdirSync, symlinkSync } from 'node:fs';
import { basename, dirname, isAbsolute, join } from 'node:path';
import type { BrainEntry, BrainSkillCoverage, BrainSkillHarness } from '@boite/contracts';
import { messageOf } from './errors.ts';
import type { BrainProfiles } from './brain-links.ts';

/** A harness's own skills folder, and what shows it is used on this machine. */
export interface SkillTarget { harness: BrainSkillHarness; name: string; path: string; profile: string; command: string }

export const SKILL_HARNESSES: readonly BrainSkillHarness[] = ['claude', 'codex', 'opencode', 'pi', 'grok'];

const WINDOWS_HINT = ' Windows refused the link. Press Win+R, open ms-settings:developers, enable Developer Mode, then press Link again.';

function present(path: string): boolean {
  try { lstatSync(path); return true; }
  catch (cause) { if ((cause as NodeJS.ErrnoException).code === 'ENOENT') return false; throw cause; }
}

/**
 * Where each harness lists skills by itself: the same profile folders and
 * overrides as the global AGENTS.md links (`brain-links.ts`).
 */
export function skillTargets({ home, env }: BrainProfiles): SkillTarget[] {
  const base = (key: string, fallback: string) => env[key] || fallback;
  const claude = base('CLAUDE_CONFIG_DIR', join(home, '.claude'));
  const codex = base('CODEX_HOME', join(home, '.codex'));
  const opencode = join(base('XDG_CONFIG_HOME', join(home, '.config')), 'opencode');
  const pi = base('PI_CODING_AGENT_DIR', join(home, '.pi', 'agent'));
  const grok = base('GROK_HOME', join(home, '.grok'));
  return [
    { harness: 'claude', name: 'Claude Code', profile: claude, path: join(claude, 'skills'), command: 'claude' },
    { harness: 'codex', name: 'Codex', profile: codex, path: join(codex, 'skills'), command: 'codex' },
    { harness: 'opencode', name: 'OpenCode', profile: opencode, path: join(opencode, 'skills'), command: 'opencode' },
    { harness: 'pi', name: 'pi', profile: pi, path: join(pi, 'skills'), command: 'pi' },
    { harness: 'grok', name: 'Grok', profile: grok, path: join(grok, 'skills'), command: 'grok' },
  ];
}

/** The brain's valid skills by folder name, the first of a repeated name winning, with their folder. */
export function brainSkillFolders(root: string, entries: readonly BrainEntry[]): Map<string, string> {
  const folders = new Map<string, string>();
  for (const entry of entries) {
    if (entry.kind !== 'skill' || entry.error) continue;
    const folder = join(root, dirname(entry.path));
    const name = basename(folder);
    if (!folders.has(name)) folders.set(name, folder);
  }
  return folders;
}

/** Whether the owner uses that harness here: its profile folder exists, or its command is on the PATH. */
function used(target: SkillTarget, env: BrainProfiles['env']): boolean {
  if (present(target.profile)) return true;
  return Bun.which(target.command, { PATH: env['PATH'] ?? env['Path'] ?? '' }) !== null;
}

/** Per-harness coverage of the brain's skills, with the last Link error of each kept until its next Link. */
export class BrainSkillLinks {
  #errors = new Map<BrainSkillHarness, { error: string; remedy?: 'windows-developer-mode' }>();

  constructor(private readonly profiles: BrainProfiles, private readonly platform = process.platform) {}

  status(root: string, entries: readonly BrainEntry[]): BrainSkillCoverage[] {
    const skills = brainSkillFolders(root, entries);
    return skillTargets(this.profiles).filter(target => used(target, this.profiles.env)).map(target => this.#coverage(target, skills));
  }

  #coverage(target: SkillTarget, skills: Map<string, string>): BrainSkillCoverage {
    const missing: string[] = [];
    let error: string | null = this.#errors.get(target.harness)?.error ?? null;
    for (const name of skills.keys()) {
      try { if (!present(join(target.path, name))) missing.push(name); }
      catch (cause) { missing.push(name); error ??= `${join(target.path, name)}: ${messageOf(cause)}`; }
    }
    const remedy = this.#errors.get(target.harness)?.remedy;
    missing.sort();
    return { harness: target.harness, name: target.name, path: target.path, total: skills.size, present: skills.size - missing.length, missing, error, ...(remedy ? { remedy } : {}) };
  }

  /**
   * One link per missing skill, to the brain's own folder. An entry already
   * there, whatever it is, stays as it is. A directory junction on Windows
   * needs no privilege; a refusal still names the Developer Mode remedy.
   */
  link(harness: BrainSkillHarness, root: string, entries: readonly BrainEntry[]): void {
    const target = skillTargets(this.profiles).find(candidate => candidate.harness === harness)!;
    this.#errors.delete(harness);
    const failures: string[] = [];
    let permission = false;
    if (!isAbsolute(target.path)) failures.push(`${target.path}: the skills folder must be an absolute path`);
    else try { mkdirSync(target.path, { recursive: true }); }
    catch (cause) { failures.push(`${target.path}: ${messageOf(cause)}`); }
    if (!failures.length) for (const [name, source] of brainSkillFolders(root, entries)) {
      const path = join(target.path, name);
      try {
        if (present(path)) continue;
        symlinkSync(source, path, this.platform === 'win32' ? 'junction' : 'dir');
      } catch (cause) {
        // Another process created it in between: left as it is.
        if ((cause as NodeJS.ErrnoException).code === 'EEXIST') continue;
        if (this.platform === 'win32' && (cause as NodeJS.ErrnoException).code === 'EPERM') permission = true;
        failures.push(`${path}: ${messageOf(cause)}`);
      }
    }
    if (failures.length) this.#errors.set(harness, { error: `${failures.join('; ')}${permission ? WINDOWS_HINT : ''}`, ...(permission ? { remedy: 'windows-developer-mode' as const } : {}) });
  }
}
