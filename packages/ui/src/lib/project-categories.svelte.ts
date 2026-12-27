/**
 * Project categories (the `project-categories` experiment): in the custom
 * order, named folds the user makes replace the automatic Working, Inactive and
 * No conversations sections. Each machine's core keeps its own categories and
 * which of its projects sit in each (`projects.categories`), so every device
 * and every agent reads them; a list of several machines shows one category per
 * name, trimmed and without case, in the order the first machine to have it
 * gives. The order of the projects stays this device's (`project-view.svelte.ts`),
 * and so does whether a category is folded, as a project's fold is.
 */
import { ArrowDown, ArrowUp, PencilLine, Trash2 } from '@lucide/svelte';
import type { ProjectCategory } from '@boite/contracts';
import { confirm } from './confirm.svelte';
import { contextMenu } from './context-menu.svelte';
import type { CategoryChoice } from './project-menu';
import { experimentOn } from './experiments.svelte';
import { storeNeeds } from './activity-feed';
import { workingIn } from './work-counts';
import { fill, strings } from './strings';
import { projectKey, projectView, type ProjectEntry } from './project-view.svelte';
import type { Store } from './store.svelte';

/** Names compare trimmed and without case, as the core's: "Focus" and "focus " are one category. */
export const categoryKey = (name: string): string => name.trim().toLocaleLowerCase();

/** Whether the list draws categories: the experiment, in the custom order only. The recent order keeps its sections. */
export function categoriesShown(): boolean {
  return experimentOn('project-categories') && projectView.order === 'manual';
}

/** One category as the list draws it, its projects in the custom order. */
export interface CategoryGroup {
  key: string;
  name: string;
  entries: ProjectEntry[];
}

export interface Categorized {
  /** The projects in no category, drawn under the categories. */
  loose: ProjectEntry[];
  categories: CategoryGroup[];
}

/** The category a project sits in on its own machine. */
export function categoryOf(entry: ProjectEntry): ProjectCategory | undefined {
  const id = entry.project.category;
  return id === undefined ? undefined : entry.machine.store.projectCategories.find(category => category.id === id);
}

/** Not answering now: a machine switched off stays `connecting` for as long as its client tries again. */
const offline = (store: Store): boolean => store.connectionShown !== 'ready';

/**
 * Splits the sorted projects by category, keeping their order; `stores` are the machines listed, in their order. One
 * offline still has its categories, as last seen, but takes no new order: those that answer give theirs first.
 */
export function categorize(entries: readonly ProjectEntry[], stores: readonly Store[]): Categorized {
  const groups = new Map<string, CategoryGroup>();
  for (const store of [...stores.filter(each => !offline(each)), ...stores.filter(offline)]) {
    for (const category of store.projectCategories) {
      const key = categoryKey(category.name);
      if (!groups.has(key)) groups.set(key, { key, name: category.name, entries: [] });
    }
  }
  const loose: ProjectEntry[] = [];
  for (const entry of entries) {
    const category = categoryOf(entry);
    const group = category && groups.get(categoryKey(category.name));
    if (group) group.entries.push(entry);
    else loose.push(entry);
  }
  return { loose, categories: [...groups.values()] };
}

/** The projects in drawn order: each category's, then the loose ones. */
export function categorizedOrder(grouped: Categorized): ProjectEntry[] {
  return [...grouped.categories.flatMap(group => group.entries), ...grouped.loose];
}

/**
 * The projects in no category as a fold of their own, under the categories,
 * keyed '' (no category name trims to it); null while there is no category to
 * set them apart from, or none of them.
 */
export function looseGroup(grouped: Categorized): CategoryGroup | null {
  return grouped.categories.length > 0 && grouped.loose.length > 0 ? { key: '', name: strings.sidebar.noCategory, entries: grouped.loose } : null;
}

/** What a folded category's head counts over its projects' threads: those that need the user (`failed` of them failures), as a project card's count, and those at work. */
export interface CategoryCounts { waiting: number; failed: number; working: number }

