import { Archive, ArrowRightLeft, Copy, Merge, MessageSquare, MessageSquarePlus, Pause, PencilLine, Pin, PinOff, Play, RotateCcw, Settings2, Undo2, X } from '@lucide/svelte';
import type { AgentMergeInfo, AgentProfile } from '@boite/contracts';
import { agentDirectory } from './agent-directory.svelte';
import { mergesBots, openAgentMerge, undoMerge, undoReason } from './agent-merge.svelte';
import { cancelMove, moveBot, moveItems, moveMachines } from './agent-move-flow';
import { startNewConversation } from './agent-new-session';
import { resetBuiltin, statusOf, type AgentsView } from './agents.svelte';
import { confirm } from './confirm.svelte';
import { contextMenu } from './context-menu.svelte';
import { separator, type MenuItem } from './menu';
import { builtinSpare } from './operator';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { undo } from './undo.svelte';
import { workspace } from './workspace.svelte';

interface AgentMenuOptions {
  /** Its conversation is the one on screen. */
  open: boolean;
  /** A phone's menu: rename, pin, edit, then pause and archive, as a thread's phone menu. */
  phone?: boolean;
  /** It waits to move to another machine once its turn ends: the move can be cancelled. */
  leaving?: boolean;
  /** It has a conversation: a new one can follow it (`agent-new-session.ts`). */
  conversation?: boolean;
  /** It was made by merging others (`AgentStatus.merged`): its menu offers the undo, greyed with the reason when it cannot. */
  merged?: AgentMergeInfo | null;
}

/**
 * A bot's row menu, cut from the thread menu (`threadMenuItems`): the same
 * groups in the same order (Open; what it is called and who has it: Rename,
 * Pin, Edit, New conversation, Move, Merge; where it stands: Pause, Archive; then its tools), with the
 * same words and glyphs where a thread has the action, and only what a bot has. `store` is the bot's machine. Every
 * action but Open and Copy the path is its owner's, as in the bot's own menu
 * (`AgentHeader`): a paired device keeps those two on a desktop and has no
 * menu on a phone. A built-in bot takes Reset in Archive's place, unless it is
 * a copy the group does not use (`builtinSpare`): that one is archived. A
 * built-in bot is never merged; a merged one offers its undo while it can.
 */
export function agentMenuItems(store: Store, agent: AgentProfile, options: AgentMenuOptions): MenuItem[] {
  const labels = strings.agents;
  const owner = store.owner && agent.status !== 'archived';
  const pin: MenuItem = { id: 'pin', label: agent.pinned ? strings.sidebar.unpin : strings.sidebar.pin, glyph: agent.pinned ? PinOff : Pin };
  const lifecycle = owner ? agentLifecycleItems(store, agent) : [];
  const rename: MenuItem = { id: 'rename', label: strings.common.rename, glyph: PencilLine };
  const edit: MenuItem = { id: 'edit', label: labels.edit, glyph: Settings2 };
  const fresh = options.conversation ? [newConversationItem()] : [];
  const merge = owner && mergesBots(store) ? mergeItems(agent, options.merged ?? null, agentDirectory(store).snapshot?.profiles ?? []) : [];
  if (options.phone) return owner ? [rename, pin, edit, ...fresh, ...merge, separator('sep-archive'), ...lifecycle] : [];
  // Like "Move to project": a picker opens where the menu stood. A move that waits for the turn's end is cancelled instead.
  const move: MenuItem[] = options.leaving ? [{ id: 'move-cancel', label: strings.threadMove.cancelMove, glyph: X }]
    : moveMachines(store).others.length > 0 ? [{ id: 'move', label: labels.move.menu, glyph: ArrowRightLeft }] : [];
  return [
    { id: 'open', label: strings.common.open, glyph: MessageSquare, disabled: options.open },
    ...(owner ? [separator('sep-open'), rename, pin, edit, ...fresh, ...move, ...merge, separator('sep-archive'), ...lifecycle] : []),
    separator('sep-tools'),
    { id: 'copy', label: strings.sidebar.copyPath, glyph: Copy }
  ];
}

/** Merge into one…, beside Move; on a merged mochi, Undo the merge, greyed with the reason while it cannot be undone. */
/** Merge waits, greyed with its reason, while the machine holds fewer than two mochis it could merge. */
function mergeItems(agent: AgentProfile, merged: AgentMergeInfo | null, profiles: readonly AgentProfile[]): MenuItem[] {
  if (agent.builtin) return [];
  const words = strings.agents.merge;
  const alone = profiles.filter(profile => !profile.builtin && profile.status !== 'archived').length < 2;
  const items: MenuItem[] = [{ id: 'merge', label: words.menu, glyph: Merge, ...(alone ? { disabled: true, hint: words.needsTwo } : {}) }];
  if (merged) {
    const reason = undoReason(merged);
    items.push({ id: 'merge-undo', label: words.undoMenu, glyph: Undo2, ...(reason ? { disabled: true, hint: reason } : {}) });
  }
  return items;
}

function newConversationItem(): MenuItem {
  return { id: 'new-session', label: strings.agents.newConversation.menu, glyph: MessageSquarePlus };
}

