// Owns command labels and actions shared by the palette and keyboard settings.
import { rowAsks, threadState, type KeybindingCommand, type ThreadId, type ThreadSummary } from '@boite/contracts';
import { tick } from 'svelte';
import { archiveThread, reopenLastArchived } from './archive';
import { openArchived } from './archived-view.svelte';
import { lastAnswer } from './message-display';
import { copiedText } from './unasked-choices';
import { listGone } from './list-absent';
import { drawnProjects, drawnRows, sidebarRows, stepAround } from './sidebar-rows.svelte';
import { focusComposer, focusWithin } from './focus';
import { reachable, stepRegion } from './regions';
import { workspace } from './workspace.svelte';
import { inbox } from './inbox.svelte';
import { projectView } from './project-view.svelte';
import { openTour } from './onboarding.svelte';
import { fill, strings } from './strings';
import type { Store } from './store.svelte';
import { setTheme } from './theme';
import { openThreadExport } from './thread-export-request.svelte';
import { openComposerControl } from './composer-control';
import { putBackTurn, undoLastTurn } from './undo-turn';

type CommandDefinition = {
  id: string;
  label?: () => string;
  ownerOnly?: boolean;
  run?: (store: Store, inShell: boolean) => void;
};

export function drawerCommandAvailable(store: Store): boolean {
  const open = store.openThread;
  // Mochis and teams have no drawer. Returning to Chat from one would restore another thread.
  if (!open || store.page === 'agents' || open.agentSessionId || open.teamId) return false;
  return store.owner || store.boardAvailable();
}

function requestComposer(store: Store, command: 'stash' | 'send-and-draft'): void {
  store.showChat();
  store.composerRequest = { command, pending: true };
}

const machineOf = (id: string) => workspace.machines.find(machine => machine.id === id);
const threadOf = (machineId: string, threadId: ThreadId) => machineOf(machineId)?.store.threads.find(thread => thread.id === threadId);
/** True for the conversation on screen. */
function onScreen(machineId: string, threadId: ThreadId): boolean {
  return machineOf(machineId)?.store === workspace.active && workspace.active.openThread?.id === threadId;
}

/** Opens a conversation and hands the keyboard to its message box, as a click on its row does. */
async function openToWrite(store: Store, machineId: string, threadId: ThreadId): Promise<void> {
  const machine = machineOf(machineId);
  if (!machine) return;
  store.showChat();
  await workspace.select(machine.store, threadId);
  await tick();
  focusComposer();
}

/** The previous or next conversation row of the sidebar as drawn, round the list. */
function stepThread(store: Store, step: 1 | -1): void {
  const rows = drawnRows();
  const row = rows[stepAround(rows.length, rows.findIndex(row => onScreen(row.machineId, row.threadId)), step)];
  if (row) void openToWrite(store, row.machineId, row.threadId);
}

/** A conversation whose agent waits on a permission or a question, its own or a sub-agent's: the row's "waiting" mark. */
function waits(machineId: string, thread: ThreadSummary | undefined): boolean {
  const owner = machineOf(machineId)?.store;
  return !!owner && !!thread && !thread.archived && threadState(thread, rowAsks(owner, thread.id)) === 'waiting';
}

/** The card the open conversation asks with, given a focus of its own so Tab goes on to its buttons. */
function decisionCard(): HTMLElement | null {
  return reachable(document.querySelector<HTMLElement>('[data-testid=permission-card][data-decision=pending]')
    ?? document.querySelector<HTMLElement>('[data-testid=thread-decision]'));
}

/**
 * The previous or next conversation that waits for the user, in the sidebar's
 * order and then those it does not draw. The open one waiting takes the
 * keyboard to its card first.
 */
