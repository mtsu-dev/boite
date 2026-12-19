import type { Project } from '@boite/contracts';
import { startPointerDrag, type DragGrip } from './pointer-drag';
import { projectView } from './project-view.svelte';
import type { Store } from './store.svelte';

/** The card a dragged project header becomes: its tile and name; a category's head, its name alone. */
export interface ProjectGhost extends DragGrip {
  name: string;
  project?: Project;
  store?: Store;
}

/**
 * The project being dragged and where it would land, each keyed as
 * `projectKey` gives it: `over` is the section the insertion line sits by,
 * before it or `after` it, and stays null where a drop would change nothing.
 * `category` is the category a project would join instead ('' for none),
 * with project categories (`project-categories.svelte.ts`); a dragged category
 * is keyed `category:` and its name's key, as `over` then is.
 */
export const projectDrag = $state<{
  current: string | null;
  over: string | null;
  after: boolean;
  category: string | null;
  ghost: ProjectGhost | null;
  x: number;
  y: number;
}>({ current: null, over: null, after: false, category: null, ghost: null, x: 0, y: 0 });

/** The key a dragged category and its section take in `projectDrag`. */
export const categoryDragKey = (key: string): string => `category:${key}`;

/** How long a finger holds a project header still before it lifts: shorter than the phone's own long press. */
export const PROJECT_HOLD = 350;

/** Whether putting `source` before or after `target` changes `order`. */
export function reorders(order: string[], source: string, target: string, after: boolean): boolean {
  const from = order.indexOf(source);
  const rest = order.filter((key) => key !== source);
  const at = rest.indexOf(target);
  return source !== target && from >= 0 && at >= 0 && at + Number(after) !== from;
}

/** The project section under a point, or the category section for a dragged category: its key, and its upper or lower half. */
function sectionAt(x: number, y: number, target: 'project' | 'category'): { key: string; after: boolean } | null {
  const under = document.elementFromPoint(x, y);
  const section = target === 'project'
    ? under?.closest<HTMLElement>('[data-testid="project"][data-project-key]')
    : under?.closest<HTMLElement>('[data-category-section][data-category-key]');
  const key = target === 'project' ? section?.dataset['projectKey'] : section && categoryDragKey(section.dataset['categoryKey'] ?? '');
  if (!section || !key) return null;
  const box = section.getBoundingClientRect();
  return { key, after: y > box.top + box.height / 2 };
}

/**
 * The category a dragged project would join at a point, '' for none: its head,
 * folded or open, or an open category's body away from its cards (an empty
 * category, the space under its last card). In the gap between two cards the
 * insertion line `over` names keeps its place when that card sits in the same
 * category; a card itself places the project by the line.
 */
function categoryAt(x: number, y: number, over: string | null): string | null {
  const under = document.elementFromPoint(x, y);
  const head = under?.closest<HTMLElement>('[data-category-head]');
  if (head) return head.dataset['categoryKey'] ?? null;
  if (!under || under.closest('[data-testid="project"]')) return null;
  const section = under.closest<HTMLElement>('[data-category-key]');
  if (!section) return null;
  const lined = over !== null && [...section.querySelectorAll<HTMLElement>('[data-testid="project"][data-project-key]')].some(card => card.dataset['projectKey'] === over);
  return lined ? null : section.dataset['categoryKey'] ?? null;
}

export interface ProjectDragOptions {
  key: string;
  look: Omit<ProjectGhost, keyof DragGrip>;
  /** The project keys in the order on screen. */
  order: () => string[];
  /** Puts the dragged project before or after `target`. */
  drop: (target: string, after: boolean) => void;
  /** Whether a drop before or after `target` changes anything; a change of `order` by default. */
  changes?: (target: string, after: boolean) => boolean;
  /** Categories take a dragged project on their head or their open body: it joins the one it is dropped on, '' for none. */
  place?: { current: string; drop: (category: string) => void };
  /** What the drag aims at: project cards, or category sections for a category's head. */
  target?: 'project' | 'category';
}

/**
 * Drags a project header to a new place in the list, from the header's
 * `pointerdown`, in the manual order only: the recent order places projects
 * itself. A mouse drags once it travels, a finger once it holds still; the
 * insertion line shows where the project lands, and Escape cancels.
 */
export function startProjectDrag(event: PointerEvent, options: ProjectDragOptions): void {
  if (projectView.order !== 'manual') return;
  const pressed = event.currentTarget instanceof Element ? event.currentTarget : null;
  const list = pressed?.closest('[data-project-list]') ?? null;
  startPointerDrag(event, {
    rootClass: 'project-dragging',
    hold: PROJECT_HOLD,
    lifted: pressed?.closest('[data-testid="project"], [data-category-section]') ?? pressed,
    begin: (grip) => {
      projectDrag.ghost = { ...options.look, ...grip };
      projectDrag.current = options.key;
    },
    aim: (x, y) => {
      projectDrag.x = x;
      projectDrag.y = y;
      const head = options.place ? categoryAt(x, y, projectDrag.over) : null;
      if (head !== null) {
        projectDrag.over = null;
        projectDrag.category = head === options.place!.current ? null : head;
        return;
      }
      projectDrag.category = null;
      const at = sectionAt(x, y, options.target ?? 'project');
      if (at) {
        const moves = options.changes ? options.changes(at.key, at.after) : reorders(options.order(), options.key, at.key, at.after);
        projectDrag.over = moves ? at.key : null;
        projectDrag.after = at.after;
        return;
      }
      // Between two sections the line stays where it was; out of the list it goes.
      const box = list?.getBoundingClientRect();
      if (box && box.width > 0 && (x < box.left || x > box.right || y < box.top || y > box.bottom)) projectDrag.over = null;
    },
    end: (drop) => {
      const target = drop ? projectDrag.over : null, after = projectDrag.after;
      const category = drop ? projectDrag.category : null;
      projectDrag.current = null;
      projectDrag.over = null;
      projectDrag.category = null;
      projectDrag.ghost = null;
      if (category !== null) options.place?.drop(category);
      else if (target) options.drop(target, after);
    },
  });
}
