// ---------------------------------------------------------------------------
// Keybindings: one file in the data directory, read by the core, applied by
// every client. The defaults are the UI's; the file only says what differs.
// ---------------------------------------------------------------------------

/** Every command a chord can be bound to. The UI owns the default chord of each. */
export const KEYBINDING_COMMANDS = [
  'new-thread',
  'palette',
  'sidebar',
  'panel',
  'browser',
  'changes',
  'files',
  'tasks',
  'close-surface',
  'settings',
  'stash',
  'send-and-draft',
  'add-project',
  'pin',
  'rename',
  'retitle',
  'trace',
  'appearance',
  'providers',
  'pair',
  'theme-dark',
  'theme-light',
  'theme-system',
  'archive',
  'import-session',
  'zoom-wheel',
  'terminal',
  'terminal-new',
  'terminal-split',
  'terminal-split-vertical',
  'terminal-close',
  'terminal-find',
  'terminal-history',
  'terminal-previous-command',
  'terminal-next-command',
  'terminal-next-tab',
  'terminal-previous-tab',
  'reopen-thread',
  'copy-answer',
  'find',
  'composer-model',
  'composer-effort',
  'composer-mode',
  'composer-attach',
  'focus-composer',
  'region-next',
  'region-previous',
  'thread-previous',
  'thread-next',
  'waiting-previous',
  'waiting-next',
  'project-previous',
  'project-next',
  'thread-1',
  'thread-2',
  'thread-3',
  'thread-4',
  'thread-5',
  'thread-6',
  'thread-7',
  'thread-8',
  'thread-9',
] as const;
export type KeybindingCommand = (typeof KEYBINDING_COMMANDS)[number];

/**
 * The commands a turn of the mouse wheel runs rather than a key: their chord
 * ends on `wheel` (`mod+wheel`), and no other command's may.
 */
export const WHEEL_COMMANDS: readonly KeybindingCommand[] = ['zoom-wheel'];

export function isWheelCommand(command: KeybindingCommand): boolean {
  return WHEEL_COMMANDS.includes(command);
}

/**
 * The commands a key reaches only while a terminal has the keyboard, and ahead
 * of every other there: Ctrl+N opens a shell in a terminal and a thread
 * elsewhere. Their keys never take a `when`, since they apply nowhere else.
 */
export const TERMINAL_COMMANDS: readonly KeybindingCommand[] = [
  'terminal-new',
  'terminal-split',
  'terminal-split-vertical',
  'terminal-close',
  'terminal-find',
  'terminal-history',
  'terminal-previous-command',
  'terminal-next-command',
  'terminal-next-tab',
  'terminal-previous-tab',
];

export function isTerminalCommand(command: KeybindingCommand): boolean {
  return TERMINAL_COMMANDS.includes(command);
}

/**
 * Where one key of a command applies when not everywhere: `terminal`, only
 * while a terminal has the keyboard (and there ahead of the keys that apply
 * everywhere), or `outside-terminal`, everywhere but there, so the shell gets
 * the key.
 */
export const KEYBINDING_CONTEXTS = ['terminal', 'outside-terminal'] as const;
export type KeybindingContext = (typeof KEYBINDING_CONTEXTS)[number];

/** One key of a command: its chord and, when limited, where it applies. */
export interface KeyBinding {
  key: string;
  when?: KeybindingContext;
}

/**
 * What the file holds for one command: one chord, null for no key, or a list
 * of keys, each a chord or `{ "key": chord, "when": context }`. The core hands
 * an entry back in its shortest form: one key that applies everywhere is a
 * plain chord, an empty list is null.
 */
export type KeybindingEntry = string | null | (string | KeyBinding)[];

/** Every key an entry names, in its order; none for null or an entry the file does not name. */
export function keybindingKeys(entry: KeybindingEntry | undefined): KeyBinding[] {
  if (entry === undefined || entry === null) return [];
  if (typeof entry === 'string') return [{ key: entry }];
  return entry.map((item) => (typeof item === 'string' ? { key: item } : item.when === undefined ? { key: item.key } : { key: item.key, when: item.when }));
}

/** True when two entries name the same keys in the same places, whatever form each is written in. */
export function sameKeybindingEntry(a: KeybindingEntry | undefined, b: KeybindingEntry | undefined): boolean {
  if (a === undefined || b === undefined) return a === b;
  return JSON.stringify(keybindingKeys(a)) === JSON.stringify(keybindingKeys(b));
}

/**
 * Reads one entry of the file, or one `keybindings.set` asks for, into its
 * shortest form, or names what is wrong with it: a chord that does not parse
 * or fit the command, a context Boite does not know, a `when` on a command
 * that already applies in one place only (a terminal's, the wheel's), the
 * same key twice, or more than one wheel chord. The core, the Keyboard page
 * and the fake all ask this one.
 */