function stepWaiting(store: Store, step: 1 | -1): void {
  const shown = drawnRows().filter(row => waits(row.machineId, threadOf(row.machineId, row.threadId)));
  const seen = new Set(shown.map(row => `${row.machineId}\n${row.threadId}`));
  const rest = workspace.machines.flatMap(machine => machine.store.threads
    .filter(thread => !thread.parentThreadId && !seen.has(`${machine.id}\n${thread.id}`) && waits(machine.id, thread))
    .map(thread => ({ machineId: machine.id, threadId: thread.id })));
  const list = [...shown, ...rest];
  const at = list.findIndex(row => onScreen(row.machineId, row.threadId));
  const card = at >= 0 ? decisionCard() : null;
  if (card && !focusWithin(card)) { card.focus({ preventScroll: false }); return; }
  const row = list[stepAround(list.length, at, step)];
  if (row && !onScreen(row.machineId, row.threadId)) void openToWrite(store, row.machineId, row.threadId);
}

/** The previous or next project of the sidebar: its newest conversation on screen, else its own row. */
function stepProject(store: Store, step: 1 | -1): void {
  const projects = drawnProjects();
  const active = workspace.active;
  const machineId = workspace.machines.find(machine => machine.store === active)?.id;
  const projectId = active.openThread?.projectId ?? active.draft?.projectId;
  // A folded project reached before holds the keyboard on its row and opened nothing: go on from it.
  const held = projects.findIndex(project => project.header?.contains(document.activeElement));
  const at = held >= 0 ? held : projects.findIndex(project => project.machineId === machineId && project.projectId === projectId);
  const target = projects[stepAround(projects.length, at, step)];
  if (!target) return;
  const when = (threadId: ThreadId) => { const thread = threadOf(target.machineId, threadId); return thread ? Number(thread.lastUserMessageAt ?? thread.createdAt) : -Infinity; };
  const newest = target.rows.reduce<(typeof target.rows)[number] | null>((best, row) => best && when(best.threadId) >= when(row.threadId) ? best : row, null);
  if (newest) void openToWrite(store, newest.machineId, newest.threadId);
  else target.header?.focus();
}

