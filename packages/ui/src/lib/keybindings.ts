/*
 * The keyboard table: the keys of every command, each maybe limited to a
 * terminal or to the rest of the app, the defaults here and the user's
 * changes from `<dataDir>/keybindings.json` through `keybindings.get`. Every key
 * handler asks this table instead of reading `event.key` itself, so a chord the
 * file moves moves everywhere at once: the handler, the palette hint, the
 * tooltip. `mod` is Ctrl on Windows and Linux, Cmd on macOS.
 */

import { KEYBINDING_COMMANDS, TERMINAL_COMMANDS, isTerminalCommand, isWheelCommand, keybindingKeys, parseChord, type Chord, type KeybindingCommand, type KeybindingContext, type KeybindingEntry, type Keybindings } from '@boite/contracts';
import { strings } from './strings';

/** What each command answers to until the file says otherwise. Null is a command with no key. */
const DEFAULT_BINDINGS: Record<KeybindingCommand, KeybindingEntry> = {
  'new-thread': 'mod+n',
  palette: 'mod+k',
  sidebar: 'mod+s',
  panel: 'mod+alt+b',
  browser: 'mod+shift+j',
  // The three workbench surfaces take the letter their launcher card shows.
  changes: 'mod+shift+c',
  files: 'mod+shift+f',
  tasks: 'mod+shift+k',
  'close-surface': 'mod+w',
  settings: 'mod+,',
  stash: 'mod+shift+s',
  'send-and-draft': 'mod+enter',
  'add-project': null,
  pin: null,
  // The desktop's key for renaming what is selected; a terminal's programs keep it.
  rename: [{ key: 'f2', when: 'outside-terminal' }],
  retitle: null,
  trace: null,
  appearance: null,
  providers: null,
  pair: null,
  'theme-dark': null,
  'theme-light': null,
  'theme-system': null,
  archive: null,
  'import-session': null,
  // Ctrl with the wheel is a pinch on a trackpad and a picture's own zoom: off until the user picks a chord.
  'zoom-wheel': null,
  terminal: 'mod+j',
  // T3 Code's, and only while a terminal has the keyboard: there they win over
  // the global chord on the same keys (`TERMINAL_COMMANDS`).
  'terminal-new': 'mod+n',
  'terminal-split': 'mod+d',
  'terminal-split-vertical': 'mod+shift+d',
  'terminal-close': 'mod+w',
  // Windows Terminal's find; the shell keeps Ctrl+F (forward a character) and Ctrl+R (its own search).
  'terminal-find': 'mod+shift+f',
  'terminal-history': 'mod+shift+h',
  // VS Code's: from one command's prompt to the next, with the shell integration.
  'terminal-previous-command': 'mod+up',
  'terminal-next-command': 'mod+down',
  // The browser's and VS Code's keys for the next and previous tab.
  'terminal-next-tab': 'mod+pagedown',
  'terminal-previous-tab': 'mod+pageup',
  // The browser's key for the tab just closed: here the thread just archived.
  'reopen-thread': 'mod+shift+t',
  'copy-answer': 'mod+alt+c',
  find: 'mod+f',
  // The message box's chips and its file chooser, from the keyboard: the model has a key, the others wait for one.
  'composer-model': 'mod+shift+m',
  'composer-effort': null,
  'composer-mode': null,
  'composer-attach': null,
  // Back to the message box from anywhere; a terminal keeps Ctrl+L, its clear screen.
  'focus-composer': [{ key: 'mod+l', when: 'outside-terminal' }],
  // The desktop's key for the next pane of a window. These moves leave a terminal's program its keys: Ctrl+J gets out first.
  'region-next': [{ key: 'f6', when: 'outside-terminal' }],
  'region-previous': [{ key: 'shift+f6', when: 'outside-terminal' }],
  // Alt alone: GNOME keeps Ctrl+Alt with an arrow for its workspaces. On a Mac the box gives up Option's caret moves.
  'thread-previous': [{ key: 'alt+up', when: 'outside-terminal' }],
  'thread-next': [{ key: 'alt+down', when: 'outside-terminal' }],
  'waiting-previous': [{ key: 'alt+shift+up', when: 'outside-terminal' }],
  'waiting-next': [{ key: 'alt+shift+down', when: 'outside-terminal' }],
  'project-previous': [{ key: 'mod+alt+pageup', when: 'outside-terminal' }],
  'project-next': [{ key: 'mod+alt+pagedown', when: 'outside-terminal' }],
  // The Nth thread of the sidebar, top to bottom as it is drawn.
  'thread-1': 'alt+1',
  'thread-2': 'alt+2',
  'thread-3': 'alt+3',
  'thread-4': 'alt+4',
  'thread-5': 'alt+5',
  'thread-6': 'alt+6',
  'thread-7': 'alt+7',
  'thread-8': 'alt+8',
  'thread-9': 'alt+9'
};

