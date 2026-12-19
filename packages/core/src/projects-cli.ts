/**
 * `boite projects`: list the projects and add a folder as one, from the owner's
 * terminal (`projects.add`, on the core `--core` names) or from an agent's thread
 * (`agent.addProject`, on this machine or with `--machine` another of the group).
 */
import { isAbsolute, resolve } from 'node:path';
import type { AgentCategory, AgentCategoryAction, Project, ProjectCategory, StorageCleanupItem, StorageCleanupReport } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import { requiredText, Usage, type Parsed } from './cli-args.ts';
import type { Caller } from './control-cli.ts';

type Printer = (lines: string[], value: unknown) => void;

export async function projectsCommand(client: CoreClient, caller: Caller, threadId: string, parsed: Parsed, cwd: string, print: Printer): Promise<void> {
  const rest = parsed.positional.slice(1);
  const named = parsed.name === undefined ? {} : { name: parsed.name };
  const here = (folder: string) => isAbsolute(folder) ? folder : resolve(cwd, folder);
  if (rest[0] === 'recoveries') {
    if (caller !== 'owner') throw new Usage('projects recoveries is owner only');
    if (rest.length !== 1) throw new Usage('projects recoveries takes no arguments');
    const entries = await client.call('worktrees.recoveries', {});
    print(entries.length === 0 ? ['No worktree recoveries.'] : entries.map(entry =>
      `${entry.recoveryPath} (from ${entry.path}, ${entry.commit ?? 'commit unknown'})`), entries);
    return;
  }
  if (rest[0] === 'cleanup') {
    if (caller !== 'owner') throw new Usage('projects cleanup is owner only');
    if (rest.length > 2 || (rest.length === 2 && rest[1] !== 'apply')) throw new Usage('projects cleanup takes only apply');
    const report = await client.call('storage.cleanup', { apply: rest[1] === 'apply' });
    print(cleanupLines(report), report);
    return;
  }
  if (rest[0] === 'categories' || rest[0] === 'category') {
    const action = categoryAction(rest);
    const categories = caller === 'owner' && threadId === ''
      ? await ownerCategories(client, action)
      : await client.call('agent.projectCategories', { threadId, action });
    print(categoryLines(categories), categories);
    return;
  }
  if (caller === 'owner' && threadId === '') {
    if (rest.length > 0 && rest[0] !== 'add') throw new Usage(`projects: unknown action ${rest[0]}`);
    if (rest[0] === 'add') {
      if (parsed.machine !== undefined) throw new Usage('projects add --machine is for an agent in a thread; from a terminal, reach that machine with --core');
      const folder = requiredText(rest, 1, 'projects add needs a folder');
      // With --core the folder is that machine's: sent as written, and that core checks it.
      const project = await client.call('projects.add', { path: parsed.core === undefined ? here(folder) : folder, ...named });
      print([`project: ${project.id}`, `name: ${project.name}`, `path: ${project.path}`, `git: ${project.repository ? 'yes' : 'no'}`], project);
      return;
    }
    const [projects, categories] = await Promise.all([client.call('projects.list', {}), client.call('projects.categories', {})]);
    const names = new Map(categories.map(category => [category.id, category.name]));
    print(projects.filter(p => p.archived !== true).map(p => `${p.id} ${JSON.stringify(p.name)} ${p.path}${p.repository ? '' : ' no-git'}${p.kind === 'drafts' ? ' drafts' : ''}${categoryWord(p.category === undefined ? undefined : names.get(p.category))}`), projects);
    return;
  }
  if (rest.length > 0) {
    if (rest[0] !== 'add') throw new Usage(`projects: unknown action ${rest[0]}`);
    const folder = rest.slice(1).join(' ').trim();
    if (folder.length === 0) throw new Usage('projects add needs a folder');
    // Another machine's folder is a path there: it is sent as written, and that machine checks it.
    const remote = parsed.machine;
    const project = await client.call('agent.addProject', {
      threadId, path: remote === undefined ? here(folder) : folder, ...named, ...(remote === undefined ? {} : { machine: remote }),
    });
    const there = project.machine;
    print([
      `project: ${project.id}`, `name: ${project.name}`, `path: ${project.path}`, `git: ${project.repository ? 'yes' : 'no'}`,
      ...(there === undefined ? [] : [`machine: ${there}`]),
      there === undefined
        ? (project.added
          ? (project.entrusted === true ? 'Added and entrusted to you. boite thread new accepts it by name, id or folder.' : 'Added. boite thread new and boite thread move accept it by name, id or folder.')
          // A bot gains no project by naming its folder: the owner entrusts one that already exists.
          : (project.entrusted === false ? `Already a project; nothing changed, and it is not entrusted to you. Ask with boite settings mochi request projects +${JSON.stringify(project.name)} --why <reason>` : 'Already a project; nothing changed.'))
        : (project.added ? `Added on ${there}. boite thread new --machine ${there} accepts it by name, id or folder.` : `Already a project on ${there}; nothing changed.`),
    ], project);
    return;
  }
  const projects = await client.call('agent.projects', { threadId });
  print(projects.map(p => `${p.id} ${JSON.stringify(p.name)} ${p.path}${p.current ? ' (this thread)' : ''}${p.repository ? '' : ' no-git'}${p.drafts ? ' drafts' : ''}${categoryWord(p.category)}`), projects);
}

