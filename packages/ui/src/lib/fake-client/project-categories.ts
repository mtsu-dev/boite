/**
 * Project categories, as the core's `project-categories.ts`: named groups of
 * the sidebar's custom order. A project sits in one or none; deleting a
 * category leaves its projects with none. Names compare trimmed, without case.
 */
import { PROJECT_CATEGORY_NAME_MAX, RpcErrorCode, experimentStartRefusal, type AgentCategory, type ProjectCategory } from '@boite/contracts';
import { RpcFailure } from '../client';
import { refusal } from './shared';
import { announceProject } from './project-archive';
import { resolveProject } from './thread-move';
import type { FakeContext, FakeMethods } from './context';

export const categoryKey = (name: string): string => name.trim().toLocaleLowerCase();

function missing(message: string, data: Record<string, unknown>): RpcFailure {
  return new RpcFailure({ code: RpcErrorCode.NotFound, message, data });
}

export function projectCategoryMethods(ctx: FakeContext): Pick<FakeMethods,
  'projects.categories' | 'projects.addCategory' | 'projects.renameCategory' | 'projects.removeCategory' | 'projects.orderCategories' | 'projects.setCategory' | 'agent.projectCategories'> {
  // Read on each call: a peer connection shares its core's layout (`composerPeer`).
  const layout = { get categories() { return ctx.projectCategories.categories; }, set categories(value) { ctx.projectCategories.categories = value; }, get placed() { return ctx.projectCategories.placed; } };
  const list = (): ProjectCategory[] => layout.categories.map(each => ({ ...each }));
  const announce = (): void => ctx.emit('project.categories', { categories: list() });
  const guard = (method: string): void => {
    const notHere = experimentStartRefusal('project-categories', ctx.core.version);
    if (notHere !== null) throw refusal(`${method}: ${notHere}`, { field: 'experiment', expected: 'a build with project categories' });
  };
  const named = (method: string, name: unknown): string => {
    const trimmed = typeof name === 'string' ? name.trim() : '';
    if (!trimmed || trimmed.length > PROJECT_CATEGORY_NAME_MAX) {
      const expected = `a string of 1 to ${PROJECT_CATEGORY_NAME_MAX} characters after trimming`;
      throw refusal(`${method}.name must be ${expected}`, { field: 'name', expected });
    }
    return trimmed;
  };
  const require = (method: string, categoryId: unknown): ProjectCategory => {
    const found = typeof categoryId === 'string' ? layout.categories.find(each => each.id === categoryId) : undefined;
    if (found === undefined) throw missing(`${method}.categoryId names no category of this machine: ${String(categoryId)}`, { field: 'categoryId', categoryId, expected: 'an id projects.categories lists' });
    return found;
  };
  const add = (name: string): ProjectCategory => {
    const method = 'projects.addCategory';
    guard(method);
    const trimmed = named(method, name);
    const same = layout.categories.find(each => categoryKey(each.name) === categoryKey(trimmed));
    if (same !== undefined) return { ...same };
    const category = { id: `cat_${crypto.randomUUID().slice(0, 12)}`, name: trimmed };
    layout.categories.push(category);
    announce();
    return { ...category };
  };
  const rename = (categoryId: string, name: string): ProjectCategory => {
    const method = 'projects.renameCategory';
    guard(method);
    const trimmed = named(method, name);
    const category = require(method, categoryId);
    const taken = layout.categories.find(each => each.id !== category.id && categoryKey(each.name) === categoryKey(trimmed));
    if (taken !== undefined) throw refusal(`${method}.name is already the category ${JSON.stringify(taken.name)}`, { field: 'name', expected: 'a name no other category has' });
    if (category.name !== trimmed) { category.name = trimmed; announce(); }
    return { ...category };
  };
  const remove = (categoryId: string): { ok: true } => {
    const method = 'projects.removeCategory';
    guard(method);
    const category = require(method, categoryId);
    const freed = Object.entries(layout.placed).filter(([, placed]) => placed === category.id).map(([projectId]) => projectId);
    for (const projectId of freed) delete layout.placed[projectId];
    layout.categories = layout.categories.filter(each => each.id !== category.id);
    announce();
    for (const projectId of freed) if (ctx.projects.some(project => project.id === projectId)) announceProject(ctx, projectId);
    return { ok: true };
  };
  const order = (categoryIds: string[]): ProjectCategory[] => {
    const method = 'projects.orderCategories';
    guard(method);
    const ids = Array.isArray(categoryIds) ? categoryIds : [];
    const expected = 'every id projects.categories lists, once each';
    if (ids.length !== layout.categories.length || new Set(ids).size !== ids.length) throw refusal(`${method}.categoryIds must name ${expected}`, { field: 'categoryIds', expected });
    const ordered = ids.map(id => require(method, id));
    if (ordered.some((each, index) => each.id !== layout.categories[index]?.id)) { layout.categories = ordered; announce(); }
    return list();
  };
  const set = (projectId: string, categoryId: string | null) => {
    const method = 'projects.setCategory';
    guard(method);
    if (!ctx.projects.some(project => project.id === projectId)) throw ctx.notFound('project', projectId);
    if (categoryId !== null) require(method, categoryId);
    if (categoryId === null) delete layout.placed[projectId];
    else layout.placed[projectId] = categoryId;
    return announceProject(ctx, projectId);
  };
  return {
    'projects.categories': async () => list(),
    'projects.addCategory': async (params) => add(params.name),
    'projects.renameCategory': async (params) => rename(params.categoryId, params.name),
    'projects.removeCategory': async (params) => remove(params.categoryId),
    'projects.orderCategories': async (params) => order(params.categoryIds),
    'projects.setCategory': async (params) => set(params.projectId, params.categoryId ?? null),
    'agent.projectCategories': async ({ threadId, action }): Promise<AgentCategory[]> => {
      const method = 'agent.projectCategories';
      const caller = ctx.thread(threadId);
      if (action?.kind !== 'list') {
        if (caller.parentThreadId) throw refusal('a delegated agent or workflow step cannot change project categories; ask its parent', { threadId, field: 'threadId', expected: 'a top-level thread' });
        guard(method);
      }
      // A mochi's own thread (the core's `botOf`): a personal one places, and frees by deleting a category, any active project outside drafts; a built-in none.
      const agentId = caller.agentSessionId && !caller.archived && !caller.parentThreadId ? ctx.agents.ownerOf(threadId) : null;
      const bot = agentId === null ? null : ctx.agents.snapshot().profiles.find(profile => profile.id === agentId && profile.status !== 'archived') ?? null;
      const entrusted = (projectId: string, name: string): void => {
        const live = ctx.projects.some(project => project.id === projectId && !project.archived && project.kind !== 'drafts');
        if (bot !== null && (bot.builtin || !live)) {
          throw refusal(`${bot.name} may move only active projects outside drafts between categories; ${name} is not one of them`, { threadId, field: 'project', expected: 'an active project outside drafts' });
        }
      };
      const category = (name: unknown): ProjectCategory => {
        const found = typeof name === 'string' ? layout.categories.find(each => each.id === name) ?? layout.categories.find(each => categoryKey(each.name) === categoryKey(name)) : undefined;
        if (found === undefined) throw missing(`${method}: no category is named ${JSON.stringify(name)}; boite projects categories lists them`, { field: 'category', expected: 'a category name or id' });
        return found;
      };
      switch (action?.kind) {
        case 'list': break;
        case 'add': add(action.name); break;
        case 'rename': rename(category(action.category).id, action.name); break;
        case 'remove': {
          const id = category(action.category).id;
          for (const project of ctx.projects) if (layout.placed[project.id] === id) entrusted(project.id, project.name);
          remove(id);
          break;
        }
        case 'order': {
          const ids = [...new Set((Array.isArray(action.categories) ? action.categories : []).map(each => category(each).id))];
          order([...ids, ...layout.categories.map(each => each.id).filter(id => !ids.includes(id))]);
          break;
        }
        case 'set': {
          const project = resolveProject(ctx, threadId, action.project, method);
          entrusted(project.id, project.name);
          set(project.id, action.category === null ? null : category(action.category).id);
          break;
        }
        default: throw refusal(`${method}.action.kind must be list, add, rename, remove, order or set`, { field: 'action', expected: 'list, add, rename, remove, order or set' });
      }
      const listed = ctx.projects.filter(project => project.archived !== true);
      return layout.categories.map(each => ({ id: each.id, name: each.name, projects: listed.filter(project => layout.placed[project.id] === each.id).map(project => project.name) }));
    },
  };
}