export function parseKeybindingEntry(command: KeybindingCommand, value: unknown): { ok: true; entry: KeybindingEntry } | { ok: false; reason: string } {
  if (value === null) return { ok: true, entry: null };
  if (typeof value === 'string') {
    const parsed = parseChordFor(command, value);
    return parsed.ok ? { ok: true, entry: value.trim().toLowerCase() } : parsed;
  }
  if (!Array.isArray(value)) {
    return { ok: false, reason: 'expected a chord string like mod+shift+k, a list of chords, or null to unbind it' };
  }
  const keys: KeyBinding[] = [];
  for (const [index, item] of value.entries()) {
    const at = `key ${index + 1}`;
    let text: unknown = item;
    let when: unknown;
    if (typeof item === 'object' && item !== null && !Array.isArray(item)) {
      const extra = Object.keys(item).find((field) => field !== 'key' && field !== 'when');
      if (extra !== undefined) return { ok: false, reason: `${at} has "${extra}", which is not a field of a key (key, when)` };
      ({ key: text, when } = item as { key?: unknown; when?: unknown });
    }
    if (typeof text !== 'string') return { ok: false, reason: `${at} must be a chord string like mod+shift+k, or {"key": "mod+shift+k", "when": "terminal"}` };
    const parsed = parseChordFor(command, text);
    if (!parsed.ok) return { ok: false, reason: `${at}: ${parsed.reason}` };
    const key: KeyBinding = { key: text.trim().toLowerCase() };
    if (when !== undefined) {
      if (typeof when !== 'string' || !(KEYBINDING_CONTEXTS as readonly string[]).includes(when)) {
        return { ok: false, reason: `${at} has "when": ${JSON.stringify(when)}, expected ${KEYBINDING_CONTEXTS.map((context) => `"${context}"`).join(' or ')}` };
      }
      if (isTerminalCommand(command) || isWheelCommand(command)) {
        return { ok: false, reason: `${at} has "when", and ${command} already applies ${isWheelCommand(command) ? 'to the wheel' : 'in a terminal'} only` };
      }
      key.when = when as KeybindingContext;
    }
    if (keys.some((other) => other.key === key.key && other.when === key.when)) return { ok: false, reason: `${at} repeats "${key.key}"` };
    keys.push(key);
  }
  if (isWheelCommand(command) && keys.length > 1) return { ok: false, reason: `${command} takes one wheel chord, not ${keys.length}` };
  if (keys.length === 0) return { ok: true, entry: null };
  const [only] = keys;
  if (keys.length === 1 && only !== undefined && only.when === undefined) return { ok: true, entry: only.key };
  return { ok: true, entry: keys.map((key) => (key.when === undefined ? key.key : key)) };
}

/** What `<dataDir>/keybindings.json` says, as the core last read it. */
export interface Keybindings {
  /** The file itself, which may not exist yet. */
  path: string;
  /**
   * Command id to its keys: a chord, `mod+shift+k` style, a list of keys each
   * maybe limited to a context, or null to leave the command with no key. Only
   * the entries the file names, each in its shortest form; the rest keep their
   * default.
   */
  bindings: Partial<Record<KeybindingCommand, KeybindingEntry>>;
  /**
   * Every line of the file the core could not take, each naming the file, the
   * entry and what was expected. A file that is not JSON is one error and no
   * binding at all.
   */
  errors: string[];
}

/** A chord parsed: which modifiers it holds and the key that ends it. */
export interface Chord {
  /** The platform's primary modifier: Ctrl on Windows and Linux, Cmd on macOS. */
  mod: boolean;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  /**
   * The key as `KeyboardEvent.key` reports it, lowercased: `k`, `,`, `enter`,
   * `arrowup`, `f5`. Or `wheel`, the mouse wheel, which no key reports.
   */
  key: string;
}

const CHORD_MODIFIERS: Record<string, keyof Omit<Chord, 'key'>> = {
  mod: 'mod',
  ctrl: 'ctrl',
  control: 'ctrl',
  alt: 'alt',
  option: 'alt',
  shift: 'shift',
  meta: 'meta',
  cmd: 'meta',
  command: 'meta',
  win: 'meta',
};

/** The named keys a chord may end with, and what `KeyboardEvent.key` says for each. */
const CHORD_KEYS: Record<string, string> = {
  enter: 'enter',
  return: 'enter',
  escape: 'escape',
  esc: 'escape',
  tab: 'tab',
  space: ' ',
  backspace: 'backspace',
  delete: 'delete',
  del: 'delete',
  insert: 'insert',
  home: 'home',
  end: 'end',
  pageup: 'pageup',
  pagedown: 'pagedown',
  up: 'arrowup',
  down: 'arrowdown',
  left: 'arrowleft',
  right: 'arrowright',
  comma: ',',
  period: '.',
  slash: '/',
  backslash: '\\',
  minus: '-',
  equal: '=',
  plus: '+',
  backquote: '`',
  bracketleft: '[',
  bracketright: ']',
  semicolon: ';',
  quote: "'",
};

/**
 * Reads a chord such as `mod+shift+k`, `ctrl+alt+b`, `mod+,`, `f5` or
 * `alt+wheel`. A chord needs `mod`, `ctrl`, `alt` or `meta` unless its key is
 * a function key: a bare letter, or Shift alone, is typing, and a bare wheel,
 * or Shift alone with it, is scrolling. The refusal names what was wrong.
 * Which commands a wheel chord fits is `parseChordFor`'s call.
 */
