/**
 * What the composer's two menus list and how their keys behave. The slash menu
 * opens on `/` at the start of an empty box; the mention menu on `@` at the
 * start of a word, wherever the caret is. The component owns the state (the
 * dismissals, the row the keyboard is on, the page in flight); these are the
 * pure pieces it derives from.
 */
import { insertMention } from './incidents';
import type { AgentCommand, PreviewReference } from '@boite/contracts';
import { AGENT_PREFIX, isAgentCommand } from './commands.svelte';
import { speedControl } from './model-speeds';
import type { PaletteItem } from './palette';
import type { Choice, Store } from './store.svelte';
import { strings } from './strings';

export { redoableUndo, undoablePrompt } from './undo-turn';

/** A command the composer runs itself: the testid of the chip whose menu it opens, and its line. */
export type ChipCommand = { testid: string; description: string };
/** The three commands the composer runs itself: each one opens a chip's menu. Read as the composer mounts, in the language of the moment. */
export function chipCommands(): Record<string, ChipCommand> {
  return {
    model: { testid: 'composer-picker', description: strings.slash.model },
    effort: { testid: 'composer-effort', description: strings.slash.effort },
    mode: { testid: 'composer-mode', description: strings.slash.mode }
  };
}
/** Those whose chip is there: a model with neither levels nor speeds has none for its effort. */
export function shownChips(chips: Record<string, ChipCommand>, store: Store, choice: Choice | null): Record<string, ChipCommand> {
  const { effort: _, ...others } = chips;
  const models = choice ? store.modelsOf(choice.providerId, choice.accountId) : [];
  return store.modelOf(choice)?.effort?.levels.length || speedControl(models, choice).speeds.length ? chips : others;
}
export const SKILL_PREFIX = 'skill:';
/** Boite's own prompt commands. */
const PROMPT_COMMANDS = ['goal', 'loop', 'btw'];
/** The row that starts a command run on the machine: it writes the `!` the box reads (`lib/user-run.ts`). */
export const RUN_ITEM = 'shell-run';

/** Prompt rows insert their token; control rows return null to open their picker. */
export function slashCompletion(item: PaletteItem): string | null {
  if (item.id.startsWith(SKILL_PREFIX)) return `${item.label} `;
  if (isAgentCommand(item)) return `/${item.id.slice(AGENT_PREFIX.length)} `;
  if (item.id === RUN_ITEM) return '!';
  return PROMPT_COMMANDS.includes(item.id) ? `${item.label} ` : null;
}

/** Global manual skills are prompt text, with native and Boite commands taking name collisions. */
export function skillSlashItems(skills: AgentCommand[], commands: AgentCommand[], reserved: readonly string[] = []): PaletteItem[] {
  const seen = new Set([...commands.map(command => command.name), ...PROMPT_COMMANDS, ...reserved]);
  return skills.filter(skill => {
    if (!skill.name || /\s/.test(skill.name) || seen.has(skill.name)) return false;
    seen.add(skill.name);
    return true;
  }).map(skill => ({ id: `${SKILL_PREFIX}${skill.name}`, kind: 'command', label: `/${skill.name}`, description: skill.description ?? undefined }));
}

/** What was typed after the slash, or null while the box is not a bare `/word`. */
export function slashQueryOf(text: string): string | null {
  const match = /^\/(\S*)$/.exec(text);
  return match ? (match[1] ?? '') : null;
}

/** The word being typed after an `@`, or null while the caret is not on one. */
export function mentionQueryOf(text: string, caret: number, previewReferences: PreviewReference[]): string | null {
  if (previewReferences.some(reference => reference.mention && caret > reference.mention.start && caret <= reference.mention.end)) return null;
  const match = /(?:^|\s)@([^\s@]*)$/.exec(text.slice(0, caret));
  return match ? (match[1] ?? '') : null;
}

/** The agent's own, in the order it reported them. Never on a draft: there is no agent yet. */
export function agentSlashItems(commands: AgentCommand[]): PaletteItem[] {
  return commands.filter((command) => !PROMPT_COMMANDS.includes(command.name)).map((command) => ({
    id: `${AGENT_PREFIX}${command.name}`,
    kind: 'command' as const,
    label: `/${command.name}`,
    hint: command.hint ?? undefined,
    description: command.description ?? undefined
  }));
}

/**
 * `/undo` or `/redo` typed alone, when the agent offers no command of that
 * name: the composer runs it, and it says there is nothing to take back or put
 * back instead of reaching the agent as words.
 */
