/**
 * `boite desktop` while Codex Computer Use is the backend: each command is
 * one tool of OpenAI's broker, which the core runs (desktop/codex-computer-use/).
 * The words stay close to agent-desktop's: `@N` is an element index from the
 * last state, `--app` names the app, and on Windows `--window` its window.
 * `--json-args '<json>'` gives the tool's own arguments, over the flags.
 * Images are files in the conversation's temporary folder: the command prints
 * their paths, never their bytes. See docs/internals/desktop.md#codex-computer-use.
 */
import type { CodexComputerUsePlatform, CodexComputerUseResult } from '@boite/contracts';
import { Usage } from '../cli-args.ts';

/** Both platforms' help, the commands of the one that runs. */
export function computerUseHelp(platform: CodexComputerUsePlatform): string {
  if (platform === 'macos') {
    return `boite desktop <command> [args]   backend: Codex Computer Use (macOS)
The ChatGPT app's Codex Computer Use drives the apps; Boite runs no model in it,
each command is one action. The first use of an app asks the owner on a card.
  status                          the backend, the broker and this desktop
  run <app> [args...]             start an app (TextEdit, a .app) in the background
  stop                            stop the broker and every app run started
  list-apps                       the apps, by the name --app takes
  app-state --app <app>           its accessibility tree with element indexes and a
                                  screenshot, saved as a file whose path is printed
  click --app <app> @N | --x X --y Y [--button left|right|middle] [--count N]
  type --app <app> "text"         type into the focused element
  key --app <app> <key>           press a key or a combination: Return, cmd+s
  set-value --app <app> @N "value"
  secondary-action --app <app> @N <action>   an accessibility action of the element
  select-text --app <app> @N "text" [--prefix P] [--suffix S] [--selection text|cursor_before|cursor_after]
  scroll --app <app> @N --direction up|down|left|right [--pages N]
  drag --app <app> --from X,Y --to X,Y
Every action takes --json-args '<json>', the tool's own arguments (list_apps,
get_app_state, click, type_text, press_key, set_value, perform_secondary_action,
select_text, scroll, drag), which win over the flags. Element indexes come from
the last app-state. --json prints the whole answer. Archiving the conversation
stops the broker.`;
  }
  return `boite desktop <command> [args]   backend: Codex Computer Use (Windows)
The ChatGPT app's Codex Computer Use drives the apps on the user's own desktop;
Boite runs no model in it, each command is one action. While it acts, ChatGPT
shows that it is using the computer and holds the mouse and keyboard; they come
back 15 s after the last command, at the end of the turn or on stop. The first
use of an app asks the owner on a card.
  status                          the backend, the broker and this desktop
  run <program> [args...]         start an app (notepad) on the user's desktop
  stop                            stop the broker and every app run started
  list-apps                       the apps and their windows (app, id)
  list-windows                    every window, as id - app - title
  window --window <id> [--app <app>]   one window
  launch <app>                    start an app through the broker
  window-state --app <app> --window <id> [--text] [--no-screenshot]
                                  its accessibility tree with element indexes and
                                  a screenshot, saved as a file whose path is printed
  click --app <app> --window <id> @N | --x X --y Y [--button left|right|middle] [--count N]
  type --app <app> --window <id> "text"
  key --app <app> --window <id> <key>       Enter, ctrl+s
  set-value --app <app> --window <id> @N "value"
  secondary-action --app <app> --window <id> @N <action>
  scroll --app <app> --window <id> --x X --y Y --dx DX --dy DY
  drag --app <app> --window <id> --from X,Y --to X,Y
  activate --app <app> --window <id>        bring the window to the front
Every action takes --json-args '<json>', the tool's own arguments (list_apps,
list_windows, get_window, launch_app, get_window_state, click, type_text,
press_key, set_value, perform_secondary_action, scroll, drag, activate_window),
which win over the flags; a window is {"app": "...", "id": N}. Element indexes
come from the last window-state. --json prints the whole answer. Archiving the
conversation stops the broker.`;
}

/** The flags that take a value, and the ones that do not. */
const VALUE_FLAGS = new Set(['--app', '--window', '--element', '--x', '--y', '--button', '--count', '--direction', '--pages', '--dx', '--dy', '--from', '--to', '--json-args', '--prefix', '--suffix', '--selection']);
const SWITCHES = new Set(['--text', '--no-screenshot', '--json']);

interface Words { flags: Map<string, string>; switches: Set<string>; positional: string[] }

