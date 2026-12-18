/**
 * Project categories: named groups of the sidebar's custom order, kept by the
 * core so every device and every agent of the owner reads the same ones. A
 * category holds projects and nothing else; a project sits in one or none.
 * The whole layout is one journal setting, so a change is one write.
 */
import { PROJECT_CATEGORY_NAME_MAX, experimentStartRefusal, type AgentCategory, type AgentCategoryAction, type Project, type ProjectCategory, type ProjectId, type ThreadId } from '@boite/contracts';
import type { Core } from './core.ts';
import { newId } from './ids.ts';
import { notFound, refused } from './errors.ts';

const KEY = 'project-categories';

interface Layout {
  categories: ProjectCategory[];
  /** Project id to category id. */
  placed: Record<ProjectId, string>;
}

/** Names compare trimmed and without case: "Focus" and "focus " are one category. */
export function categoryKey(name: string): string {
  return name.trim().toLocaleLowerCase();
}

export class ProjectCategories {
  readonly #core: Core;

  constructor(core: Core) {
    this.#core = core;
  }

  #layout(): Layout {
    const stored = this.#core.journal.getSetting(KEY) as Partial<Layout> | undefined | null;
    const categories = Array.isArray(stored?.categories)
      ? stored.categories.filter((each): each is ProjectCategory => typeof each?.id === 'string' && typeof each.name === 'string')
      : [];
    const known = new Set(categories.map(each => each.id));
    const placed: Record<ProjectId, string> = {};
    for (const [projectId, categoryId] of Object.entries(stored?.placed ?? {})) if (typeof categoryId === 'string' && known.has(categoryId)) placed[projectId] = categoryId;
    return { categories, placed };
  }

  /** The categories in the owner's order. */
  list(): ProjectCategory[] {
    return this.#layout().categories.map(each => ({ ...each }));
  }

  /** The category id of a project, or undefined. */
  of(projectId: ProjectId): string | undefined {
    return this.#layout().placed[projectId];
  }

  #write(type: string, payload: Record<string, unknown>, layout: Layout): void {
    this.#core.journal.append({ type, threadId: null, version: 1, payload }, () => this.#core.journal.setSetting(KEY, layout));
  }

  #announce(layout: Layout): void {
    this.#core.bus.emit('project.categories', { categories: layout.categories.map(each => ({ ...each })) });
  }

  #guard(method: string): void {
    const notHere = experimentStartRefusal('project-categories', this.#core.version);
    if (notHere !== null) throw refused(`${method}: ${notHere}`, { field: 'experiment', expected: 'a build with project categories' });
  }

  #name(method: string, name: unknown): string {
    const trimmed = typeof name === 'string' ? name.trim() : '';
    if (!trimmed || trimmed.length > PROJECT_CATEGORY_NAME_MAX) {
      const expected = `a string of 1 to ${PROJECT_CATEGORY_NAME_MAX} characters after trimming`;
      throw refused(`${method}.name must be ${expected}`, { field: 'name', expected });
    }
    return trimmed;
  }

  #require(method: string, layout: Layout, categoryId: unknown): ProjectCategory {
    const found = typeof categoryId === 'string' ? layout.categories.find(each => each.id === categoryId) : undefined;
    if (found === undefined) throw notFound(`${method}.categoryId names no category of this machine: ${String(categoryId)}`, { field: 'categoryId', categoryId, expected: 'an id projects.categories lists' });
    return found;
  }

  /** Makes a category at the end, or answers the one with that name already. */
  add(name: string): ProjectCategory {
    const method = 'projects.addCategory';
    this.#guard(method);
    const trimmed = this.#name(method, name);
    const layout = this.#layout();
    const same = layout.categories.find(each => categoryKey(each.name) === categoryKey(trimmed));
    if (same !== undefined) return { ...same };
    const category = { id: newId('cat_'), name: trimmed };
    const next = { ...layout, categories: [...layout.categories, category] };
    this.#write('project.categoryAdded', { category }, next);
    this.#announce(next);
    return { ...category };
  }

  rename(categoryId: string, name: string): ProjectCategory {
    const method = 'projects.renameCategory';
    this.#guard(method);
    const trimmed = this.#name(method, name);
    const layout = this.#layout();
    const category = this.#require(method, layout, categoryId);
    const taken = layout.categories.find(each => each.id !== category.id && categoryKey(each.name) === categoryKey(trimmed));
    if (taken !== undefined) throw refused(`${method}.name is already the category ${JSON.stringify(taken.name)}`, { field: 'name', expected: 'a name no other category has' });
    if (category.name === trimmed) return { ...category };
    const renamed = { id: category.id, name: trimmed };
    const next = { ...layout, categories: layout.categories.map(each => each.id === category.id ? renamed : each) };
    this.#write('project.categoryRenamed', { categoryId, name: trimmed }, next);
    this.#announce(next);
    return renamed;
  }

  /** Deletes a category; its projects stay, with none. */
  remove(categoryId: string): { ok: true } {
    const method = 'projects.removeCategory';
    this.#guard(method);
    const layout = this.#layout();
    const category = this.#require(method, layout, categoryId);
    const freed = Object.entries(layout.placed).filter(([, placed]) => placed === category.id).map(([projectId]) => projectId);
    const placed = Object.fromEntries(Object.entries(layout.placed).filter(([, each]) => each !== category.id));
    const next = { categories: layout.categories.filter(each => each.id !== category.id), placed };
    this.#write('project.categoryRemoved', { categoryId }, next);
    this.#announce(next);
    for (const projectId of freed) if (this.#core.journal.getProject(projectId) !== null) this.#core.projects.announce(projectId);
    return { ok: true };
  }

  order(categoryIds: string[]): ProjectCategory[] {
    const method = 'projects.orderCategories';
    this.#guard(method);
    const layout = this.#layout();
    const ids = Array.isArray(categoryIds) ? categoryIds : [];
    const expected = 'every id projects.categories lists, once each';
    if (ids.length !== layout.categories.length || new Set(ids).size !== ids.length) throw refused(`${method}.categoryIds must name ${expected}`, { field: 'categoryIds', expected });
    const ordered = ids.map(id => this.#require(method, layout, id));
    if (ordered.every((each, index) => each.id === layout.categories[index]?.id)) return this.list();
    const next = { ...layout, categories: ordered };
    this.#write('project.categoriesOrdered', { categoryIds: ids }, next);
    this.#announce(next);
    return this.list();
  }

  /** Puts a project in a category, or out of any with null. */
  set(projectId: ProjectId, categoryId: string | null): Project {
    const method = 'projects.setCategory';
    this.#guard(method);
    this.#core.projects.require(projectId);
    const layout = this.#layout();
    if (categoryId !== null) this.#require(method, layout, categoryId);
    if ((layout.placed[projectId] ?? null) === categoryId) return this.#core.projects.announce(projectId);
    const placed = { ...layout.placed };
    if (categoryId === null) delete placed[projectId];
    else placed[projectId] = categoryId;
    this.#write('project.categorySet', { projectId, categoryId }, { ...layout, placed });
    return this.#core.projects.announce(projectId);
  }

  /**
   * An agent's `boite projects category`: the same changes, naming categories
   * and projects by id or name. A mochi puts only its entrusted projects.
   */
  agent(threadId: ThreadId, action: AgentCategoryAction): AgentCategory[] {
    const method = 'agent.projectCategories';
    const caller = this.#core.threads.require(threadId);
    if (action?.kind !== 'list') {
      if (caller.parentThreadId || this.#core.delegation.remote.parentOf(caller.id)) {
        throw refused('a delegated agent or workflow step cannot change project categories; ask its parent', { threadId, field: 'threadId', expected: 'a top-level thread' });
      }
      this.#guard(method);
    }
    // A mochi's own thread: it places, and frees by deleting a category, only the projects entrusted to it.
    const bot = caller.agentSessionId || caller.projectId === null ? this.#core.workforce.projects.botOf(threadId) : null;
    const entrusted = (projectId: ProjectId, name: string): void => {
      if (bot !== null && !(bot.projectIds ?? []).includes(projectId)) {
        throw refused(`${bot.name} may move only the projects entrusted to it between categories; ${name} is not one of them`, { threadId, field: 'project', expected: 'a project entrusted to this mochi' });
      }
    };
    const category = (named: unknown): ProjectCategory => {
      const all = this.list();
      const found = typeof named === 'string' ? all.find(each => each.id === named) ?? all.find(each => categoryKey(each.name) === categoryKey(named)) : undefined;
      if (found === undefined) throw notFound(`${method}: no category is named ${JSON.stringify(named)}; boite projects categories lists them`, { field: 'category', expected: 'a category name or id' });
      return found;
    };
    switch (action?.kind) {
      case 'list': break;
      case 'add': this.add(action.name); break;
      case 'rename': this.rename(category(action.category).id, action.name); break;
      case 'remove': {
        const id = category(action.category).id;
        const placed = this.#layout().placed;
        for (const project of this.#core.projects.list()) if (placed[project.id] === id) entrusted(project.id, project.name);
        this.remove(id);
        break;
      }
      case 'order': {
        const named = (Array.isArray(action.categories) ? action.categories : []).map(each => category(each).id);
        const ids = [...new Set(named)];
        this.order([...ids, ...this.list().map(each => each.id).filter(id => !ids.includes(id))]);
        break;
      }
      case 'set': {
        const project = this.#core.projects.find(action.project, method, 'project');
        entrusted(project.id, project.name);
        this.set(project.id, action.category === null ? null : category(action.category).id);
        break;
      }
      default: throw refused(`${method}.action.kind must be list, add, rename, remove, order or set`, { field: 'action', expected: 'list, add, rename, remove, order or set' });
    }
    const layout = this.#layout();
    const projects = this.#core.projects.list().filter(project => project.archived !== true);
    return layout.categories.map(each => ({
      id: each.id, name: each.name,
      projects: projects.filter(project => layout.placed[project.id] === each.id).map(project => project.name),
    }));
  }
}

export function registerCategoryMethods(core: Core): void {
  const categories = core.projects.categories;
  core.router.register('projects.categories', () => categories.list());
  core.router.register('projects.addCategory', params => categories.add(params.name));
  core.router.register('projects.renameCategory', params => categories.rename(params.categoryId, params.name));
  core.router.register('projects.removeCategory', params => categories.remove(params.categoryId));
  core.router.register('projects.orderCategories', params => categories.order(params.categoryIds));
  core.router.register('projects.setCategory', params => categories.set(params.projectId, params.categoryId ?? null));
  // The access check already held the call to the token's own thread.
  core.router.register('agent.projectCategories', params => categories.agent(params.threadId, params.action));
}
