import type { ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';

/**
 * The workspace of a child; the original parent still owns its route and delivery.
 * Without `--project` it is the parent's own, a mochi's included: only a named
 * entrusted project moves a mochi's child there.
 */
export function childProject(core: Core, parent: ThreadSummary, explicit?: string): Pick<ThreadSummary, 'projectId' | 'cwd' | 'branch'> {
  if (explicit === undefined) return parent;
  const bot = core.workforce.projects.botOf(parent.id);
  const entrusted = bot ? core.workforce.projects.projectsOf(bot) : [];
  const project = core.projects.find(explicit, 'delegation.spawn', 'project', { threadId: parent.id });
  if (!bot) {
    if (project.id !== parent.projectId) throw refused('delegation.spawn.project: ordinary conversations delegate only in their own project', { field: 'project', expected: 'the parent conversation project' });
    return parent;
  }
  if (!entrusted.includes(project.id)) throw refused(`delegation.spawn.project: ${explicit} is not entrusted to this mochi`, { field: 'project', expected: 'a live project entrusted to this mochi' });
  return { projectId: project.id, cwd: project.path, branch: null };
}