// Labels are read when requested so a language change reaches keyboard settings.
const commandTable: readonly CommandDefinition[] = [
  { id: 'new-thread', label: () => strings.palette.newThread, run: (store) => {
    const selected = workspace.view === 'recent' ? projectView.selected(workspace.machines.flatMap(machine => machine.store.projects.filter(project => !project.archived).map(project => ({ machine, project })))) : undefined;
    // Always a new, empty draft: the project's other drafts stay where they are.
    if (selected) void workspace.select(selected.machine.store, undefined, selected.project.id, { fresh: true });
    else { store.showChat(); store.startDraft(undefined, { fresh: true }); }
  } },
  { id: 'palette', label: () => strings.keyboard.commands.palette, run: (store) => { store.paletteOpen = !store.paletteOpen; } },
  { id: 'sidebar', label: () => strings.palette.sidebar, run: (store) => { store.toggleSidebar(listGone(store, false)); } },
  { id: 'panel', label: () => strings.palette.panel, run: (store) => { store.showChat(); store.togglePanel(); } },
  { id: 'browser', label: () => strings.keyboard.commands.browser },
  { id: 'changes', label: () => strings.keyboard.commands.changes, ownerOnly: true, run: (store) => { store.showChat(); store.panel.toggleKind('changes'); } },
  { id: 'files', label: () => strings.keyboard.commands.files, ownerOnly: true, run: (store) => { store.showChat(); store.panel.toggleKind('files'); } },
  { id: 'tasks', label: () => strings.keyboard.commands.tasks, ownerOnly: true, run: (store) => { store.showChat(); store.panel.toggleKind('tasks'); } },
  { id: 'close-surface', label: () => strings.keyboard.commands.closeSurface },
  // Pressed again while Settings shows, the page the user is on stays.
  { id: 'settings', label: () => strings.palette.settings, run: (store) => { if (store.page !== 'settings') store.showSettings(); } },
  // A chord reaches the composer's own handler first; the palette asks the open composer (`composerRequest`).
  { id: 'stash', label: () => strings.keyboard.commands.stash, run: (store) => { requestComposer(store, 'stash'); } },
  { id: 'send-and-draft', label: () => strings.keyboard.commands.sendAndDraft, run: (store) => { requestComposer(store, 'send-and-draft'); } },
  // A paired device adds too once its core allows it (`deviceProjects`).
  { id: 'add-project', label: () => strings.palette.addProject, run: (store) => { if (store.addsProjects) store.projectPickerOpen = true; } },
  { id: 'pin', label: () => strings.keyboard.commands.pin, run: (store) => { const open = store.openThread; if (open) void store.pin(open.id); } },
  { id: 'rename', label: () => strings.palette.rename, run: (store) => { if (!store.openThread) return; store.showChat(); store.renameRequested = true; } },
  { id: 'retitle', label: () => strings.palette.retitle, run: (store) => { const open = store.openThread; if (open) void store.retitle(open.id); } },
  // The message box on screen opens its chip, or its file chooser; nothing happens where there is none.
  { id: 'composer-model', label: () => strings.keyboard.commands.composerModel, run: () => { openComposerControl('composer-picker'); } },
  { id: 'composer-effort', label: () => strings.keyboard.commands.composerEffort, run: () => { openComposerControl('composer-effort'); } },
  { id: 'composer-mode', label: () => strings.keyboard.commands.composerMode, run: () => { openComposerControl('composer-mode'); } },
  { id: 'composer-attach', label: () => strings.keyboard.commands.composerAttach, run: () => { openComposerControl('composer-file'); } },
  // The message box's `/undo`: no label, so it stays out of the palette and the keyboard table.
  { id: 'undo', run: (store) => { void undoLastTurn(store); } },
  { id: 'redo', run: (store) => { void putBackTurn(store); } },
  { id: 'export-thread', run: (store) => { const thread = store.openThread; if (thread && !thread.councilId) openThreadExport(store, thread); } },
  { id: 'trace', label: () => strings.palette.trace, ownerOnly: true, run: (store) => { store.showChat(); store.panel.toggleKind('trace'); } },
  { id: 'appearance', label: () => strings.palette.appearance, run: (store) => { store.showSettings('appearance'); } },
  { id: 'providers', label: () => strings.palette.providers, ownerOnly: true, run: (store) => { store.showSettings('accounts'); } },
  { id: 'pair', label: () => strings.palette.pair, ownerOnly: true, run: (store) => { store.showSettings('machines', 'machines'); void store.addDevice(); } },
  { id: 'theme-dark', label: () => strings.palette.themeDark, run: () => { setTheme('dark'); } },
  { id: 'theme-light', label: () => strings.palette.themeLight, run: () => { setTheme('light'); } },
  { id: 'theme-system', label: () => strings.palette.themeSystem, run: () => { setTheme('system'); } },
  { id: 'archive', label: () => strings.palette.archive, run: (store) => { const open = store.openThread; if (open) void archiveThread(store, open.id); } },
  { id: 'import-session', label: () => strings.palette.importSession, ownerOnly: true, run: (store) => {
    // The open thread's project, else the draft's, else the first one.
    const projectId = store.openThread?.projectId ?? store.draft?.projectId ?? store.projects[0]?.id;
    if (projectId !== undefined) void store.openImports(projectId);
  } },
  // Runs on the wheel, not here: `lib/zoom.ts` listens for its chord.
  { id: 'zoom-wheel', label: () => strings.keyboard.commands.zoomWheel },
  // The drawer's: the terminal, or the project board a paired device opens too.
  { id: 'terminal', label: () => strings.palette.terminal, run: (store) => {
    // With no conversation the key would do nothing at all: it says what it needs.
    if (!store.openThread) store.deviceNotice(() => strings.terminal.needsThread, 'minor');
    if (!drawerCommandAvailable(store)) return;
    if (store.page !== 'chat') store.showChat();
    store.toggleDrawer();
  } },
  { id: 'terminal-new', label: () => strings.keyboard.commands.terminalNew, ownerOnly: true },
  { id: 'terminal-split', label: () => strings.keyboard.commands.terminalSplit, ownerOnly: true },
  { id: 'terminal-split-vertical', label: () => strings.keyboard.commands.terminalSplitVertical, ownerOnly: true },
  { id: 'terminal-close', label: () => strings.keyboard.commands.terminalClose, ownerOnly: true },
  { id: 'terminal-find', label: () => strings.keyboard.commands.terminalFind, ownerOnly: true },
  { id: 'terminal-history', label: () => strings.keyboard.commands.terminalHistory, ownerOnly: true },
  { id: 'terminal-previous-command', label: () => strings.keyboard.commands.terminalPreviousCommand, ownerOnly: true },
  { id: 'terminal-next-command', label: () => strings.keyboard.commands.terminalNextCommand, ownerOnly: true },
  { id: 'terminal-next-tab', label: () => strings.keyboard.commands.terminalNextTab, ownerOnly: true },
  { id: 'terminal-previous-tab', label: () => strings.keyboard.commands.terminalPreviousTab, ownerOnly: true },
  { id: 'reopen-thread', label: () => strings.keyboard.commands.reopenThread, run: (store) => { void reopenLastArchived(store); } },
  { id: 'copy-answer', label: () => strings.keyboard.commands.copyAnswer, run: (store) => { const open = store.openThread; if (open) { const text = lastAnswer(open.messages, copiedText); if (text) void store.copy(text); } } },
  // A new thread has nothing to find in yet: there the same chord picks its project.
  { id: 'find', label: () => strings.keyboard.commands.find, run: (store) => {
    const open = store.openThread;
    if (open) { store.showChat(); store.findOpen = true; store.findRequest += 1; }
    else if (store.draft && store.page === 'chat') store.projectChoiceRequest += 1;
  } },
  // Activity covers the chat with no message box: it closes first.
  { id: 'focus-composer', label: () => strings.keyboard.commands.focusComposer, run: (store) => { inbox.open = false; if (store.page !== 'chat') store.showChat(); void tick().then(() => focusComposer({ typing: true })); } },
  { id: 'region-next', label: () => strings.keyboard.commands.regionNext, run: () => { stepRegion(1); } },
  { id: 'region-previous', label: () => strings.keyboard.commands.regionPrevious, run: () => { stepRegion(-1); } },
  { id: 'thread-previous', label: () => strings.keyboard.commands.threadPrevious, run: (store) => { stepThread(store, -1); } },
  { id: 'thread-next', label: () => strings.keyboard.commands.threadNext, run: (store) => { stepThread(store, 1); } },
  { id: 'waiting-previous', label: () => strings.keyboard.commands.waitingPrevious, run: (store) => { stepWaiting(store, -1); } },
  { id: 'waiting-next', label: () => strings.keyboard.commands.waitingNext, run: (store) => { stepWaiting(store, 1); } },
  { id: 'project-previous', label: () => strings.keyboard.commands.projectPrevious, run: (store) => { stepProject(store, -1); } },
  { id: 'project-next', label: () => strings.keyboard.commands.projectNext, run: (store) => { stepProject(store, 1); } },
  { id: 'subagents', run: (store) => { store.showChat(); store.panel.toggleKind('agents'); } },
  { id: 'task-manager', run: (store) => { store.showSettings('task-manager'); } },
  { id: 'keyboard', ownerOnly: true, run: (store) => { store.showSettings('keyboard'); } },
  { id: 'archived', run: (store) => openArchived(store) },
  { id: 'tour', run: (store) => { store.showChat(); openTour(); } },
];
const commandsById = new Map(commandTable.map(command => [command.id, command]));
const threadCommands = new Set(Array.from({ length: 9 }, (_, index) => `thread-${index + 1}`));

/** The label of every command a chord can reach. */
export function commandLabel(id: KeybindingCommand): string {
  return commandsById.get(id)?.label?.() ?? fill(strings.keyboard.commands.thread, { n: id.slice('thread-'.length) });
}

/** Palette and shortcut callers keep the same command entry point. */
export function runCommand(store: Store, id: string, inShell: boolean): void {
  const command = commandsById.get(id);
  // Hidden owner rows can still be reached by a shortcut.
  if (!store.owner && command?.ownerOnly) return;
  if (threadCommands.has(id)) {
    const target = sidebarRows.target(Number(id.slice('thread-'.length)));
    if (target) { store.showChat(); void workspace.select(target.store, target.threadId); }
    return;
  }
  command?.run?.(store, inShell);
}
