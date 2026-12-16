/*
 * The tools of OpenAI's Codex Computer Use broker, by platform, and the
 * checks of their arguments (docs/internals/desktop.md#codex-computer-use).
 *
 * Ported from codex-computer-use-mcp (https://github.com/jellyfish-p/codex-computer-use-mcp,
 * a fork of https://github.com/tmustier/codex-computer-use-mcp), `src/tools.ts`
 * and `src/windows-tools.ts`. MIT License, Copyright (c) 2026 Thomas Mustier;
 * the full notice is in THIRD_PARTY_NOTICES.md at the root of this repository.
 * Boite checks the arguments by hand instead of with zod, and names the field
 * and the value it expects on a refusal.
 */

/** The two systems the official broker ships on: inside the ChatGPT desktop app, on macOS and on Windows. */
export type CodexComputerUsePlatform = 'macos' | 'windows';

/**
 * macOS: the MCP tools of `SkyComputerUseClient mcp`, which the ChatGPT-bundled
 * `codex app-server` calls for Boite (`mcpServer/tool/call`).
 */
export const CODEX_COMPUTER_USE_MACOS_TOOLS = [
  'list_apps', 'get_app_state', 'click', 'perform_secondary_action', 'set_value', 'select_text', 'scroll', 'drag', 'press_key', 'type_text',
] as const;

/** Windows: the methods of the `@oai/sky` `WindowsComputerUseClient`, which drives `codex-computer-use.exe`. */
export const CODEX_COMPUTER_USE_WINDOWS_TOOLS = [
  'list_apps', 'list_windows', 'get_window', 'launch_app', 'get_window_state', 'click', 'press_key', 'type_text', 'scroll', 'set_value', 'drag',
  'perform_secondary_action', 'activate_window',
] as const;

export type CodexComputerUseTool = (typeof CODEX_COMPUTER_USE_MACOS_TOOLS)[number] | (typeof CODEX_COMPUTER_USE_WINDOWS_TOOLS)[number];

export const CODEX_COMPUTER_USE_TOOLS: Record<CodexComputerUsePlatform, readonly CodexComputerUseTool[]> = {
  macos: CODEX_COMPUTER_USE_MACOS_TOOLS,
  windows: CODEX_COMPUTER_USE_WINDOWS_TOOLS,
};

/** The largest arguments a call takes, as JSON: a typed text or a value stays well below. */
export const CODEX_COMPUTER_USE_ARGUMENTS_BYTES = 256 * 1024;

/**
 * One field: its kind and whether it is required. `window` is a window object
 * from `list_apps` or `list_windows` (`app`, `id`, maybe `title`), passed
 * unchanged; `element` an element index from the last state, a whole number or
 * a text; a list names the values it takes.
 */
type FieldKind = 'string' | 'number' | 'integer' | 'boolean' | 'window' | 'element' | readonly string[];
interface Field { kind: FieldKind; required: boolean }
const req = (kind: FieldKind): Field => ({ kind, required: true });
const opt = (kind: FieldKind): Field => ({ kind, required: false });

const MAC_APP = req('string');
const POINTS = { from_x: req('number'), from_y: req('number'), to_x: req('number'), to_y: req('number') };

/** The fields each macOS tool knows; others pass to the broker as given. */
const MACOS_FIELDS: Record<(typeof CODEX_COMPUTER_USE_MACOS_TOOLS)[number], Record<string, Field>> = {
  list_apps: {},
  get_app_state: { app: MAC_APP },
  click: { app: MAC_APP, click_count: opt('integer'), element_index: opt('string'), mouse_button: opt(['left', 'right', 'middle']), x: opt('number'), y: opt('number') },
  perform_secondary_action: { app: MAC_APP, element_index: req('string'), action: req('string') },
  set_value: { app: MAC_APP, element_index: req('string'), value: req('string') },
  select_text: { app: MAC_APP, element_index: req('string'), text: req('string'), prefix: opt('string'), suffix: opt('string'), selection: opt(['text', 'cursor_before', 'cursor_after']) },
  scroll: { app: MAC_APP, element_index: req('string'), direction: req(['up', 'down', 'left', 'right']), pages: opt('number') },
  drag: { app: MAC_APP, ...POINTS },
  press_key: { app: MAC_APP, key: req('string') },
  type_text: { app: MAC_APP, text: req('string') },
};

const WINDOW = req('window');