const categoryWord = (name: string | undefined): string => name === undefined ? '' : ` category ${JSON.stringify(name)}`;

const CATEGORY_USAGE = 'projects category add <name> | rename <category> <name> | remove <category> | order <category>... | set <project> <category> | clear <project>';

/** `projects categories`, or `projects category <action> ...`, as the action `agent.projectCategories` takes. */
export function categoryAction(rest: string[]): AgentCategoryAction {
  if (rest[0] === 'categories') {
    if (rest.length > 1) throw new Usage('projects categories takes no arguments; ' + CATEGORY_USAGE);
    return { kind: 'list' };
  }
  const [, verb, ...words] = rest;
  const one = (at: number, what: string): string => {
    const value = words[at]?.trim();
    if (!value) throw new Usage(`projects category ${verb} needs ${what}`);
    return value;
  };
  switch (verb) {
    case undefined: return { kind: 'list' };
    case 'add': return { kind: 'add', name: words.join(' ').trim() || one(0, 'a name') };
    case 'rename': return { kind: 'rename', category: one(0, 'the category and its new name'), name: words.slice(1).join(' ').trim() || one(1, 'a new name') };
    case 'remove': return { kind: 'remove', category: words.join(' ').trim() || one(0, 'a category') };
    case 'order': { one(0, 'the categories in their new order'); return { kind: 'order', categories: words }; }
    case 'set': return { kind: 'set', project: one(0, 'a project and a category'), category: words.slice(1).join(' ').trim() || one(1, 'a category') };
    case 'clear': return { kind: 'set', project: words.join(' ').trim() || one(0, 'a project'), category: null };
    default: throw new Usage(`projects category: unknown action ${verb}; ${CATEGORY_USAGE}`);
  }
}

export function categoryLines(categories: AgentCategory[]): string[] {
  if (categories.length === 0) return ['No categories. boite projects category add <name> makes one.'];
  return categories.map(category => `${category.id} ${JSON.stringify(category.name)}: ${category.projects.length === 0 ? 'no project' : category.projects.map(name => JSON.stringify(name)).join(', ')}`);
}

/** The owner's terminal: the same actions through the owner's own methods, names read as the agent's door reads them. */
async function ownerCategories(client: CoreClient, action: AgentCategoryAction): Promise<AgentCategory[]> {
  const fold = (text: string) => text.trim().toLocaleLowerCase();
  const categories = await client.call('projects.categories', {});
  const category = (named: string): ProjectCategory => {
    const found = categories.find(each => each.id === named) ?? categories.find(each => fold(each.name) === fold(named));
    if (found === undefined) throw new Usage(`no category is named ${JSON.stringify(named)}; boite projects categories lists them`);
    return found;
  };
  const listed = async (): Promise<Project[]> => (await client.call('projects.list', {})).filter(project => project.archived !== true);
  switch (action.kind) {
    case 'list': break;
    case 'add': await client.call('projects.addCategory', { name: action.name }); break;
    case 'rename': await client.call('projects.renameCategory', { categoryId: category(action.category).id, name: action.name }); break;
    case 'remove': await client.call('projects.removeCategory', { categoryId: category(action.category).id }); break;
    case 'order': {
      const ids = [...new Set(action.categories.map(each => category(each).id))];
      await client.call('projects.orderCategories', { categoryIds: [...ids, ...categories.map(each => each.id).filter(id => !ids.includes(id))] });
      break;
    }
    case 'set': {
      const projects = await listed();
      const byId = projects.find(each => each.id === action.project);
      const found = byId === undefined ? projects.filter(each => fold(each.name) === fold(action.project)) : [byId];
      if (found.length !== 1) throw new Usage(found.length === 0 ? `no project ${action.project} in Boite` : `${found.length} projects are named ${action.project}; name one by its id`);
      await client.call('projects.setCategory', { projectId: found[0]!.id, categoryId: action.category === null ? null : category(action.category).id });
      break;
    }
  }
  const [after, projects] = await Promise.all([client.call('projects.categories', {}), listed()]);
  return after.map(each => ({ id: each.id, name: each.name, projects: projects.filter(project => project.category === each.id).map(project => project.name) }));
}

function cleanupLines(report: StorageCleanupReport): string[] {
  const lines = report.items.map(item => {
    const branch = item.branch === null ? '' : ` (${item.branch})`;
    const state = item.error !== undefined ? ` failed: ${item.error}` : report.applied && item.action !== 'keep' && item.done !== true ? ' not done' : '';
    return `${item.action} ${item.kind} ${item.path}${branch}: ${item.reason}${state}`;
  });
  const count = (action: StorageCleanupItem['action']) => report.items.filter(item => item.action === action).length;
  const verb = report.applied ? 'done' : 'planned';
  lines.push(`${count('remove')} to remove, ${count('retire')} to retire (branch kept), ${count('keep')} kept; ${verb}.`);
  if (!report.applied && count('remove') + count('retire') > 0) lines.push('Run boite projects cleanup apply to do it.');
  return lines;
}
