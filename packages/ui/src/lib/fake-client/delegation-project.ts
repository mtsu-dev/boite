import { RpcErrorCode, type Thread } from '@boite/contracts';
import { RpcFailure } from '../client';
import { pathKey } from './checks';
import type { FakeContext } from './context';

/**
 * The checkout a subagent runs in, by the core's rule (`delegation/projects.ts`). A personal mochi's runs in the mochi's
 * own folder unless it names an active project, any of them but drafts; an ordinary thread's stays in its own project.
 */
export function delegationProject(ctx: FakeContext, parent: Thread, wanted?: string): Thread {
  if (wanted === undefined) return parent;
  const owner = ctx.agents.ownerOf(parent.id);
  const agent = owner === null ? null : ctx.agents.profileOf(owner);
  if (typeof wanted !== 'string' || !wanted.trim()) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'project: expected a project id, name or path' });
  const query = wanted.trim();
  const byId = ctx.projects.find(entry => entry.id === query);
  const byPath = ctx.projects.find(entry => pathKey(entry.path) === pathKey(query));
  const byName = ctx.projects.filter(entry => entry.name.toLowerCase() === query.toLowerCase());
  if (!byId && !byPath && byName.length > 1) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `project: ${byName.length} projects are named ${query}; name one by its id or folder` });
  const project = byId ?? byPath ?? byName[0];
  if (!project) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `no project ${query} in Boite` });
  if (agent === null) {
    if (project.id !== parent.projectId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'delegation.spawn.project: ordinary conversations delegate only in their own project' });
    return parent;
  }
  if (agent.builtin !== undefined || project.archived || project.kind === 'drafts') {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `delegation.spawn.project: ${query} is unavailable to this mochi` });
  }
  return { ...parent, projectId: project.id, cwd: project.path, branch: null };
}
