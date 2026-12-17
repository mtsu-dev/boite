/**
 * A mochi works from its own brain: none of the instructions the user wrote
 * for their own sessions reach its turns (`TurnContext.mochi`). A mochi made
 * before that hears of it once, on its next turn, with the files those
 * instructions are in, so it can keep what concerns it in its own AGENTS.md.
 * A new mochi is marked as told when it is created and never reads the note.
 */
import { realpathSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import type { Protocol, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { homePath } from '../paths.ts';
import { hostAgentsEnabled } from '../providers/resolve.ts';

/** `{ turnId }`: the turn that carried the note, null once nothing is left to tell; one that did not end done gives it back. */
export const OWN_PROMPT = 'agents:own-prompt:';

/**
 * A mochi's own turn (`TurnContext.mochi`): its conversation, a routine pass
 * apart, a memory pass or its nightly tidy. A thread the mochi delegates or
 * starts in a project is the user's kind of session and stays as it was.
 */
export function mochiTurn(core: Core, thread: ThreadSummary): boolean {
  const workforce = core.workforce;
  return !!thread.agentSessionId || workforce.apart.owns(thread.id) || workforce.memory.owns(thread.id);
}

/** The note itself: the files, what to keep from them and the one line the user hears. */
export function ownPromptNote(paths: readonly string[], agentsMd: string): string {
  return [
    'Boite: the instructions your user wrote for their own sessions no longer reach you; you work from your own brain. They are in:',
    ...paths.map(path => `- ${path}`),
    `Read them once. Copy into your own AGENTS.md (${agentsMd}) only the rules on how to talk to the user (language, tone) and on what must never be done, when they matter for your role; nothing about commands, tools, hooks or how a coding session works. Then tell the user in one line what you kept.`,
  ].join('\n');
}

/** The file at `path`, by its real path, when it is one. */
function fileAt(path: string): string | null {
  try { return statSync(path).isFile() ? realpathSync(path) : null; } catch { return null; }
}

/**
 * The instruction files the harness of `protocol` reads from the user's own
 * profile and a mochi's turn now leaves out: Claude Code's global CLAUDE.md
 * and those it found walking up from the mochi's folder, pi's global
 * AGENTS.md, DeepSeek Harness's in its home and in the shared `~/.agents`. Codex and the agents behind ACP still read theirs, so they are
 * not named.
 */
export function harnessInstructionFiles(protocol: Protocol, cwd: string, env: Record<string, string | undefined> = process.env, home = homePath()): string[] {
  if (protocol === 'claude-sdk') {
    const above: string[] = [];
    for (let dir = cwd, parent = dirname(dir); ; dir = parent, parent = dirname(dir)) {
      above.push(join(dir, 'CLAUDE.md'), join(dir, '.claude', 'CLAUDE.md'), join(dir, 'CLAUDE.local.md'));
      if (parent === dir) break;
    }
    return [join(env['CLAUDE_CONFIG_DIR'] || join(home, '.claude'), 'CLAUDE.md'), ...above];
  }
  if (protocol === 'pi') return [join(env['PI_CODING_AGENT_DIR'] || join(home, '.pi', 'agent'), 'AGENTS.md')];
  if (protocol === 'dsh') return [join(env['DSH_HOME'] || join(home, '.dsh'), 'AGENTS.md'), join(env['DSH_AGENTS_HOME'] || join(home, '.agents'), 'AGENTS.md')];
  return [];
}

/**
 * The files that held the user's own instructions for this mochi's thread,
 * once each: the Boite brain's entry files for its provider, then, unless a
 * test core keeps away from the host's profile, its harness's own.
 */
export function userInstructionFiles(core: Core, thread: ThreadSummary): string[] {
  const protocol = core.providers.require(thread.providerId).protocol;
  const candidates = [...core.brain.instructionFiles(thread.providerId), ...(hostAgentsEnabled() ? harnessInstructionFiles(protocol, thread.cwd) : [])];
  return [...new Set(candidates.map(fileAt).filter((path): path is string => path !== null))];
}
