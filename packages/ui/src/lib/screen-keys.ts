/**
 * The X11 name of a key by its place on the keyboard, as it reads on a US one: a game's W, A, S and D stay under the
 * same fingers on any keyboard, and the key that goes up is always the one that went down. The locks are left out,
 * which would stay on over there.
 */
const NAMES: Record<string, string> = {
  Space: 'space', Enter: 'Return', Tab: 'Tab', Escape: 'Escape', Backspace: 'BackSpace', Delete: 'Delete', Insert: 'Insert',
  Home: 'Home', End: 'End', PageUp: 'Page_Up', PageDown: 'Page_Down', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down',
  ShiftLeft: 'Shift_L', ShiftRight: 'Shift_R', ControlLeft: 'Control_L', ControlRight: 'Control_R', AltLeft: 'Alt_L', AltRight: 'Alt_R',
  MetaLeft: 'Super_L', MetaRight: 'Super_R', ContextMenu: 'Menu', PrintScreen: 'Print', Pause: 'Pause',
  Minus: 'minus', Equal: 'equal', BracketLeft: 'bracketleft', BracketRight: 'bracketright', Backslash: 'backslash', IntlBackslash: 'less',
  Semicolon: 'semicolon', Quote: 'apostrophe', Backquote: 'grave', Comma: 'comma', Period: 'period', Slash: 'slash',
  NumpadEnter: 'KP_Enter', NumpadAdd: 'KP_Add', NumpadSubtract: 'KP_Subtract', NumpadMultiply: 'KP_Multiply', NumpadDivide: 'KP_Divide', NumpadDecimal: 'KP_Decimal',
};

export function screenKey(code: string): string | null {
  const letter = /^Key([A-Z])$/.exec(code), digit = /^Digit(\d)$/.exec(code), pad = /^Numpad(\d)$/.exec(code);
  if (letter) return letter[1]!.toLowerCase();
  if (digit) return digit[1]!;
  if (pad) return `KP_${pad[1]}`;
  return /^F([1-9]|1\d|2[0-4])$/.test(code) ? code : NAMES[code] ?? null;
}