/** The fields each Windows tool knows, from the `@oai/sky` package's own `docs/api.md`. */
const WINDOWS_FIELDS: Record<(typeof CODEX_COMPUTER_USE_WINDOWS_TOOLS)[number], Record<string, Field>> = {
  list_apps: {},
  list_windows: {},
  get_window: { id: req('integer'), app: opt('string') },
  launch_app: { app: req('string') },
  get_window_state: { window: WINDOW, include_screenshot: opt('boolean'), include_text: opt('boolean') },
  click: { window: WINDOW, click_count: opt('integer'), element_index: opt('element'), mouse_button: opt(['left', 'right', 'middle', 'l', 'r', 'm']), screenshotId: opt('string'), x: opt('number'), y: opt('number') },
  press_key: { window: WINDOW, key: req('string') },
  type_text: { window: WINDOW, text: req('string') },
  scroll: { window: WINDOW, x: req('number'), y: req('number'), scrollX: req('number'), scrollY: req('number'), screenshotId: opt('string') },
  set_value: { window: WINDOW, element_index: req('element'), value: req('string') },
  drag: { window: WINDOW, ...POINTS, screenshotId: opt('string') },
  perform_secondary_action: { window: WINDOW, element_index: req('element'), action: req('string') },
  activate_window: { window: WINDOW },
};

const FIELDS: Record<CodexComputerUsePlatform, Record<string, Record<string, Field>>> = { macos: MACOS_FIELDS, windows: WINDOWS_FIELDS };

export function isCodexComputerUseTool(platform: CodexComputerUsePlatform, tool: unknown): tool is CodexComputerUseTool {
  return typeof tool === 'string' && (CODEX_COMPUTER_USE_TOOLS[platform] as readonly string[]).includes(tool);
}

/** UTF-8 length of a text, without the DOM or Node globals this package does not assume. */
function utf8Bytes(text: string): number {
  let bytes = 0;
  for (const char of text) {
    const code = char.codePointAt(0)!;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
  }
  return bytes;
}

function expected(kind: FieldKind): string {
  if (typeof kind !== 'string') return `one of ${kind.join(', ')}`;
  switch (kind) {
    case 'string': return 'a text';
    case 'number': return 'a number';
    case 'integer': return 'a whole number';
    case 'boolean': return 'true or false';
    case 'window': return 'a window object from list_apps or list_windows, with app (a text) and id (a whole number)';
    case 'element': return 'an element index from the last state, a whole number or a text';
  }
}

function fits(kind: FieldKind, value: unknown): boolean {
  if (typeof kind !== 'string') return typeof value === 'string' && kind.includes(value);
  switch (kind) {
    case 'string': return typeof value === 'string';
    case 'number': return typeof value === 'number' && Number.isFinite(value);
    case 'integer': return Number.isSafeInteger(value);
    case 'boolean': return typeof value === 'boolean';
    case 'window': {
      if (typeof value !== 'object' || value === null || Array.isArray(value)) return false;
      const window = value as Record<string, unknown>;
      return typeof window['app'] === 'string' && window['app'].length > 0 && Number.isSafeInteger(window['id']) && (window['title'] === undefined || typeof window['title'] === 'string');
    }
    case 'element': return (Number.isSafeInteger(value) && (value as number) >= 0) || (typeof value === 'string' && value.length > 0);
  }
}

/**
 * The one problem with a call, or null: a tool this platform's broker has,
 * an object of arguments that is plain JSON within the bound, and each known
 * field of the kind the tool expects. Unknown fields pass, as the broker
 * takes them.
 */
export function codexComputerUseCallError(platform: CodexComputerUsePlatform, tool: unknown, args: unknown): string | null {
  if (!isCodexComputerUseTool(platform, tool)) return `tool: expected one of ${CODEX_COMPUTER_USE_TOOLS[platform].join(', ')} (Codex Computer Use on ${platform === 'macos' ? 'macOS' : 'Windows'})`;
  if (typeof args !== 'object' || args === null || Array.isArray(args)) return 'arguments: expected a JSON object';
  let json: string;
  try { json = JSON.stringify(args); } catch { return 'arguments: expected plain JSON'; }
  if (utf8Bytes(json) > CODEX_COMPUTER_USE_ARGUMENTS_BYTES) return `arguments: expected at most ${CODEX_COMPUTER_USE_ARGUMENTS_BYTES} bytes of JSON`;
  const given = args as Record<string, unknown>;
  for (const [name, field] of Object.entries(FIELDS[platform][tool]!)) {
    const value = given[name];
    if (value === undefined) {
      if (field.required) return `arguments.${name}: required by ${tool}, expected ${expected(field.kind)}`;
      continue;
    }
    if (name === 'element_index' && field.kind === 'string' && value === '') return 'arguments.element_index: expected a non-empty text';
    if (!fits(field.kind, value)) return `arguments.${name}: expected ${expected(field.kind)}`;
  }
  if (tool === 'click' && given['element_index'] === undefined && (given['x'] === undefined || given['y'] === undefined)) {
    return 'arguments: click needs element_index, or both x and y';
  }
  return null;
}
