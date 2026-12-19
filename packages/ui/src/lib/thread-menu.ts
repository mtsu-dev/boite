import { AppWindow, Archive, ArrowRightLeft, CircleCheck, Copy, Download, FolderInput, FolderPlus, GitPullRequest, Laptop, Link, MessageSquare, Pause, PencilLine, Pin, PinOff, Play, Sparkles, Trash2, X } from '@lucide/svelte';
import { machineMoveLocks, type ThreadSummary } from '@boite/contracts';
import type { Store } from './store.svelte';
import { separator, type MenuItem } from './menu';
import { markDone, markDoneBlocker } from './recent.svelte';
import { archiveThread } from './archive';
import { canDeleteThread, deleteThread, deletionRetention, doneDestination } from './thread-removal';
import { canMakeProject, canMove, makeFolderProject, moveItems, pickMoveItem } from './thread-move.svelte';
import { entrustItems, pickEntrustItem } from './thread-entrust';
import { workspace } from './workspace.svelte';
import { strings } from './strings';
import { openThreadExport } from './thread-export-request.svelte';
import { ADD_MENTION, addMention, mentionItems } from './composer-mention.svelte';
import { canMoveToMachine, machineMovePicker } from './thread-machine-move.svelte';
import { isTab, openInTab, tabbable, tabOnScreen, machineIdOf } from './thread-tab-open';
import { pickedSnooze, snoozeItem, snoozeThread } from './snooze';
import { openSnoozePicker } from './snooze-request.svelte';

interface ThreadMenuOptions {
  /** Rows can open their thread; the header is already there. */
  open?: boolean;
  showDone?: boolean;
  exportConversation?: boolean;
  /** Omitted where pull requests have no manual refresh action. */
  prLoading?: boolean;
  /** The view's own tools (find), first on the menu's first level. */
  tools?: MenuItem[];
  /** The bots that hold or look after the thread (the header's), first in the named group's bot rows. */
  lead?: MenuItem[];
  /** What the header knows of where it lives (its branch, its pull request watches), first in the folder rows. */
  place?: MenuItem[];
  /** A phone's menu: the path and the pull request stay on the desktop. */
  phone?: boolean;
  /** Mark done, Archive and Delete say under their label where the thread goes. */
  destinations?: boolean;
  /** List rows offer the same shortcuts on touch and desktop. */
  shortcuts?: boolean;
  /** A row offers to name its conversation in the message box on screen, unless that box is its own. */
  mention?: boolean;
  /** A row offers to open its thread in a tab beside the one on screen (`thread-tab-open.ts`). */
  tab?: boolean;
}

/** Open in a new tab: off for the thread on screen and for one already in a tab. */
function tabItems(store: Store, thread: ThreadSummary, options: ThreadMenuOptions): MenuItem[] {
  if (!options.tab || !tabbable(store, thread)) return [];
  const screen = tabOnScreen();
  const shown = screen !== null && screen.machine === machineIdOf(store) && screen.thread === thread.id;
  return [{ id: 'open-tab', label: strings.sidebar.openInTab, glyph: AppWindow, disabled: shown || isTab(store, thread.id) }];
}

export function threadExportItem(): MenuItem {
  return { id: 'export-thread', label: strings.threadExport.menu, glyph: Download };
}

/**
 * Where the thread lives: its project, its folder, its branch's pull request.
 * A phone keeps the move only; the path and the pull request stay on the desktop.
 */
function placeItems(store: Store, thread: ThreadSummary, options: ThreadMenuOptions): MenuItem[] {
  return [
    ...(options.place ?? []),
    ...(canMove(thread) ? moveItems(store, thread).map(item => ({ ...item, glyph: item.id === 'move-cancel' ? X : FolderInput })) : []),
    ...(canMakeProject(store, thread) ? [{ id: 'make-project', label: strings.threadMove.makeProject, glyph: FolderPlus }] : []),
    ...(options.phone ? [] : [
      { id: 'copy', label: strings.sidebar.copyPath, glyph: Copy, title: thread.cwd },
      ...(options.prLoading === undefined || !thread.branch || thread.branch === 'HEAD' ? [] : [{ id: 'pr', label: strings.machines.refreshPr, glyph: GitPullRequest, disabled: options.prLoading }])
    ])
  ];
}

