import { KEYBINDING_COMMANDS, type KeybindingCommand } from '@boite/contracts';
import { isMac, keyCap } from './keybindings';
import { fill, strings } from './strings';

/**
 * Why the core left a line of `keybindings.json` out, read back from the line
 * it wrote (`core/src/keybindings.ts`, `parseChord` in contracts): those lines
 * are English and name the file, so the Keyboard page says the same in the
 * app's language, with the command and the keys the file asked for.
 */
export type KeybindingProblemKind =
  | 'modifier'
  | 'wheel-modifier'
  | 'wheel-only'
  | 'key-only'
  | 'twice'
  | 'misplaced'
  | 'no-key'
  | 'unknown-key'
  | 'unknown-command'
  | 'not-chord'
  | 'not-json'
  | 'not-object'
  | 'unreadable'
  | 'other';

export interface KeybindingProblem {
  kind: KeybindingProblemKind;
  /** The command the line names, when Boite has it: the one a new shortcut can be recorded for. */
  command: KeybindingCommand | null;
  /** The keys the file asked for, one cap each (`['T']`), or null when the line names none. */
  keys: string[] | null;
  /** The reason in the app's language. */
  reason: string;
  /** The core's own line, kept for the file's owner. */
  raw: string;
}

const COMMANDS = new Set<string>(KEYBINDING_COMMANDS);
const FILE = String.raw`keybindings\.json: `;

/** What follows a chord in a refusal, each with its kind: the order matters, the wheel's before the key's. */
const CHORD_REASONS: [RegExp, KeybindingProblemKind][] = [
  [/^has no modifier: the wheel/, 'wheel-modifier'],
  [/^has no modifier/, 'modifier'],
  [/^names \S+ twice$/, 'twice'],
  [/^has ".*" where a modifier was expected/, 'misplaced'],
  [/^(names no key|ends on a modifier)/, 'no-key'],
  [/^has an unknown key/, 'unknown-key'],
  [/^is a key, and /, 'wheel-only'],
  [/^is the wheel, /, 'key-only']
];

/** The file's words for a chord's keys as the page draws them: `mod+shift+k` is Ctrl, Shift, K. */
export function refusedKeys(text: string, mac: boolean = isMac()): string[] | null {
  const parts = text.split('+').map((part) => part.trim().toLowerCase());
  if (parts.at(-1) === '' && parts.at(-2) === '') parts.splice(-2, 2, '+');
  const names: Record<string, string> = {
    mod: mac ? 'Cmd' : 'Ctrl', ctrl: 'Ctrl', control: 'Ctrl',
    alt: mac ? 'Option' : 'Alt', option: mac ? 'Option' : 'Alt',
    shift: 'Shift', meta: mac ? 'Cmd' : 'Win', cmd: mac ? 'Cmd' : 'Win', command: mac ? 'Cmd' : 'Win', win: mac ? 'Cmd' : 'Win',
    up: keyCap('arrowup'), down: keyCap('arrowdown'), left: keyCap('arrowleft'), right: keyCap('arrowright'), space: keyCap(' '), esc: keyCap('escape')
  };
  const keys = parts.filter((part) => part !== '').map((part) => names[part] ?? keyCap(part));
  return keys.length ? keys : null;
}

function reasonOf(kind: KeybindingProblemKind, raw: string, id: string): string {
  const words = strings.keyboard.refusals;
  switch (kind) {
    case 'modifier': return strings.keyboard.needsModifier;
    case 'wheel-modifier': return strings.keyboard.wheelNeedsModifier;
    case 'wheel-only': return strings.keyboard.wheelOnly;
    case 'unknown-command': return fill(words.unknownCommand, { id });
    case 'other': return raw;
    default: return words[kindKey[kind]];
  }
}

const kindKey = {
  'key-only': 'keyOnly',
  twice: 'twice',
  misplaced: 'misplaced',
  'no-key': 'noKey',
  'unknown-key': 'unknownKey',
  'not-chord': 'notChord',
  'not-json': 'notJson',
  'not-object': 'notObject',
  unreadable: 'unreadable'
} as const satisfies Partial<Record<KeybindingProblemKind, keyof typeof strings.keyboard.refusals>>;

/** One line the core refused, as the page tells it. A line it cannot read stays as the core wrote it. */
export function explainKeybindingError(raw: string, mac: boolean = isMac()): KeybindingProblem {
  const make = (kind: KeybindingProblemKind, id = '', chord: string | null = null): KeybindingProblem => ({
    kind,
    command: COMMANDS.has(id) ? (id as KeybindingCommand) : null,
    keys: chord === null ? null : refusedKeys(chord, mac),
    reason: reasonOf(kind, raw, id),
    raw
  });
  if (new RegExp(`^${FILE}not valid JSON`).test(raw)) return make('not-json');
  if (new RegExp(`^${FILE}expected an object`).test(raw)) return make('not-object');
  if (new RegExp(`^${FILE}could not be read`).test(raw)) return make('unreadable');
  const unknown = new RegExp(`^${FILE}"([^"]+)" is not a command Boite has`).exec(raw);
  if (unknown) return { ...make('unknown-command', unknown[1]!), command: null };
  const notChord = new RegExp(`^${FILE}"([^"]+)" must be a chord string`).exec(raw);
  if (notChord && COMMANDS.has(notChord[1]!)) return make('not-chord', notChord[1]!);
  const chord = new RegExp(`^${FILE}"([^"]+)": "(.*?)" ((?:has|names|ends|is) .+)$`).exec(raw);
  if (chord && COMMANDS.has(chord[1]!)) {
    const kind = CHORD_REASONS.find(([pattern]) => pattern.test(chord[3]!))?.[1];
    if (kind) return make(kind, chord[1]!, chord[2]!);
  }
  return make('other');
}