/** Pause or Resume, then Archive, or Reset for a built-in bot the group uses. `store` is the bot's machine. */
export function agentLifecycleItems(store: Store, agent: AgentProfile, conversation = false): MenuItem[] {
  const labels = strings.agents;
  const reset = !!agent.builtin && !builtinSpare(store, agent, workspace.machines.map(machine => machine.store), other => agentDirectory(other).snapshot?.profiles);
  return [
    ...(conversation ? [newConversationItem()] : []),
    agent.status === 'paused' ? { id: 'resume', label: labels.resume, glyph: Play } : { id: 'pause', label: labels.pause, glyph: Pause },
    reset ? { id: 'reset', label: labels.builtin.reset, glyph: RotateCcw, danger: true } : { id: 'archive', label: labels.archive, glyph: Archive, danger: true },
  ];
}

/** What the list brings to a row's menu: how it opens the bot, its settings, and its own rename field. */
export interface AgentMenuView {
  open: () => void;
  edit: () => void;
  rename: () => void;
  /** The store whose toast says why an action failed: the page on screen, which may not be the bot's machine. */
  report: Store;
}

/** Answers a pick of `agentMenuItems`' rows through the bot's own machine, since ids can collide between machines. */
export function pickAgentAction(owner: AgentsView, agent: AgentProfile, action: string, view: AgentMenuView): void {
  switch (action) {
    case 'open': view.open(); return;
    case 'edit': view.edit(); return;
    case 'rename': view.rename(); return;
    case 'pin': void saveAgent(owner, agent.id, { pinned: !agent.pinned }, view.report); return;
    case 'move': contextMenu.follow(moveItems(owner.store, agent.id), id => void moveBot(owner, agent, id, view.report)); return;
    case 'move-cancel': void cancelMove(owner, agent, view.report); return;
    case 'merge': openAgentMerge(owner.store, agent.id); return;
    case 'merge-undo': {
      const merged = statusOf(owner.snapshot, agent.id)?.merged;
      if (merged && merged.undo === null) void undoMerge(owner, agent, merged, view.report);
      return;
    }
    case 'copy': void copyBrainPath(owner, agent.id, view.report); return;
    default: pickAgentLifecycle(owner, agent, action, view.report);
  }
}

export function pickAgentLifecycle(owner: AgentsView, agent: AgentProfile, action: string, report: Store): void {
  switch (action) {
    case 'new-session': void startNewConversation(owner, agent, report); return;
    case 'pause': void saveAgent(owner, agent.id, { status: 'paused' }, report); return;
    case 'resume': void saveAgent(owner, agent.id, { status: 'active' }, report); return;
    case 'archive': void archiveAgent(owner, agent, report); return;
    case 'reset': void resetBuiltin(owner, agent); return;
  }
}

/**
 * Changes a few fields of a bot and keeps the rest as its machine last sent
 * them. The value and revision are read when the save runs, after any save
 * queued before it; a change made elsewhere in between is refused rather than
 * written over. False when refused, with the reason in `report`'s toast.
 */
export async function saveAgent(owner: AgentsView, agentId: string, change: Partial<Pick<AgentProfile, 'name' | 'status' | 'pinned'>>, report: Store): Promise<boolean> {
  try {
    await owner.save('agents.profile.save', () => {
      const latest = owner.snapshot?.profiles.find(p => p.id === agentId);
      if (!latest) throw new Error(strings.connection.unavailable);
      const { id, revision, createdAt: _created, updatedAt: _updated, ...value } = latest;
      return { id, expectedRevision: revision, value: { ...value, ...change } };
    });
    return true;
  } catch (error) {
    report.reportError(error, 'minor');
    return false;
  }
}

let nameAsked: string | null = null;

/** Rename opens a mochi's settings: its Name field takes the keyboard, its text selected, once they show. */
export function askName(agentId: string): void { nameAsked = agentId; }

/** True once for the mochi Rename was picked on, whose settings now show. */
export function takeNameAsk(agentId: string): boolean {
  if (nameAsked !== agentId) return false;
  nameAsked = null;
  return true;
}

/**
 * Archived once its name is typed, then the Undo toast an archived thread gets brings it back as it was
 * (a built-in copy goes for good: its group keeps the one it uses).
 */
async function archiveAgent(owner: AgentsView, agent: AgentProfile, report: Store): Promise<void> {
  if (!await confirmArchive(agent.name, agent.builtin ? strings.agents.builtin.spareBody : undefined)) return;
  const before = agent.status;
  if (!await saveAgent(owner, agent.id, { status: 'archived' }, report) || agent.builtin) return;
  undo.offer(fill(strings.sidebar.archivedToast, { title: agent.name }), () => saveAgent(owner, agent.id, { status: before }, report));
}

/** The bot's menu's and its row's one question before it is archived: its exact name, typed. `body` replaces the usual words. */
export function confirmArchive(name: string, body?: string): Promise<boolean> {
  const labels = strings.agents;
  return confirm.ask({
    title: fill(labels.archiveTitle, { name }),
    body: body ?? labels.archiveBody,
    confirmLabel: labels.archive,
    cancelLabel: strings.common.cancel,
    danger: true,
    requiredText: name,
    inputLabel: labels.archiveName
  });
}

/** The folder of the bot's brain (instructions, memory, skills) on its machine, which creates it if it has none yet. */
async function copyBrainPath(owner: AgentsView, agentId: string, report: Store): Promise<void> {
  try {
    const client = owner.store.client;
    if (!client) throw new Error(strings.connection.unavailable);
    const brain = await client.call('agents.brain.get', { agentId });
    await report.copy(brain.path);
  } catch (error) {
    report.reportError(error, 'minor');
  }
}
