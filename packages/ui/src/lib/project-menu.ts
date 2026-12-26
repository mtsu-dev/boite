import { AppWindow, Archive, ArrowDown, ArrowUp, Copy, FolderMinus, FolderPlus, Folders, GitBranch, History, Import, KeyRound, PencilLine, Plus, RefreshCw, Settings, Siren, Trash2 } from '@lucide/svelte';
import type { Project } from '@boite/contracts';
import type { Store } from './store.svelte';
import { workspace } from './workspace.svelte';
import { openArchived } from './archived-view.svelte';
import { actionNotice } from './action-notice.svelte';
import { confirm } from './confirm.svelte';
import { contextMenu } from './context-menu.svelte';
import { experimentOn } from './experiments.svelte';
import { separator, type MenuItem } from './menu';
import { fill, strings } from './strings';
import { projectName, shortProjectName } from './format';
import { undo } from './undo.svelte';

/** Asks before a project leaves Boite, then removes it. Its folder, when there is one left, stays. */
async function confirmRemoveProject(owner: Store, project: Project): Promise<void> {
  // Only a connected machine's list can tell that a project holds no conversation at all, live, put off or archived.
  const empty = owner.connection === 'ready' && owner.glancesOf(project.id).length === 0
    && owner.glancesOf(project.id, true).length === 0 && (project.archivedThreads ?? 0) === 0;
  const sure = await confirm.ask({
    title: fill(strings.sidebar.removeProjectTitle, { project: projectName(project) }),
    body: empty ? strings.sidebar.removeEmptyProjectBody : strings.sidebar.removeProjectBody,
    confirmLabel: strings.sidebar.remove,
    cancelLabel: strings.common.cancel,
    danger: true
  });
  if (sure) await owner.removeProject(project.id);
}

/** Puts a project out of the list and offers to bring it back. An archived or unknown project is left alone. */
export async function archiveProjectWithUndo(owner: Store, project: Project): Promise<void> {
  if (!owner.projects.some(p => p.id === project.id && !p.archived) || !(await owner.archiveProject(project.id, true))) return;
  undo.offer(fill(strings.sidebar.projectArchivedToast, { project: shortProjectName(project) }), async () => {
    await owner.archiveProject(project.id, false);
  });
}


/**
 * Restore an archived project to start a thread in it, saying so with an undo: a phone shows no tooltip to warn
 * that the row restores it first. False when it stays archived.
 */
export async function restoreProjectWithUndo(owner: Store, project: Project): Promise<boolean> {
  if (!(await owner.archiveProject(project.id, false))) return false;
  undo.offer(fill(strings.sidebar.projectRestoredToast, { project: shortProjectName(project) }), async () => {
    await owner.archiveProject(project.id, true);
  });
  return true;
}

/** The menu's Rename, and F2 on a project card: its name in a dialog, saved on its own machine. Drafts keeps its name. */
export async function renameProject(owner: Store, project: Project): Promise<void> {
  const client = owner.client;
  const clientGeneration = owner.clientGeneration;
  const current = owner.projects.find(p => p.id === project.id);
  if (!current || current.kind === 'drafts') return;
  const name = await confirm.prompt({
    title: strings.sidebar.renameProject,
    inputLabel: strings.sidebar.projectName,
    initialText: current.name,
    confirmLabel: strings.common.save,
    cancelLabel: strings.common.cancel
  });
  if (name !== null && owner.client === client && owner.clientGeneration === clientGeneration) await owner.renameProject(project.id, name);
}

/** The project menu's Category level (`project-categories.svelte.ts`): the categories listed, and which holds the project. */
export interface CategoryChoice {
  names: string[];
  current: string | null;
  place: (name: string | null) => void;
  create: () => void;
}