export function parseChord(text: string): { ok: true; chord: Chord } | { ok: false; reason: string } {
  const parts = text.split('+').map((part) => part.trim().toLowerCase());
  // `mod++` is Mod and the plus key: the empty part between the two signs marks it.
  const plusAt = parts.indexOf('', 1);
  if (plusAt !== -1 && plusAt === parts.length - 2 && parts[parts.length - 1] === '') parts.splice(plusAt, 2, 'plus');
  const chord: Chord = { mod: false, ctrl: false, alt: false, shift: false, meta: false, key: '' };
  for (const [index, part] of parts.entries()) {
    const last = index === parts.length - 1;
    const modifier = CHORD_MODIFIERS[part];
    if (modifier !== undefined && !last) {
      if (chord[modifier]) return { ok: false, reason: `"${text}" names ${part} twice` };
      chord[modifier] = true;
      continue;
    }
    if (!last) return { ok: false, reason: `"${text}" has "${part}" where a modifier was expected (mod, ctrl, alt, shift, meta)` };
    if (part === '') return { ok: false, reason: `"${text}" names no key` };
    if (modifier !== undefined) return { ok: false, reason: `"${text}" ends on a modifier and names no key` };
    const named = CHORD_KEYS[part];
    if (named !== undefined) chord.key = named;
    else if (part === 'wheel') chord.key = 'wheel';
    else if (/^f([1-9]|1[0-9]|2[0-4])$/.test(part)) chord.key = part;
    else if ([...part].length === 1) chord.key = part;
    else return { ok: false, reason: `"${text}" has an unknown key "${part}" (a character, enter, escape, tab, space, up, down, left, right, home, end, pageup, pagedown, backspace, delete or f1 to f24)` };
  }
  const isFunctionKey = /^f\d+$/.test(chord.key);
  if (chord.key === 'wheel' && !chord.mod && !chord.ctrl && !chord.alt && !chord.meta) {
    return { ok: false, reason: `"${text}" has no modifier: the wheel needs mod, ctrl, alt or meta with it, or it only scrolls` };
  }
  if (!chord.mod && !chord.ctrl && !chord.alt && !chord.meta && !isFunctionKey) {
    return { ok: false, reason: `"${text}" has no modifier: a chord needs mod, ctrl, alt or meta before its key` };
  }
  return { ok: true, chord };
}

/**
 * The chords the desktop app keeps for itself, whatever the file says: Ctrl+Q
 * (Cmd+Q) quits when held, Ctrl with =, +, - or 0 sizes the interface. Shift
 * does not free a zoom key, since `+` is Shift+= on many keyboards.
 */
export function reservedChord(chord: Chord): 'quit' | 'zoom' | null {
  if (!(chord.mod || chord.ctrl || chord.meta) || chord.alt) return null;
  if (chord.key === 'q' && !chord.shift) return 'quit';
  return ['=', '+', '-', '_', '0'].includes(chord.key) ? 'zoom' : null;
}

/**
 * `parseChord`, and the chord fits the command: a wheel command takes a wheel
 * chord and nothing else, a key's command never the wheel. The core, the
 * Keyboard page and the fake all ask this one.
 */
export function parseChordFor(command: KeybindingCommand, text: string): ReturnType<typeof parseChord> {
  const parsed = parseChord(text);
  if (!parsed.ok) return parsed;
  const reserved = reservedChord(parsed.chord);
  if (reserved !== null) {
    return { ok: false, reason: `"${text}" is the desktop app's own ${reserved === 'quit' ? 'quit key' : 'zoom key'} and cannot be given to a command` };
  }
  const wheel = parsed.chord.key === 'wheel';
  if (isWheelCommand(command) && !wheel) {
    return { ok: false, reason: `"${text}" is a key, and ${command} runs on the wheel: give it a chord ending on wheel, like mod+wheel` };
  }
  if (!isWheelCommand(command) && wheel) {
    return { ok: false, reason: `"${text}" is the wheel, which only ${WHEEL_COMMANDS.join(', ')} takes: ${command} needs a key` };
  }
  return parsed;
}

export interface KeybindingsRpcMethods {
  /** The keybindings file as last read: the path, the entries it names, and what it got wrong. */
  'keybindings.get': { params: Record<string, never>; result: Keybindings };
  /**
   * Writes one entry of the keybindings file: a chord, `mod+shift+k` style, a
   * list of keys (`["mod+k", {"key": "mod+shift+k", "when": "terminal"}]`), or
   * null to leave the command with no key. The other entries stay as written.
   * A file that is not JSON is refused rather than overwritten. A core older
   * than lists takes a single chord only.
   */
  'keybindings.set': { params: { command: KeybindingCommand; chord: KeybindingEntry }; result: Keybindings };
  /** Takes entries out of the file so they fall back to the default: one command, or every one when omitted. */
  'keybindings.reset': { params: { command?: KeybindingCommand }; result: Keybindings };
}

export interface KeybindingsRpcEvents {
  /** The keybindings file changed on disk and was read again; the whole result, as `keybindings.get` would answer. */
  'keybindings.updated': Keybindings;
}