/** One key of a command, read: the file's words, the chord, and where it applies when not everywhere. */
export interface BoundKey {
  text: string;
  chord: Chord;
  when?: KeybindingContext;
}

/**
 * The resolved table: every command, its keys, and whether the file set it.
 * `text` and `chord` are the key a tooltip and the palette show: the first
 * that applies outside a terminal, none when every key is limited to one (a
 * terminal's own commands show their first). `refused` names the command
 * already holding the keys of a file key (`refusedKey`): that key is not
 * applied, and a command left with none of its file keys keeps its default.
 */
export type BindingTable = Record<KeybindingCommand, {
  text: string | null;
  chord: Chord | null;
  keys: BoundKey[];
  custom: boolean;
  refused?: KeybindingCommand;
  refusedKey?: string;
}>;

/** True on a Mac, where `mod` is Cmd and the labels say so. Read once; a test passes its own. */
export function isMac(platform: string = typeof navigator === 'undefined' ? '' : navigator.platform): boolean {
  return /mac|iphone|ipad/i.test(platform);
}

/**
 * Where a key can be reached: the app outside a terminal, a terminal ahead of
 * every other key (a terminal's own commands, a key limited to a terminal),
 * a terminal after those (a key that applies everywhere), or the wheel.
 */
type Slot = 'app' | 'terminal' | 'terminal-after' | 'wheel';

function slotsOf(id: KeybindingCommand, when: KeybindingContext | undefined): Slot[] {
  if (isWheelCommand(id)) return ['wheel'];
  if (isTerminalCommand(id) || when === 'terminal') return ['terminal'];
  if (when === 'outside-terminal') return ['app'];
  // Ctrl+J, the way back out of a terminal, is reached there ahead of the terminal's own keys.
  return id === 'terminal' ? ['app', 'terminal'] : ['app', 'terminal-after'];
}

/**
 * True when one press can reach both keys, so they may not share a chord. A
 * terminal's key shares its chord with one of the page's, as Ctrl+N does, and
 * a key outside a terminal with a key inside one, but never with Ctrl+J, the
 * way back out of the terminal. A wheel chord and a key's never meet: one is
 * turned, the other pressed.
 */
export function keysMeet(a: KeybindingCommand, aWhen: KeybindingContext | undefined, b: KeybindingCommand, bWhen: KeybindingContext | undefined): boolean {
  const slots = slotsOf(b, bWhen);
  return slotsOf(a, aWhen).some((slot) => slots.includes(slot));
}

/** One spelling per physical chord: `mod+k` and `ctrl+k` are the same keys off a Mac. */
function chordId(chord: Chord, mac: boolean): string {
  const ctrl = chord.ctrl || (chord.mod && !mac);
  const meta = chord.meta || (chord.mod && mac);
  return `${ctrl ? 'c' : ''}${meta ? 'm' : ''}${chord.alt ? 'a' : ''}${chord.shift ? 's' : ''}+${chord.key}`;
}

function parsed(text: string | null): Chord | null {
  if (text === null) return null;
  const result = parseChord(text);
  return result.ok ? result.chord : null;
}

function read(entry: KeybindingEntry | undefined): BoundKey[] {
  return keybindingKeys(entry).flatMap(({ key, when }) => {
    const chord = parsed(key);
    if (chord === null) return [];
    return [when === undefined ? { text: key, chord } : { text: key, chord, when }];
  });
}