export function categoryCounts(group: CategoryGroup): CategoryCounts | null {
  const counts: CategoryCounts = { waiting: 0, failed: 0, working: 0 };
  for (const { machine, project } of group.entries) {
    const store = machine.store;
    const needs = storeNeeds(store, store.glances.awakeIn(project.id));
    counts.waiting += needs.count;
    counts.failed += needs.failed;
    counts.working += workingIn(store, project.id).length;
  }
  return counts.waiting + counts.working > 0 ? counts : null;
}

const FOLDS = 'boite.categoryFolds.v1';

/** Which categories this device keeps folded, by `categoryKey`. */
class CategoryFolds {
  folded = $state<string[]>([]);

  constructor() {
    try {
      const saved = JSON.parse(localStorage.getItem(FOLDS) ?? '[]');
      if (Array.isArray(saved)) this.folded = saved.filter((key: unknown) => typeof key === 'string');
    } catch { /* folds remain available for this session */ }
  }

  open(key: string): boolean { return !this.folded.includes(key); }

  toggle(key: string): void {
    this.folded = this.folded.includes(key) ? this.folded.filter(each => each !== key) : [...this.folded, key];
    try { localStorage.setItem(FOLDS, JSON.stringify(this.folded)); } catch { /* folds remain available for this session */ }
  }
}

export const categoryFolds = new CategoryFolds();

/** The category of `store` named like `key`, if that machine has one. */
function onStore(store: Store, key: string): ProjectCategory | undefined {
  return store.projectCategories.find(category => categoryKey(category.name) === key);
}

/** Puts a project in the category named `name` on its own machine, making it there first; null takes it out of any. */
export async function placeProject(entry: ProjectEntry, name: string | null): Promise<void> {
  const store = entry.machine.store;
  if (name === null) {
    if (entry.project.category !== undefined) await store.setProjectCategory(entry.project.id, null);
    return;
  }
  const category = onStore(store, categoryKey(name)) ?? await store.addProjectCategory(name);
  if (category && category.id !== entry.project.category) await store.setProjectCategory(entry.project.id, category.id);
}

/** Asks for a name and puts the project in a new category of that name, or the one already named so. */
export async function newCategoryFor(entry: ProjectEntry): Promise<void> {
  const name = await confirm.prompt({
    title: strings.sidebar.newCategory,
    inputLabel: strings.sidebar.categoryName,
    initialText: '',
    confirmLabel: strings.sidebar.createCategory,
    cancelLabel: strings.common.cancel
  });
  if (name !== null && name.trim()) await placeProject(entry, name.trim());
}

/** Each listed machine's category of this name, by id. */
function held(group: CategoryGroup, stores: readonly Store[]): { store: Store; id: string }[] {
  return stores.flatMap(store => {
    const category = onStore(store, group.key);
    return category ? [{ store, id: category.id }] : [];
  });
}

/** Renames a category on every listed machine that has it. */
export async function renameCategory(group: CategoryGroup, stores: readonly Store[]): Promise<void> {
  // The categories named so when the dialog opens: another device may rename or remake one while it stays open.
  const targets = held(group, stores);
  const name = await confirm.prompt({
    title: strings.sidebar.renameCategory,
    inputLabel: strings.sidebar.categoryName,
    initialText: group.name,
    confirmLabel: strings.common.save,
    cancelLabel: strings.common.cancel
  });
  if (name === null || !name.trim() || name.trim() === group.name) return;
  await Promise.all(targets.map(({ store, id }) => store.renameProjectCategory(id, name.trim())));
  // The fold follows the new name.
  const next = categoryKey(name);
  if (!categoryFolds.open(group.key) && categoryFolds.open(next)) { categoryFolds.toggle(group.key); categoryFolds.toggle(next); }
}