export function ownSlashCommand(prompt: string, pictures: number, agentItems: PaletteItem[]): 'undo' | 'redo' | null {
  const own = pictures ? null : /^\/(undo|redo)$/.exec(prompt.trim())?.[1] as 'undo' | 'redo' | undefined;
  return own && !agentItems.some(item => item.label === `/${own}`) ? own : null;
}

/**
 * Only actions for the current prompt. Application navigation stays in the
 * command palette rather than competing with the agent's slash commands.
 */
/**
 * `keyOf` names the key of a chip's command, printed at the row's end when it
 * has one. `undo`: the thread has a last exchange `/undo` can take back;
 * `redo`: an exchange `/undo` took back that `/redo` can put back; `runs`
 * adds the `!` row where the box can run a command.
 */
export function boiteSlashItems(chips: Record<string, ChipCommand>, sideQuestions = false, keyOf: (name: string) => string | null = () => null, { undo = false, redo = false, runs = false }: { undo?: boolean; redo?: boolean; runs?: boolean } = {}): PaletteItem[] {
  return [
    ...(sideQuestions ? [{ id: 'btw', kind: 'command' as const, label: '/btw', hint: '<question>', description: strings.btw.description }] : []),
    ...(redo ? [{ id: 'redo', kind: 'command' as const, label: '/redo', description: strings.composer.redoDescription }] : []),
    ...(undo ? [{ id: 'undo', kind: 'command' as const, label: '/undo', description: strings.composer.undoDescription }] : []),
    ...(runs ? [{ id: RUN_ITEM, kind: 'command' as const, label: '!', hint: strings.terminal.run.hint, keywords: strings.terminal.run.keywords, description: strings.terminal.run.menu }] : []),
    { id: 'goal', kind: 'command', label: '/goal', description: strings.activity.goalDescription },
    { id: 'loop', kind: 'command', label: '/loop', description: strings.activity.loopDescription },
    ...Object.entries(chips).map(([name, chip]) => ({
      id: name,
      kind: 'command' as const,
      label: `/${name}`,
      ...(keyOf(name) ? { keys: keyOf(name)! } : {}),
      description: chip.description
    }))
  ];
}

/** A page of project files as mention rows: the file name, its directory under it. */
export function mentionRows(files: string[]): PaletteItem[] {
  return files.map((path) => {
    const cut = path.lastIndexOf('/');
    return {
      id: path,
      kind: 'command' as const,
      label: cut < 0 ? path : path.slice(cut + 1),
      description: cut < 0 ? undefined : path.slice(0, cut)
    };
  });
}

/**
 * The keys of an open menu. True when the key was the menu's: Escape shuts it
 * on the text as typed, Enter and Tab take the row, the arrows move.
 */
export function listKey(
  event: KeyboardEvent,
  items: PaletteItem[],
  at: number,
  move: (index: number) => void,
  dismiss: () => void,
  pick: (item: PaletteItem) => void
): boolean {
  if (event.key === 'Escape') {
    dismiss();
    return true;
  }
  if (event.key === 'Enter' || event.key === 'Tab') {
    const item = items[at];
    if (!item) return false;
    pick(item);
    return true;
  }
  if (items.length === 0) return false;
  if (event.key === 'ArrowDown') move((at + 1) % items.length);
  else if (event.key === 'ArrowUp') move((at - 1 + items.length) % items.length);
  else return false;
  return true;
}

/** Replace just the word under the caret. Preserve the selection and text after it. */
export function insertComposerReference(text: string, caret: number, sigil: '@' | '!', id: string) {
  const start = text.lastIndexOf(sigil, caret - 1);
  if (start < 0) return null;
  if (sigil === '!') return insertMention(text, start, caret, Number(id));
  const prefix = text.slice(0, start) + '@' + id + ' ';
  return { text: prefix + text.slice(caret), caret: prefix.length };
}

/** The first open menu owns the keystroke. */
export function routeListKey(event: KeyboardEvent, ...menus: Array<{
  open: boolean;
  items: PaletteItem[];
  at: number;
  move: (at: number) => void;
  dismiss: () => void;
  pick: (item: PaletteItem) => void;
}>): boolean {
  const menu = menus.find(m => m.open);
  return !!menu && listKey(event, menu.items, menu.at, menu.move, menu.dismiss, menu.pick);
}