/**
 * The command, other than `id`, whose key the same press reaches where this
 * one would apply, or undefined while the chord is free there. The table's
 * own rule, so the Keyboard page asks before it writes what this would refuse.
 */
export function keyHolder(table: Partial<BindingTable>, id: KeybindingCommand, chord: Chord, when: KeybindingContext | undefined, mac: boolean = isMac()): KeybindingCommand | undefined {
  return KEYBINDING_COMMANDS.find(other => other !== id && (table[other]?.keys.some(key => pressReaches(id, chord, when, other, key, mac)) ?? false));
}

/** True when one press reaches this chord of `id`, applying `when`, and that key of `other`: the same keys, in places that meet. */
export function pressReaches(id: KeybindingCommand, chord: Chord, when: KeybindingContext | undefined, other: KeybindingCommand, key: BoundKey, mac: boolean = isMac()): boolean {
  return chordId(chord, mac) === chordId(key.chord, mac) && keysMeet(id, when, other, key.when);
}

/** True when these keys are the command's defaults, in order and each where it works: its entry can go. */
export function isDefaultKeys(id: KeybindingCommand, keys: readonly { key: string; when?: KeybindingContext }[], mac: boolean = isMac()): boolean {
  const defaults = read(DEFAULT_BINDINGS[id]);
  return keys.length === defaults.length && keys.every((key, at) => {
    const chord = parsed(key.key), own = defaults[at];
    return chord !== null && own !== undefined && key.when === own.when && chordId(chord, mac) === chordId(own.chord, mac);
  });
}

function row(id: KeybindingCommand, keys: BoundKey[], custom: boolean, refused?: { refused: KeybindingCommand; refusedKey: string }): BindingTable[KeybindingCommand] {
  const shown = isTerminalCommand(id) ? keys[0] : keys.find(key => key.when !== 'terminal');
  return { text: shown?.text ?? null, chord: shown?.chord ?? null, keys, custom, ...refused };
}

/**
 * The defaults with the file's entries over them. A chord the core already
 * refused never reaches here. A key another command already answers to where
 * it would apply, by default or by an earlier entry, is refused rather than
 * left to shadow it: only one of the two could ever run.
 */
export function resolveBindings(overrides: Keybindings['bindings'], mac: boolean = isMac()): BindingTable {
  const table = {} as BindingTable;
  const custom = (id: KeybindingCommand) => Object.prototype.hasOwnProperty.call(overrides, id);
  for (const id of KEYBINDING_COMMANDS) {
    if (!custom(id)) table[id] = row(id, read(DEFAULT_BINDINGS[id]), false);
  }
  for (const id of KEYBINDING_COMMANDS) {
    if (!custom(id)) continue;
    const kept: BoundKey[] = [];
    let refused: { refused: KeybindingCommand; refusedKey: string } | undefined;
    for (const key of read(overrides[id])) {
      const other = keyHolder(table, id, key.chord, key.when, mac);
      if (other === undefined) kept.push(key);
      else refused ??= { refused: other, refusedKey: key.text };
    }
    // Every key of the entry taken: the command keeps its default where that is free, so it still runs.
    if (kept.length === 0 && refused !== undefined) kept.push(...read(DEFAULT_BINDINGS[id]).filter(key => keyHolder(table, id, key.chord, key.when, mac) === undefined));
    table[id] = row(id, kept, true, refused);
  }
  return table;
}

type Modifiers = Pick<KeyboardEvent, 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>;

/** True while exactly the chord's modifiers are down, no more. */
export function holdsModifiers(event: Modifiers, chord: Chord, mac: boolean = isMac()): boolean {
  const ctrl = chord.ctrl || (chord.mod && !mac);
  const meta = chord.meta || (chord.mod && mac);
  return event.ctrlKey === ctrl && event.metaKey === meta && event.altKey === chord.alt && event.shiftKey === chord.shift;
}