/**
 * The named group's rows, where the thread goes, in the order its name says
 * them: the bot (who holds it, the hand-off), then the folder (branch, move,
 * path, pull request). The name is built from the parts present, so it never
 * promises a row that is not there. The new title sits by Rename instead.
 */
function manageParts(store: Store, thread: ThreadSummary, options: ThreadMenuOptions): { name: string; rows: MenuItem[] } {
  const bot = [...(options.lead ?? []), ...entrustItems(store, thread)];
  const folder = placeItems(store, thread, options);
  // Named by what a user does there: the move only when a move row is in it, so the name never promises one.
  const moves = folder.some(item => item.id.startsWith('move'));
  // The header's branch row is named too: under a name of moves alone, nobody opened the group to find it.
  const branch = folder.some(item => item.id === 'thread-branch');
  const name = bot.length
    ? (moves ? (branch ? strings.thread.manageBranch : strings.thread.manage) : branch ? strings.thread.manageBranchNoFolder : strings.thread.manageNoFolder)
    : moves ? (branch ? strings.thread.manageBranchNoBot : strings.thread.manageNoBot) : strings.thread.manageTitle;
  return { name, rows: [...bot, ...(bot.length && folder.length ? [separator('sep-folder')] : []), ...folder] };
}

/**
 * The named group ("Move to a project or a bot", `more`, kept for the rows that
 * open it), under a way back to the thread's menu. Empty for a group of one,
 * which is a row on the first level instead. A phone folds it too, in its sheet.
 */
export function threadToolItems(store: Store, thread: ThreadSummary, options: ThreadMenuOptions = {}): MenuItem[] {
  if (machineMoveLocks(thread.machineMove)) return [];
  const { name, rows } = manageParts(store, thread, options);
  if (rows.filter(item => !item.separator).length < 2) return [];
  // The way back names the level it stands on (`BackRow.svelte`), as every second level does.
  return [{ id: 'back', label: name, title: strings.sidebar.backToThreadMenu, back: true }, ...rows];
}

function activityItems(thread: ThreadSummary): MenuItem[] {
  const s = strings.sidebar;
  const items: MenuItem[] = [];
  for (const kind of ['goal', 'loop'] as const) {
    const status = thread.activityControls?.[kind];
    if (!status) continue;
    const pause = status === 'active';
    const label = kind === 'goal' ? (pause ? s.pauseGoal : s.resumeGoal) : (pause ? s.pauseLoop : s.resumeLoop);
    items.push({ id: `${pause ? 'pause' : 'resume'}-${kind}`, label, glyph: pause ? Pause : Play });
  }
  return items;
}

function linkItem(): MenuItem {
  return { id: 'copy-thread-link', label: strings.sidebar.copyThreadLink, glyph: Link };
}

/** The row never offers a destructive shortcut. A moved source remains readable and archivable. */
export function quickThreadItems(store: Store, thread: ThreadSummary): MenuItem[] {
  if (store.connection !== 'ready' || thread.incognito || thread.archived) return [];
  const locked = machineMoveLocks(thread.machineMove);
  return [
    ...(locked ? [] : [...activityItems(thread), snoozeItem(thread)]),
    ...(store.core?.coreId ? [linkItem()] : []),
    ...(!locked || thread.machineMove?.status === 'moved' ? [archiveItem(true)] : []),
  ];
}

async function changeActivity(store: Store, thread: ThreadSummary, action: string) {
  const { client, clientGeneration } = store;
  if (!client || !quickThreadItems(store, thread).some(item => item.id === action)) return;
  try {
    await client.call('threads.activity.control', {
      threadId: thread.id, kind: action.endsWith('-goal') ? 'goal' : 'loop',
      action: action.startsWith('pause-') ? 'pause' : 'resume',
    });
  } catch (error) {
    if (client === store.client && clientGeneration === store.clientGeneration) store.reportError(error);
  }
}