function words(rest: string[]): Words {
  const flags = new Map<string, string>(), switches = new Set<string>(), positional: string[] = [];
  for (let index = 0; index < rest.length; index++) {
    const word = rest[index]!;
    if (word === '--') { positional.push(...rest.slice(index + 1)); break; }
    if (VALUE_FLAGS.has(word)) {
      const value = rest[index + 1];
      if (value === undefined) throw new Usage(`desktop: ${word} needs a value`);
      flags.set(word, value);
      index++;
    } else if (SWITCHES.has(word)) switches.add(word);
    else if (word.startsWith('--')) throw new Usage(`desktop: unknown flag ${word}; boite desktop help lists them`);
    else positional.push(word);
  }
  return { flags, switches, positional };
}

function number(flag: string, raw: string | undefined, integer = false): number | undefined {
  if (raw === undefined) return undefined;
  const value = Number(raw);
  if (raw.trim() === '' || !Number.isFinite(value) || (integer && !Number.isSafeInteger(value))) throw new Usage(`desktop: ${flag} expects ${integer ? 'a whole number' : 'a number'}, got ${raw}`);
  return value;
}

function point(flag: string, raw: string | undefined): [number, number] | undefined {
  if (raw === undefined) return undefined;
  const match = /^(-?\d+(?:\.\d+)?),(-?\d+(?:\.\d+)?)$/.exec(raw);
  if (!match) throw new Usage(`desktop: ${flag} expects X,Y such as 120,340, got ${raw}`);
  return [Number(match[1]), Number(match[2])];
}

/** The element index: `@N` first among the words, or --element. */
function element(parsed: Words, platform: CodexComputerUsePlatform): string | number | undefined {
  const at = parsed.positional.findIndex(word => /^@\S+$/.test(word));
  const raw = at === -1 ? parsed.flags.get('--element') : parsed.positional.splice(at, 1)[0]!.slice(1);
  if (raw === undefined) return undefined;
  // Windows takes a number where it can, macOS a text.
  return platform === 'windows' && /^\d+$/.test(raw) ? Number(raw) : raw;
}

/** The arguments that aim at an app (macOS) or a window (Windows). */
function target(parsed: Words, platform: CodexComputerUsePlatform): Record<string, unknown> {
  const app = parsed.flags.get('--app');
  if (platform === 'macos') return app === undefined ? {} : { app };
  const id = number('--window', parsed.flags.get('--window'), true);
  return app === undefined || id === undefined ? {} : { window: { app, id } };
}

/** What each platform calls the command an agent-desktop word asks for. */
const INSTEAD: Record<string, Record<CodexComputerUsePlatform, string>> = {
  snapshot: { macos: 'app-state --app <app>', windows: 'window-state --app <app> --window <id>' },
  screenshot: { macos: 'app-state --app <app> (its screenshot is saved as a file)', windows: 'window-state --app <app> --window <id> (its screenshot is saved as a file)' },
  find: { macos: 'app-state --app <app>, then read the tree', windows: 'window-state --app <app> --window <id>, then read the tree' },
  wait: { macos: 'app-state --app <app> again', windows: 'window-state --app <app> --window <id> again' },
  press: { macos: 'key --app <app> <key>', windows: 'key --app <app> --window <id> <key>' },
  focus: { macos: 'click --app <app> @N', windows: 'activate --app <app> --window <id>' },
  'list-windows': { macos: 'list-apps', windows: 'list-windows' },
  'app-state': { macos: 'app-state --app <app>', windows: 'window-state --app <app> --window <id>' },
  'window-state': { macos: 'app-state --app <app>', windows: 'window-state --app <app> --window <id>' },
  launch: { macos: 'run <app>', windows: 'launch <app>' },
  activate: { macos: 'click --app <app> @N', windows: 'activate --app <app> --window <id>' },
  window: { macos: 'list-apps', windows: 'window --window <id>' },
  'select-text': { macos: 'select-text --app <app> @N "text"', windows: 'click --app <app> --window <id> @N, then key shift+end' },
  env: { macos: 'run <app>', windows: 'run <program>' },
};

function refusal(word: string, platform: CodexComputerUsePlatform): Usage {
  const instead = INSTEAD[word]?.[platform];
  const where = platform === 'macos' ? 'macOS' : 'Windows';
  return new Usage(`desktop ${word} is not a Codex Computer Use command on ${where}${instead ? `: use boite desktop ${instead}` : ''}; boite desktop help lists them`);
}