/** True while this keydown is exactly this chord: the same modifiers, no more, and the key. A wheel chord is no key's. */
export function matchesChord(event: KeyboardEvent, chord: Chord, mac: boolean = isMac()): boolean {
  if (chord.key === 'wheel' || !holdsModifiers(event, chord, mac)) return false;
  if (event.key.toLowerCase() === chord.key) return true;
  // A digit is its key cap, not the character: on a French layout the key
  // marked 1 reports `&` unless Shift is down.
  return /^[0-9]$/.test(chord.key) && event.code === `Digit${chord.key}`;
}

/** True when this turn of the wheel is exactly this wheel chord: its modifiers, no more. */
export function matchesWheel(event: Modifiers, chord: Chord, mac: boolean = isMac()): boolean {
  return chord.key === 'wheel' && holdsModifiers(event, chord, mac);
}

export { TERMINAL_COMMANDS };

/** Where a key was pressed: the page at large, or a terminal's screen. */
export type KeyScope = 'app' | 'terminal';

/**
 * The first command one of whose keys this keydown is, or null when the key
 * belongs to no one. In a terminal the keys that apply there only come first:
 * the terminal's own commands and the keys limited to a terminal; a key
 * limited to outside a terminal is left to the shell there.
 */
export function commandForKey(table: BindingTable, event: KeyboardEvent, mac: boolean = isMac(), scope: KeyScope = 'app'): KeybindingCommand | null {
  return reached(table, event, mac, scope)[0]?.id ?? null;
}

/** Every command this keydown reaches in that scope, the one that wins first, and whether it is reached ahead of the keys that work everywhere. */
function reached(table: BindingTable, event: KeyboardEvent, mac: boolean, scope: KeyScope): { id: KeybindingCommand; ahead: boolean }[] {
  if (event.isComposing) return [];
  const passes: Slot[] = scope === 'terminal' ? ['terminal', 'terminal-after'] : ['app'];
  return passes.flatMap(slot => KEYBINDING_COMMANDS
    .filter(id => table[id].keys.some(key => slotsOf(id, key.when).includes(slot) && matchesChord(event, key.chord, mac)))
    .map(id => ({ id, ahead: slot === 'terminal' })));
}

/**
 * A keydown on a terminal's screen, split the way the terminal answers it:
 * `own`, the terminal's own command it is (a new shell, a split), and `page`,
 * the first other command it reaches there, which the page runs. `ahead`: the
 * page's command is reached by a key that works in a terminal only (or by
 * `terminal`, the way back out), so it answers ahead of the shell as the
 * terminal's own do. A key limited to outside a terminal reaches nothing here.
 */
export function terminalKey(table: BindingTable, event: KeyboardEvent, mac: boolean = isMac()): { own: KeybindingCommand | null; page: KeybindingCommand | null; ahead: boolean } {
  const all = reached(table, event, mac, 'terminal');
  const first = all[0];
  const page = all.find(entry => !isTerminalCommand(entry.id));
  return { own: first !== undefined && isTerminalCommand(first.id) ? first.id : null, page: page?.id ?? null, ahead: page?.ahead ?? false };
}

/** True when a keydown was pressed on a terminal's screen, whose text box sits in xterm's `.xterm` element. */
export function pressedInTerminal(event: Event): boolean {
  return event.target instanceof Element && event.target.closest('.xterm') !== null;
}

const KEY_LABELS: Record<string, string> = {
  tab: 'Tab',
  backspace: 'Backspace',
  delete: 'Del',
  insert: 'Ins',
  home: 'Home',
  end: 'End',
  pageup: 'PgUp',
  pagedown: 'PgDn',
  arrowup: 'Up',
  arrowdown: 'Down',
  arrowleft: 'Left',
  arrowright: 'Right'
};

/** Display a single key as it appears in a shortcut. */
export function keyCap(key: string): string {
  const normalized = key.toLowerCase();
  if (normalized === 'escape') return strings.keyboard.escapeKey;
  if (normalized === 'enter') return strings.keyboard.enterKey;
  if (normalized === ' ') return strings.keyboard.spaceKey;
  if (normalized === 'wheel') return strings.keyboard.wheelKey;
  return KEY_LABELS[normalized] ?? normalized.toUpperCase();
}