function doneItem(store: Store, thread: ThreadSummary, destinations = false): MenuItem {
  const why = markDoneBlocker(store, thread);
  return { id: 'done', label: strings.sidebar.markDone, glyph: CircleCheck, disabled: why !== null, ...(why ? { hint: why, title: why } : destinations ? { hint: doneDestination(store.settings) } : {}) };
}

/** Archive, and where it puts the thread when the menu says so. */
function archiveItem(destinations = false): MenuItem {
  return { id: 'archive', label: strings.sidebar.archive, glyph: Archive, ...(destinations ? { hint: strings.sidebar.goesTo.archive } : {}) };
}

/** Delete, apart and in red: its dialog still asks first; an incognito thread has no Trash to go to. */
function deleteItem(store: Store, thread: ThreadSummary, destinations = false): MenuItem {
  const s = strings.sidebar.goesTo;
  const retention = store.settings && deletionRetention(store.settings);
  const hint = thread.incognito ? s.erase : !retention ? s.delete
    : retention.nextCleanup ? retention.line : `${s.delete} · ${retention.line}`;
  return { id: 'delete', label: strings.common.delete, glyph: Trash2, danger: true, ...(destinations ? { hint } : {}) };
}

/**
 * One menu for a thread wherever it opens (a row, its header, the phone's
 * long press, the header's menu): a short first level of what is done most
 * (the view's own Find, Rename and its made-again title, Pin, Copy thread ID, Hide until
 * later, Mark done, Archive), one named group for where it goes (`threadToolItems`), then Delete
 * apart. A row adds Open first. The panels have one door of their own, beside the title.
 */
export function threadMenuItems(store: Store, thread: ThreadSummary, options: ThreadMenuOptions = {}): MenuItem[] {
  // An incognito conversation lives on its own screen only: nothing pins, files
  // or moves it, and deleting it is what leaving does anyway.
  const kept = !thread.incognito;
  const link = options.shortcuts && kept && store.core?.coreId ? [linkItem()] : [];
  const own = options.tools ?? [];
  const locked = machineMoveLocks(thread.machineMove);
  const mention = options.mention && !locked ? mentionItems(workspace.active, { kind: 'thread', store, threadId: thread.id, title: thread.title }) : [];
  const tab = tabItems(store, thread, options);
  const opening: MenuItem[] = options.open === undefined && !mention.length && !tab.length ? [] : [
    ...(options.open === undefined ? [] : [{ id: 'open', label: strings.common.open, glyph: MessageSquare, disabled: options.open }]),
    ...tab,
    ...mention,
    separator('sep-open')
  ];
  const canExport = Boolean(options.exportConversation && !thread.councilId);
  // While the transfer runs or confirms, nothing but reading. Once moved, the
  // read-only source is pinned, archived and deleted like any thread.
  if (locked) {
    const managed = kept && thread.machineMove?.status === 'moved';
    return [
      ...opening, ...own, ...(canExport ? [threadExportItem()] : []),
      ...(managed ? [{ id: 'pin', label: thread.pinned ? strings.sidebar.unpin : strings.sidebar.pin, glyph: thread.pinned ? PinOff : Pin }] : []),
      { id: 'copy-thread-id', label: strings.sidebar.copyThreadId, glyph: Copy },
      ...link,
      ...(managed ? [separator('sep-archive'), archiveItem(options.destinations)] : []),
      ...(managed && canDeleteThread(thread) ? [separator('sep-delete'), deleteItem(store, thread, options.destinations)] : []),
    ];
  }
  const group = threadToolItems(store, thread, options);
  const loose = group.length ? [] : manageParts(store, thread, options).rows;
  const retitling = store.retitling.includes(thread.id);
  const movesToMachine = canMoveToMachine(store, thread);
  const items: MenuItem[] = [
    ...opening,
    ...own,
    ...(canExport ? [threadExportItem()] : []),
    ...(own.length || canExport ? [separator('sep-thread-tools')] : []),
    { id: 'rename', label: strings.common.rename, glyph: PencilLine },
    // The title made again sits with the one typed: both name the thread.
    { id: 'retitle', label: retitling ? strings.sidebar.retitling : strings.sidebar.retitle, glyph: Sparkles, disabled: retitling },
    ...(kept ? [{ id: 'pin', label: thread.pinned ? strings.sidebar.unpin : strings.sidebar.pin, glyph: thread.pinned ? PinOff : Pin }] : []),
    { id: 'copy-thread-id', label: strings.sidebar.copyThreadId, glyph: Copy },
    ...link,
    ...(kept ? [
      separator('sep-archive'),
      // Put off sits with Done and Archive: each takes the row off the list, this one until a time.
      ...(thread.archived ? [] : [...(options.shortcuts && store.connection === 'ready' ? activityItems(thread) : []), snoozeItem(thread)]),
      // A ringed check: the bare one is every menu's selection mark, and Done is an action, not a chosen row.
      // Off, the row says why in its hint: a disabled action that only greys out leaves the user guessing.
      ...(options.showDone ? [doneItem(store, thread, options.destinations)] : []),
      archiveItem(options.destinations)
    ] : []),
    ...(group.length || loose.length || movesToMachine ? [separator('sep-tools')] : []),
    ...(movesToMachine ? [{ id: 'move-machine', label: strings.threadMove.machine.menu, glyph: Laptop }] : []),
    // A transfer sign: the group moves the thread or hands it over, it sets nothing.
    ...(group.length ? [{ id: 'more', label: group[0]!.label, glyph: ArrowRightLeft, submenu: true, hint: '›', items: group }] : loose)
  ];
  if (canDeleteThread(thread)) items.push(separator('sep-delete'), deleteItem(store, thread, options.destinations));
  return items;
}