/** The broker tool and its arguments for a `boite desktop` command, or a refusal naming the command to use. */
export function computerUseCall(command: string, rest: string[], platform: CodexComputerUsePlatform): { tool: string; arguments: Record<string, unknown>; json: boolean } {
  const parsed = words(rest);
  const mac = platform === 'macos';
  const args: Record<string, unknown> = {};
  let tool: string;
  const text = (what: string) => {
    if (parsed.positional.length === 0 && !parsed.flags.has('--json-args')) throw new Usage(`desktop ${command} needs ${what}`);
    return parsed.positional.length === 0 ? undefined : parsed.positional.join(' ');
  };
  const set = (key: string, value: unknown) => { if (value !== undefined) args[key] = value; };
  switch (command) {
    case 'list-apps': tool = 'list_apps'; break;
    case 'list-windows':
      if (mac) throw refusal(command, platform);
      tool = 'list_windows';
      break;
    case 'window':
      if (mac) throw refusal(command, platform);
      tool = 'get_window';
      set('id', number('--window', parsed.flags.get('--window'), true));
      set('app', parsed.flags.get('--app'));
      break;
    case 'app-state':
      if (!mac) throw refusal(command, platform);
      tool = 'get_app_state';
      Object.assign(args, target(parsed, platform));
      break;
    case 'window-state':
      if (mac) throw refusal(command, platform);
      tool = 'get_window_state';
      Object.assign(args, target(parsed, platform));
      if (parsed.switches.has('--text')) args['include_text'] = true;
      if (parsed.switches.has('--no-screenshot')) args['include_screenshot'] = false;
      break;
    case 'launch':
      if (mac) throw refusal(command, platform);
      tool = 'launch_app';
      set('app', text('an app name, such as notepad'));
      break;
    case 'activate':
      if (mac) throw refusal(command, platform);
      tool = 'activate_window';
      Object.assign(args, target(parsed, platform));
      break;
    case 'click': {
      tool = 'click';
      Object.assign(args, target(parsed, platform));
      set('element_index', element(parsed, platform));
      set('x', number('--x', parsed.flags.get('--x')));
      set('y', number('--y', parsed.flags.get('--y')));
      set('mouse_button', parsed.flags.get('--button'));
      set('click_count', number('--count', parsed.flags.get('--count'), true));
      break;
    }
    case 'type':
      tool = 'type_text';
      Object.assign(args, target(parsed, platform));
      set('text', text('the text to type'));
      break;
    case 'key':
      tool = 'press_key';
      Object.assign(args, target(parsed, platform));
      set('key', text('a key, such as Return or ctrl+s'));
      break;
    case 'set-value':
      tool = 'set_value';
      Object.assign(args, target(parsed, platform));
      set('element_index', element(parsed, platform));
      set('value', text('the value'));
      break;
    case 'secondary-action':
      tool = 'perform_secondary_action';
      Object.assign(args, target(parsed, platform));
      set('element_index', element(parsed, platform));
      set('action', text('the action, as the state names it'));
      break;
    case 'select-text':
      if (!mac) throw refusal(command, platform);
      tool = 'select_text';
      Object.assign(args, target(parsed, platform));
      set('element_index', element(parsed, platform));
      set('text', text('the text to select'));
      set('prefix', parsed.flags.get('--prefix'));
      set('suffix', parsed.flags.get('--suffix'));
      set('selection', parsed.flags.get('--selection'));
      break;
    case 'scroll':
      tool = 'scroll';
      Object.assign(args, target(parsed, platform));
      if (mac) {
        set('element_index', element(parsed, platform));
        set('direction', parsed.flags.get('--direction'));
        set('pages', number('--pages', parsed.flags.get('--pages')));
      } else {
        set('x', number('--x', parsed.flags.get('--x')));
        set('y', number('--y', parsed.flags.get('--y')));
        set('scrollX', number('--dx', parsed.flags.get('--dx')));
        set('scrollY', number('--dy', parsed.flags.get('--dy')));
      }
      break;
    case 'drag': {
      tool = 'drag';
      Object.assign(args, target(parsed, platform));
      const from = point('--from', parsed.flags.get('--from')), to = point('--to', parsed.flags.get('--to'));
      if (from) { args['from_x'] = from[0]; args['from_y'] = from[1]; }
      if (to) { args['to_x'] = to[0]; args['to_y'] = to[1]; }
      break;
    }
    default: throw refusal(command, platform);
  }
  const given = parsed.flags.get('--json-args');
  if (given !== undefined) {
    let value: unknown;
    try { value = JSON.parse(given); } catch { throw new Usage('desktop: --json-args expects a JSON object, such as \'{"app": "TextEdit"}\''); }
    if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new Usage('desktop: --json-args expects a JSON object, such as \'{"app": "TextEdit"}\'');
    Object.assign(args, value);
  }
  return { tool, arguments: args, json: parsed.switches.has('--json') };
}

/** The lines a result prints: its text, then each image's path. */
export function resultLines(result: CodexComputerUseResult): string[] {
  return [
    ...(result.text ? [result.text] : []),
    ...result.images.map(image => `image: ${image.path}`),
    ...(result.approvals > 0 ? [`approvals asked: ${result.approvals}`] : []),
  ];
}
