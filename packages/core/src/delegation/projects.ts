import type { ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';

/** Only a spawn can name another project. A build gets no project inventory. */
export function matchingProject(core: Core, name: string, action: 'spawn' | 'build') {
  const live = core.projects.list().filter(project => !core.projects.isDrafts(project));
  const found = live.filter(project => project.name.trim().toLowerCase() === name.trim().toLowerCase());
  if (found.length === 1) return found[0]!;
  if (action === 'build') throw refused('build requires exactly one matching project on the member');
  const here = core.coordination.identity().name;
  const names = live.map(project => project.name);
  throw refused(found.length > 1
    ? `delegation.start.project: ${found.length} projects are named ${name} on ${here}; name one with --project`
    : `delegation.start.project: ${here} has no project named ${name || 'like the parent\'s'}; name one of its projects with --project: ${names.join(', ') || 'none'}`, { field: 'project', expected: names });
}

/** The workspace of a child; the original parent still owns its route and delivery. */
export function childProject(core: Core, parent: ThreadSummary, explicit?: string): Pick<ThreadSummary, 'projectId' | 'cwd' | 'branch'> {
  const bot = core.workforce.projects.botOf(parent.id);
  const entrusted = bot ? core.workforce.projects.projectsOf(bot) : [];
  const project = explicit === undefined
    ? entrusted.length === 1 ? core.projects.require(entrusted[0]!) : null
    : core.projects.find(explicit, 'delegation.spawn', 'project', { threadId: parent.id });
  if (project === null) return parent;
  if (!bot) {
    if (project.id !== parent.projectId) throw refused('delegation.spawn.project: ordinary conversations delegate only in their own project', { field: 'project', expected: 'the parent conversation project' });
    return parent;
  }
  if (!entrusted.includes(project.id)) throw refused(`delegation.spawn.project: ${explicit} is not entrusted to this mochi`, { field: 'project', expected: 'a live project entrusted to this mochi' });
  return { projectId: project.id, cwd: project.path, branch: null };
}