export function projectMenu(event: MouseEvent, owner: Store, project: Project, reorder?: {
  up: boolean;
  down: boolean;
  move: (direction: -1 | 1) => void;
}, opened?: () => void, archivedInCard = false, categories?: CategoryChoice) {
  const client = owner.client;
  const clientGeneration = owner.clientGeneration;
  const categoryItems: MenuItem[] = categories ? [
    { id: 'category-back', label: strings.sidebar.projectCategory, title: strings.sidebar.backToProjectMenu, back: true },
    { id: 'category-none', label: strings.sidebar.noCategory, checked: categories.current === null },
    ...categories.names.map((name, index) => ({ id: `category-${index}`, label: name, checked: categories.current === name })),
    separator('category-sep'),
    { id: 'category-new', label: strings.sidebar.newCategory, glyph: FolderPlus }
  ] : [];
  const management: MenuItem[] = [
    // The way back names the level it stands on and draws its own rule (`BackRow.svelte`), as every second level does.
    { id: 'back', label: strings.sidebar.manageProject, title: strings.sidebar.backToProjectMenu, back: true },
    ...(reorder ? [
      { id: 'move-up', label: strings.sidebar.moveProjectUp, glyph: ArrowUp, disabled: !reorder.up },
      { id: 'move-down', label: strings.sidebar.moveProjectDown, glyph: ArrowDown, disabled: !reorder.down },
      separator('order-sep')
    ] : []),
    ...(owner.owner
      ? [
          ...(experimentOn('session-import') ? [{ id: 'import', preload: 'import', label: strings.sidebar.importSession, glyph: Import }] : []),
          ...(project.kind !== 'drafts' && project.repository === true ? [{ id: 'worktree-default', label: strings.sidebar.worktreeDefault, glyph: GitBranch, checked: project.worktreeDefault === true }, { id: 'worktrees', label: strings.settings.worktrees.heading, glyph: GitBranch }] : []),
          ...(project.kind !== 'drafts' && project.repository !== false && project.autoArchiveMergedPr !== undefined ? [{
            id: 'auto-archive-merged-pr', label: strings.sidebar.autoArchiveMergedPr, glyph: Archive,
            get checked() { return (owner.projects.find(current => current.id === project.id)?.autoArchiveMergedPr ?? project.autoArchiveMergedPr) === true; },
            get disabled() { return owner.client !== client || owner.clientGeneration !== clientGeneration || !owner.owner || owner.connection !== 'ready' || owner.projectAutoArchiveMergedPrBusy(project.id); }
          }] : []),
          ...(project.kind !== 'drafts' && project.repository !== false && project.autoRemoveWorktrees !== undefined ? [{
            id: 'auto-remove-worktrees', label: strings.sidebar.autoRemoveWorktrees, glyph: FolderMinus,
            get checked() { return (owner.projects.find(current => current.id === project.id)?.autoRemoveWorktrees ?? project.autoRemoveWorktrees) === true; },
            get disabled() { return owner.client !== client || owner.clientGeneration !== clientGeneration || !owner.owner || owner.connection !== 'ready' || owner.projectAutoRemoveWorktreesBusy(project.id); }
          }] : []),
          ...(project.kind === 'drafts' ? [] : [{ id: 'windows', label: strings.windows.settings.allowedHeading, glyph: AppWindow }]),
          ...(project.kind === 'drafts' ? [] : [{ id: 'refresh-icon', label: strings.sidebar.refreshIcon, glyph: RefreshCw, disabled: project.missing === true }])
        ]
      : []),
    // The keys kept for this project: a paired device lists them too.
    { id: 'secrets', label: strings.secrets.heading, glyph: KeyRound },
    ...(owner.owner && project.kind !== 'drafts' ? [separator('archive-sep')] : []),
    ...(project.kind === 'drafts' ? [] : [{ id: 'archive-project', label: strings.sidebar.archiveProject, glyph: Archive, disabled: project.archived === true }]),
    // Drafts is where a thread with no folder lands: it stays, as it cannot be archived either.
    ...(owner.owner && project.kind !== 'drafts' ? [{ id: 'remove', label: strings.sidebar.removeProject, glyph: Trash2, danger: true }] : [])
  ];
  const main: MenuItem[] = [
    // A thread cannot start in a folder that is gone; the core refuses it too.
    { id: 'new', label: strings.sidebar.newThread, glyph: Plus, disabled: project.missing === true, ...(project.missing === true ? { title: strings.sidebar.projectMissing } : {}) },
    ...(experimentOn('incidents') ? [{ id: 'incidents', label: strings.rightPanel.incidents, glyph: Siren, testid: 'project-incidents-menu' }] : []),
    { id: 'copy', label: strings.sidebar.copyPath, title: project.path, glyph: Copy },
    ...(project.kind !== 'drafts' ? [{ id: 'rename', label: strings.common.rename, glyph: PencilLine }] : []),
    ...(categories ? [{ id: 'category', label: strings.sidebar.projectCategory, glyph: Folders, hint: '›', submenu: true, items: categoryItems, testid: 'project-category-menu' }] : []),
    // A project card counts its archived threads in its head, which opens them under it as Done does
    // (ProjectThreadCounters.svelte, `archivedInCard`); elsewhere the archive in Settings opens on this project (lib/archived-view.svelte.ts).
    ...(archivedInCard ? [] : [{ id: 'archived', label: strings.settings.archived.heading, glyph: History, testid: 'project-archived-menu' }]),
    ...(owner.owner || project.kind !== 'drafts' || reorder
      ? [separator(), { id: 'manage', label: strings.sidebar.manageProject, glyph: Settings, hint: '›', submenu: true, items: management }]
      : [])
  ];
  contextMenu.open(
    event,
    main,
    async function pick(action) {
      if (action === 'incidents') {
        if (owner !== workspace.active) await workspace.select(owner);
        if (workspace.active === owner) owner.showIncidents(project.id);
        return;
      }
      if (action === 'manage') return contextMenu.follow(management, pick);
      if (action === 'back' || action === 'category-back') return contextMenu.follow(main, pick);
      if (action === 'category') return contextMenu.follow(categoryItems, pick);
      if (action === 'category-none') categories?.place(null);
      if (action === 'category-new') categories?.create();
      if (action.startsWith('category-') && /^category-\d+$/.test(action)) categories?.place(categories.names[Number(action.slice('category-'.length))] ?? null);
      if (action === 'move-up' || action === 'move-down') reorder?.move(action === 'move-up' ? -1 : 1);
      // A new thread is a new draft: one already written there stays in the list.
      // `opened`: a phone's list makes way for the draft's composer.
      if (action === 'new') { await workspace.select(owner, undefined, project.id, { fresh: true }); opened?.(); }
      // The menu closes on the pick: the toast says the path went to the clipboard.
      if (action === 'copy' && await owner.copy(project.path)) actionNotice.show({ title: strings.sidebar.pathCopied, detail: project.path });
      if (action === 'rename') {
        if (owner.client !== client || owner.clientGeneration !== clientGeneration) return;
        await renameProject(owner, project);
      }
      if (action === 'archived') await openArchived(owner, project.id);
      if (action === 'archive-project') await archiveProjectWithUndo(owner, project);
      if (action === 'worktree-default') {
        const current = owner.projects.find(p => p.id === project.id);
        if (current) await owner.setProjectWorktreeDefault(project.id, current.worktreeDefault !== true);
      }
      if (action === 'auto-archive-merged-pr') {
        // A menu opened on another client cannot change this machine's colliding project id.
        if (owner.client !== client || owner.clientGeneration !== clientGeneration) return;
        const current = owner.projects.find(projectOnOwner => projectOnOwner.id === project.id);
        if (current?.autoArchiveMergedPr !== undefined) await owner.setProjectAutoArchiveMergedPr(project.id, !current.autoArchiveMergedPr);
      }
      if (action === 'auto-remove-worktrees') {
        if (owner.client !== client || owner.clientGeneration !== clientGeneration) return;
        const current = owner.projects.find(projectOnOwner => projectOnOwner.id === project.id);
        if (current?.autoRemoveWorktrees !== undefined) await owner.setProjectAutoRemoveWorktrees(project.id, !current.autoRemoveWorktrees);
      }
      if (action === 'worktrees' || action === 'windows') {
        if (workspace.active !== owner) await workspace.select(owner);
        owner.showSettings('general', action, { here: true });
      }
      if (action === 'secrets') {
        if (workspace.active !== owner) await workspace.select(owner);
        // The keys are every project's: the section says so, naming the project the user came from.
        owner.showSettings('accounts', 'secrets', { here: true, project: projectName(project) });
      }
      if (action === 'refresh-icon') await owner.refreshProjectIcon(project.id);
      if (action === 'import') {
        await workspace.select(owner);
        await owner.openImports(project.id);
      }
      if (action === 'remove') await confirmRemoveProject(owner, project);
    }
  );
}