/** Asks, then deletes a category on every listed machine that has it; its projects stay, in none. */
export async function deleteCategory(group: CategoryGroup, stores: readonly Store[]): Promise<void> {
  const targets = held(group, stores);
  const sure = await confirm.ask({
    title: fill(strings.sidebar.deleteCategoryTitle, { category: group.name }),
    body: strings.sidebar.deleteCategoryBody,
    confirmLabel: strings.sidebar.deleteCategory,
    cancelLabel: strings.common.cancel,
    danger: true
  });
  if (!sure) return;
  await Promise.all(targets.map(({ store, id }) => store.removeProjectCategory(id)));
}

/** Gives every listed machine that answers its categories in the order `keys` says; one it lacks keeps its place after them. */
export async function orderCategories(keys: readonly string[], stores: readonly Store[]): Promise<void> {
  await Promise.all(stores.filter(store => !offline(store)).map(store => {
    const rank = (category: ProjectCategory): number => {
      const at = keys.indexOf(categoryKey(category.name));
      return at < 0 ? keys.length : at;
    };
    const ordered = store.projectCategories.map((category, index) => ({ category, index }))
      .sort((a, b) => rank(a.category) - rank(b.category) || a.index - b.index)
      .map(({ category }) => category.id);
    const same = ordered.every((id, index) => id === store.projectCategories[index]?.id);
    return same ? undefined : store.orderProjectCategories(ordered);
  }));
}

/** Moves the category `key` before or after `target`. */
export function moveCategory(groups: readonly CategoryGroup[], key: string, target: string, after: boolean, stores: readonly Store[]): Promise<void> {
  const keys = groups.map(group => group.key).filter(each => each !== key);
  const at = keys.indexOf(target);
  if (at < 0 || key === target) return Promise.resolve();
  keys.splice(at + Number(after), 0, key);
  return orderCategories(keys, stores);
}

/** Moves the category one place up or down, from its menu. */
export function stepCategory(groups: readonly CategoryGroup[], key: string, direction: -1 | 1, stores: readonly Store[]): Promise<void> {
  const index = groups.findIndex(group => group.key === key);
  const target = groups[index + direction];
  return target ? moveCategory(groups, key, target.key, direction === 1, stores) : Promise.resolve();
}

/** The category key each drawn project sits in, '' for none: a drop that changes it places the project. */
export function categoryKeys(grouped: Categorized): Map<string, string> {
  return new Map([
    ...grouped.loose.map(entry => [projectKey(entry), ''] as const),
    ...grouped.categories.flatMap(group => group.entries.map(entry => [projectKey(entry), group.key] as const)),
  ]);
}

/** A project menu's Category level: every category listed, the project's own checked. */
export function categoryChoice(entry: ProjectEntry, grouped: Categorized): CategoryChoice {
  const key = projectKey(entry);
  return {
    names: grouped.categories.map(group => group.name),
    current: grouped.categories.find(group => group.entries.some(each => projectKey(each) === key))?.name ?? null,
    place: name => void placeProject(entry, name),
    create: () => void newCategoryFor(entry)
  };
}

/** A category's menu, from its head's button or a right click, on desktop and phone: rename, move, delete. */
export function categoryMenu(event: MouseEvent, group: CategoryGroup, all: readonly CategoryGroup[], stores: readonly Store[]): void {
  const index = all.findIndex(each => each.key === group.key);
  contextMenu.open(event, [
    { id: 'rename', label: strings.sidebar.renameCategory, glyph: PencilLine },
    { id: 'up', label: strings.sidebar.moveCategoryUp, glyph: ArrowUp, disabled: index <= 0 },
    { id: 'down', label: strings.sidebar.moveCategoryDown, glyph: ArrowDown, disabled: index < 0 || index === all.length - 1 },
    { id: 'delete', label: strings.sidebar.deleteCategory, glyph: Trash2, danger: true }
  ], async action => {
    if (action === 'rename') await renameCategory(group, stores);
    if (action === 'up' || action === 'down') await stepCategory(all, group.key, action === 'up' ? -1 : 1, stores);
    if (action === 'delete') await deleteCategory(group, stores);
  });
}