/** `['Ctrl', 'Shift', 'K']`: one entry per key cap, what the Keyboard page draws. */
export function chordParts(chord: Chord, mac: boolean = isMac()): string[] {
  const parts: string[] = [];
  if (chord.ctrl || (chord.mod && !mac)) parts.push('Ctrl');
  if (chord.alt) parts.push(mac ? 'Option' : 'Alt');
  if (chord.shift) parts.push('Shift');
  if (chord.meta || (chord.mod && mac)) parts.push(mac ? 'Cmd' : 'Win');
  parts.push(keyCap(chord.key));
  return parts;
}

/** `Ctrl+Shift+K`, or `Cmd+Shift+K` on a Mac: what a tooltip and a palette row show. */
export function chordLabel(chord: Chord, mac: boolean = isMac()): string {
  return chordParts(chord, mac).join('+');
}

/** The file's name for a key `KeyboardEvent.key` reports, where the two differ. */
const FILE_KEYS: Record<string, string> = {
  ' ': 'space',
  '+': 'plus',
  arrowup: 'up',
  arrowdown: 'down',
  arrowleft: 'left',
  arrowright: 'right'
};

const MODIFIER_KEYS = new Set(['control', 'shift', 'alt', 'meta', 'os', 'altgraph', 'capslock', 'numlock', 'fn']);

/**
 * The chord a keydown spells, in the file's words (`mod+shift+k`), or null
 * while only modifiers are held or the key has no name. The platform's own
 * modifier becomes `mod`, so a chord set on Windows means Cmd on a Mac.
 * Whether it is a legal chord is `parseChord`'s call, not this one's.
 */
export function chordFromEvent(event: KeyboardEvent, mac: boolean = isMac()): string | null {
  const key = event.key.toLowerCase();
  if (MODIFIER_KEYS.has(key) || key === 'dead' || key === 'unidentified' || key === 'process' || key === '') return null;
  return [...modifierNames(event, mac), FILE_KEYS[key] ?? key].join('+');
}

/** The chord a turn of the wheel spells with the modifiers held: `mod+wheel`, or a bare `wheel` for `parseChord` to refuse. */
export function chordFromWheel(event: Modifiers, mac: boolean = isMac()): string {
  return [...modifierNames(event, mac), 'wheel'].join('+');
}

function modifierNames(event: Modifiers, mac: boolean): string[] {
  const parts: string[] = [];
  if (mac ? event.metaKey : event.ctrlKey) parts.push('mod');
  if (mac && event.ctrlKey) parts.push('ctrl');
  if (event.altKey) parts.push('alt');
  if (event.shiftKey) parts.push('shift');
  if (!mac && event.metaKey) parts.push('meta');
  return parts;
}

/** The Keyboard page's sections. Every command sits in exactly one; a test holds that. */
export const COMMAND_GROUPS: { id: 'general' | 'surfaces' | 'terminal' | 'thread' | 'jump' | 'theme'; commands: KeybindingCommand[] }[] = [
  { id: 'general', commands: ['new-thread', 'palette', 'focus-composer', 'region-next', 'region-previous', 'sidebar', 'panel', 'settings', 'providers', 'appearance', 'add-project', 'pair', 'import-session', 'zoom-wheel'] },
  { id: 'surfaces', commands: ['terminal', 'browser', 'changes', 'files', 'tasks', 'trace', 'close-surface'] },
  { id: 'terminal', commands: ['terminal-new', 'terminal-split', 'terminal-split-vertical', 'terminal-close', 'terminal-find', 'terminal-history', 'terminal-previous-command', 'terminal-next-command', 'terminal-next-tab', 'terminal-previous-tab'] },
  { id: 'thread', commands: ['send-and-draft', 'stash', 'pin', 'rename', 'retitle', 'archive', 'reopen-thread', 'copy-answer', 'find', 'composer-model', 'composer-effort', 'composer-mode', 'composer-attach'] },
  { id: 'jump', commands: ['thread-previous', 'thread-next', 'waiting-previous', 'waiting-next', 'project-previous', 'project-next', 'thread-1', 'thread-2', 'thread-3', 'thread-4', 'thread-5', 'thread-6', 'thread-7', 'thread-8', 'thread-9'] },
  { id: 'theme', commands: ['theme-dark', 'theme-light', 'theme-system'] }
];