/** What a view brings to the shared rows: its own rename, its pull request lookup, where its pickers hang. */
export interface ThreadMenuView {
  rename: () => void;
  refreshPr?: () => void;
  /** The trigger the move and entrust pickers open under; without one they open where the menu stood. */
  anchor?: () => HTMLElement | null | undefined;
}

/**
 * Answers a pick of `threadMenuItems`' and `threadToolItems`' rows on the row's own store, since
 * thread ids can collide between machines. False for a row the view added
 * through `tools`, which the view answers itself.
 */
export function pickThreadAction(store: Store, thread: ThreadSummary, action: string, view: ThreadMenuView): boolean {
  switch (action) {
    case 'open': void workspace.select(store, thread.id); return true;
    case 'open-tab': openInTab(store, thread.id); return true;
    case 'pin': void store.pin(thread.id, undefined, thread); return true;
    case 'done': void markDone(store, thread); return true;
    case 'archive': void archiveThread(store, thread.id); return true;
    case 'make-project': void makeFolderProject(store, thread); return true;
    case 'rename': view.rename(); return true;
    case 'retitle': void store.retitle(thread.id); return true;
    case 'copy-thread-link':
      if (store.core?.coreId && !thread.incognito) void store.copy(`${store.core.coreId}/${thread.id}`);
      return true;
    case 'pause-goal': case 'resume-goal': case 'pause-loop': case 'resume-loop':
      void changeActivity(store, thread, action);
      return true;
    case 'copy-thread-id': void store.copy(thread.id); return true;
    case 'unsnooze': void snoozeThread(store, thread.id, null); return true;
    case 'snooze:custom': openSnoozePicker(store, thread); return true;
    case 'move-machine': void machineMovePicker.open(store, thread.id, view.anchor?.() ?? undefined); return true;
    case 'export-thread': if (!thread.councilId) openThreadExport(store, thread); return true;
    case 'copy': void store.copy(thread.cwd); return true;
    case 'pr': view.refreshPr?.(); return true;
    case 'delete': void deleteThread(store, thread); return true;
    case ADD_MENTION: addMention(workspace.active, { kind: 'thread', store, threadId: thread.id, title: thread.title }); return true;
  }
  if (action.startsWith('snooze:')) {
    const until = pickedSnooze(action);
    if (until !== null) void snoozeThread(store, thread.id, until);
    return true;
  }
  const anchor = action.startsWith('move') || action.startsWith('entrust') ? view.anchor?.() : undefined;
  return pickMoveItem(store, thread, action, anchor) || pickEntrustItem(store, thread, action, anchor);
}
