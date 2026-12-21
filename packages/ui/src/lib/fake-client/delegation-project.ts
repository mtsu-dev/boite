import { RpcErrorCode, type Thread } from '@boite/contracts';
import { RpcFailure } from '../client';
import { pathKey } from './checks';
import type { FakeContext } from './context';

/**
 * The checkout a subagent runs in. A mochi's runs in the mochi's own folder unless it names an active project, any of
 * them but drafts; an ordinary thread's stays in its own project.
 */
export function delegationProject(ctx: FakeContext, parent: Thread, wanted?: string): Thread {
  if (wanted === undefined) return parent;
  const agent = ctx.agents.ownerOf(parent.id) !== null;
  if (typeof wanted !== 'string' || !wanted.trim()) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'project: expected a project id, name or path' });
  const query = wanted.trim();
  const byId = ctx.projects.find(entry => entry.id === query);
  const byPath = ctx.projects.find(entry => pathKey(entry.path) === pathKey(query));
  const byName = ctx.projects.filter(entry => entry.name.toLowerCase() === query.toLowerCase());
  if (!byId && !byPath && byName.length > 1) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `project: ${byName.length} projects are named ${query}; name one by its id or folder` });
  const project = byId ?? byPath ?? byName[0];
  if (!project || project.archived || project.kind === 'drafts' || (!agent && parent.projectId !== project.id)) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'project: expected an active project that is not drafts for a mochi, or this conversation\'s own project' });
  }
  return parent.projectId === null ? { ...parent, projectId: project.id, cwd: project.path, branch: null } : parent;
}
