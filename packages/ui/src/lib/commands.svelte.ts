/*
 * Boite's application commands and dispatcher for the palette and shortcuts.
 * The composer's slash menu keeps its prompt controls in composer-menus.ts.
 */

import type { KeybindingCommand } from '@boite/contracts';
import { drawerCommandAvailable } from './command-table';
import { experimentOn } from './experiments.svelte';
import type { PaletteItem } from './palette';
import { strings } from './strings';
import type { Store } from './store.svelte';

/** What marks an agent's own command apart from Boite's in a mixed list. */
export const AGENT_PREFIX = 'agent:';

/** True while this row is a command the agent reported, not one of Boite's. */
export function isAgentCommand(item: PaletteItem): boolean {
  return item.id.startsWith(AGENT_PREFIX);
}

/** The word a `/name` row completes to, the leading slash off. */
export function slashName(item: PaletteItem): string {
  return item.label.startsWith('/') ? item.label.slice(1) : item.label;
}

/**
 * Every command Boite runs itself, in the order the palette shows them. The
 * ones that need an open thread are only there while one is on screen: a phone
 * showing its list (`listShown`) keeps the thread it left open, out of sight. A
 * phone, which leaves Providers and the Keyboard page to the desktop
 * (`desktopSettings`) and has no sidebar to fold, is offered no way to them.
 */
export function appCommands(store: Store, phone: boolean, listShown = false): PaletteItem[] {
  const open = listShown ? null : store.openThread;
  const items: PaletteItem[] = [];
  const words = strings.palette.keywords;
  /** One row, its hint the chord the keyboard table holds for it, if any. */
  const row = (id: KeybindingCommand, label: string, keywords?: string): PaletteItem => {
    const hint = store.keyLabel(id);
    return { id, kind: 'command', label, ...(hint === null ? {} : { hint }), ...(keywords === undefined ? {} : { keywords }) };
  };
  if (store.projects.length > 0) items.push(row('new-thread', strings.palette.newThread, words.newThread));
  // Reading a transcript, listing processes and everything Providers and
  // pairing do are the owner's: `packages/core/src/access.ts` refuses them to
  // a paired device, so they are not offered to one. Adding a project is the
  // device's too once its core says so (`deviceProjects`).
  if (store.addsProjects) items.push(row('add-project', strings.palette.addProject, words.addProject));
  if (store.owner && store.projects.length > 0 && experimentOn('session-import')) items.push(row('import-session', strings.palette.importSession, words.importSession));
  if (open) {
    items.push(row('pin', open.pinned ? strings.palette.unpin : strings.palette.pin, words.pin));
    items.push(row('rename', strings.palette.rename, words.rename));
    items.push(row('retitle', strings.palette.retitle, words.retitle));
    items.push(row('find', strings.palette.find, words.find));
    items.push(row('copy-answer', strings.keyboard.commands.copyAnswer, words.copyAnswer));
    if (!open.councilId) items.push({ id: 'export-thread', kind: 'command', label: strings.threadExport.title, keywords: words.exportThread });
    items.push(row('panel', strings.palette.panel, words.panel));
    // Following subagents and workflow runs is open to a paired device.
    items.push({ id: 'subagents', kind: 'command', label: strings.palette.subagents, keywords: words.subagents });
    // A paired device reads the working tree (`DEVICE_METHODS`), never the
    // project's todos, the trace or a terminal.
    items.push(row('changes', strings.palette.changes, words.changes));
    items.push(row('files', strings.palette.files, words.files));
    if (store.owner) {
      items.push(row('tasks', strings.palette.tasks, words.tasks));
      // A button put away in Appearance stays here: the palette is the way back to it.
      items.push(row('trace', strings.palette.trace, words.trace));
      if (drawerCommandAvailable(store)) items.push(row('terminal', strings.palette.terminal, words.terminal));
    }
  }
  // The composer's own chords, for the box of the open thread or draft (Composer.svelte answers `composerRequest`).
  if (open || (store.draft !== null && !listShown)) {
    items.push(row('send-and-draft', strings.keyboard.commands.sendAndDraft, words.sendAndDraft));
    items.push(row('stash', strings.keyboard.commands.stash, words.stash));
    // Its chips open from the box on screen (lib/composer-control.ts): only the chat draws one.
    if (store.page === 'chat') {
      items.push(row('composer-model', strings.keyboard.commands.composerModel));
      items.push(row('composer-effort', strings.keyboard.commands.composerEffort));
      items.push(row('composer-mode', strings.keyboard.commands.composerMode));
      items.push(row('composer-attach', strings.keyboard.commands.composerAttach, words.composerAttach));
    }
  }
  // Moving the keyboard round the window and the list: the desktop's, whose sidebar sits beside the chat.
  if (!phone) {
    if (open || (store.draft !== null && !listShown)) items.push(row('focus-composer', strings.keyboard.commands.focusComposer, words.focusComposer));
    items.push(row('region-next', strings.keyboard.commands.regionNext, words.region));
    items.push(row('region-previous', strings.keyboard.commands.regionPrevious, words.region));
    items.push(row('thread-next', strings.keyboard.commands.threadNext, words.threadStep));
    items.push(row('thread-previous', strings.keyboard.commands.threadPrevious, words.threadStep));
    items.push(row('waiting-next', strings.keyboard.commands.waitingNext, words.waiting));
    items.push(row('waiting-previous', strings.keyboard.commands.waitingPrevious, words.waiting));
    items.push(row('project-next', strings.keyboard.commands.projectNext, words.projectStep));
    items.push(row('project-previous', strings.keyboard.commands.projectPrevious, words.projectStep));
  }
  if (!phone) items.push(row('sidebar', strings.palette.sidebar));
  items.push(row('settings', strings.palette.settings, words.settings));
  items.push(row('appearance', strings.palette.appearance, words.appearance));
  // The way to every shortcut, and to the wheel's, which has nothing to run from a list. The owner's, as its page.
  if (store.owner && !phone) items.push({ id: 'keyboard', kind: 'command', label: strings.palette.keyboard, keywords: words.keyboard });
  items.push({ id: 'task-manager', kind: 'command', label: strings.taskManager.title, keywords: words.taskManager });
  // A paired device may stop a turn, so it may stop them all.
  items.push({ id: 'stop-agents', kind: 'command', label: strings.palette.stopAgents, keywords: words.stopAgents });
  // The one way back to an archived thread: no chord, so written like the tour.
  items.push({ id: 'archived', kind: 'command', label: strings.settings.archived.heading, keywords: words.archived });
  items.push(row('reopen-thread', strings.keyboard.commands.reopenThread, words.reopen));
  if (store.owner) {
    if (!phone) items.push(row('providers', strings.palette.providers, words.providers));
    items.push(row('pair', strings.palette.pair, words.pair));
  }
  // The tour again. It is no chord's command, so it is written here rather
  // than through `row`, which reads the keyboard table.
  items.push({ id: 'tour', kind: 'command', label: strings.onboarding.replay, keywords: words.tour });
  items.push(row('theme-dark', strings.palette.themeDark));
  items.push(row('theme-light', strings.palette.themeLight));
  items.push(row('theme-system', strings.palette.themeSystem));
  if (open) items.push(row('archive', strings.palette.archive, words.archive));
  return items;
}

export { commandLabel, runCommand } from './command-table';
