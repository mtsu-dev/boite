import type { Channel } from '@boite/contracts';
import { isPluginCommandWord } from './cli-commands.ts';

export class Usage extends Error {
  /** The command and action it was raised for, when the words around the throw know them better than the dispatcher. */
  constructor(message: string, readonly command?: string, readonly action?: string) { super(message); }
}
/** A usage error whose message is the command's own usage line: the CLI prints it without the whole help. */
export class ShortUsage extends Usage {}

export interface Parsed {
  positional: string[];
  help?: string[];
  json: boolean;
  multiple: boolean;
  thread: string | undefined;
  dataDir: string | undefined;
  channel: Channel;
  requestId?: string;
  worktree: boolean;
  /** `delegate models --refresh`: read the model lists again. */
  refresh: boolean;
  title?: string;
  /** `boite ask --open <url>`: the page the card opens. */
  open?: string;
  /** `boite ask --decide`: a mochi's decision card, with `--not-done` and `--review`. */
  decide: boolean;
  notDone?: string;
  review?: string;
  name?: string;
  model?: string;
  account?: string;
  effort?: string;
  speed?: string;
  profile?: string;
  wait: boolean;
  timeout?: number;
  last?: number;
  before?: number;
  /** `threads read --entry <id>`: the rest of one entry, from `--offset`; with `--tool <id>`, that call's output. */
  entry?: string;
  offset?: number;
  tool?: string;
  limit?: number;
  level?: 'debug' | 'info' | 'warn' | 'error';
  /** `threads --project` or `delegate spawn --project`: one project by id, name or folder. */
  project?: string;
  /** `threads --archived`: the archived threads instead. */
  archived: boolean;
  /** `answer --skip`: resolve a question without an answer. */
  skip: boolean;
  /** `thread done --now`: the agent's own thread goes to Done without waiting for the user's read. */
  now?: boolean;
  /** `answer --text`: free text sent alongside the selected options. */
  answerText?: string;
  /** `settings request|open --why <text>`: the reason the card shows the user. */
  why?: string;
  /** `settings mochi --mochi <name>`: the mochi, by name or id; omitted, the one whose conversation this is. */
  bot?: string;
  /** `settings mochi create --domain <text>`: what the new mochi looks after, in a line. */
  domain?: string;
  /** `settings mochi create --instructions-file <path>`: its instructions, read from a file. */
  instructionsFile?: string;
  /** `settings mochi request avatar --picture <path>`: an image file the mochi wears in place of its robot. */
  picture?: string;
  /** Another core's address; its token comes from BOITE_TOKEN, never the command line. */
  core?: string;
  /** `thread new --machine <name>`, `settings request --machine <name>`: another machine of the group. */
  machine?: string;
  /** `mochi event --key <key>`: the outside event a later one with the same key replaces. */
  key?: string;
  /** `--context`, `--keep`, `--drop`, `--tools`, `--rules`, `--rules-file`, as typed: `contextRequest` reads them. */
  context?: { preset?: string; keep?: string; drop?: string; tools?: string; rules?: string; rulesFile?: string };
}

/** The flags that start a thread or a subagent without part of the user's setup. */
const CONTEXT_FLAGS = { '--context': 'preset', '--keep': 'keep', '--drop': 'drop', '--tools': 'tools', '--rules': 'rules', '--rules-file': 'rulesFile' } as const;

const BOOLEAN_OPTIONS = ['json', 'multiple', 'worktree', 'wait', 'archived', 'skip', 'refresh', 'decide'] as const;
const NUMBER_OPTIONS = ['timeout', 'last', 'before', 'offset'] as const;
const TEXT_OPTIONS = {
  '--request-id': 'requestId', '--title': 'title', '--open': 'open', '--name': 'name', '--not-done': 'notDone', '--review': 'review',
  '--project': 'project', '--why': 'why', '--domain': 'domain',
  '--instructions-file': 'instructionsFile', '--picture': 'picture', '--core': 'core',
  '--machine': 'machine', '--entry': 'entry', '--thread': 'thread', '--data-dir': 'dataDir',
  '--model': 'model', '--effort': 'effort', '--account': 'account', '--speed': 'speed', '--profile': 'profile',
  // The older spellings still address a mochi.
  '--mochi': 'bot', '--bot': 'bot', '--agent': 'bot',
} as const;

/** What every command reads wherever it stands, until a command's own text begins. */
const GLOBAL_FLAGS = ['--json', '--thread', '--data-dir', '--core', '--channel'];

/** The `boite desktop` commands that take no text of their own (desktop-cli.ts). */
const DESKTOP_FIXED = new Set(['help', 'status', 'start', 'stop', 'env']);

/**
 * Commands that parse their own flags: every other word reaches them as typed.
 * `help` keeps `--help` the CLI's. `text` says the command's own text has
 * begun, after which a global flag is part of that text too. `terminator`
 * says the command reads `--` itself.
 */
const OWNED: { owns: (positional: string[]) => boolean; help: boolean; text?: (positional: string[]) => boolean; terminator?: boolean }[] = [
  // panel-apps-cli.ts owns --name and the app and state versions.
  { owns: ([command]) => command === 'app', help: true },
  // agent-browser's own flags (-i, --text, --timeout...); see `browserText` for its text.
  { owns: ([command, action]) => command === 'browser' && action !== undefined, help: true, text: positional => browserText(positional.slice(1)) },
  // Their own filters (logs-cli.ts); a value comes next and is passed the same way.
  { owns: ([command]) => command === 'design' || command === 'logs' || command === 'issue', help: true },
  // transcripts-cli.ts: its own --query, --limit and --session.
  { owns: ([command]) => command === 'transcripts', help: true },
  // window-cli.ts: its --title names a window, not a thread.
  { owns: ([command, action]) => command === 'window' && action !== undefined, help: true },
  // desktop-cli.ts: `run` and agent-desktop's verbs own every word after them; status, start, stop, env and help take no text, so a global after them stays the CLI's.
  { owns: ([command, action]) => command === 'desktop' && action !== undefined && DESKTOP_FIXED.has(action), help: true },
  { owns: ([command, action]) => command === 'desktop' && action !== undefined && !DESKTOP_FIXED.has(action), help: false, text: positional => positional.length >= 2, terminator: true },
  // view-cli.ts: the script and scheme flags of `view check`.
  { owns: ([command, action]) => command === 'view' && action === 'check', help: true },
  // agents-cli.ts: `threads ask` reads --contact, --to, --new, --share, --wait and --timeout itself, and `--` before its text.
  { owns: ([command, action]) => (command === 'threads' || command === 'agents') && action === 'ask', help: true, terminator: true },
  // council/cli.ts: --models, --effort, --timeout (minutes), --request-file, --role, --send-changes and --request-id are its own, and it reads `--` itself. `debate` only answers that it was replaced.
  { owns: ([command, action]) => command === 'delegate' && (action === 'council' || action === 'debate'), help: true, text: positional => positional.includes('--'), terminator: true },
  // secret-cli.ts; after `--` every word is the child command's.
  { owns: ([command]) => command === 'secret', help: true, text: positional => positional.includes('--'), terminator: true },
  // `plugin dev --remove <id>`: its flags are its own.
  { owns: ([command]) => command === 'plugin', help: true },
  // agents/cli.ts: `mochi remember` reads --replace and --section itself, `mochi new-session` --note, `mochi open` --waiting, --waits, --blocked and --see, `mochi tidy undo` --force, under any of the mochi's names.
  { owns: ([command, action]) => command !== undefined && MOCHI_WORDS.has(command) && (action === 'remember' || action === 'new-session' || action === 'memory' || action === 'recall' || action === 'open' || action === 'tidy'), help: true },
  // A plugin's command (plugins.command): every word after its name is the plugin's, --json and --help included.
  { owns: ([command]) => isPluginCommandWord(command), help: false, text: () => true, terminator: true },
];

/**
 * The browser commands that end in text, and how many words come before it:
 * `fill <target> <text>`, `eval <js>`, `run <script> <args>`. Once those words
 * are there, every word is the command's, so `fill '#q' --json` types it and a
 * script receives `--core`. `--tab <id>` is the browser's wherever it stands.
 */
const BROWSER_TEXT: Record<string, number> = { fill: 1, type: 1, select: 1, dialog: 1, eval: 0, evaluate: 0, run: 1 };

/** `recipe run <name> <args>` and `recipe save <name> <file|-> <args>`, counting the sub-command. */
const RECIPE_TEXT: Record<string, number> = { run: 2, save: 3 };

/** The browser flags that take the next word as their value (`recipe save --about "..."`). */
const VALUE_FLAGS = ['--tab', '--about', '--usage'];

/** A flag of the command's own; `-` alone is an operand, the stdin of `run -`. */
const isFlag = (word: string): boolean => word.length > 1 && word.startsWith('-');

function browserText(words: string[]): boolean {
  const [action = '', ...rest] = words;
  const plain = rest.filter((word, index) => !isFlag(word) && !VALUE_FLAGS.includes(rest[index - 1] ?? ''));
  const before = action === 'recipe' ? RECIPE_TEXT[plain[0] ?? ''] : BROWSER_TEXT[action];
  return before !== undefined && plain.length >= before;
}

const INCIDENT_FLAGS: ReadonlySet<string> = new Set(['--body', '--priority', '--tag', '--fingerprint', '--status', '--query', '--note']);

export function parse(argv: string[]): Parsed {
  const parsed: Parsed = { positional: [], json: false, multiple: false, worktree: false, wait: false, archived: false, skip: false, refresh: false, decide: false, thread: undefined, dataDir: undefined, channel: 'stable' };
  let helpFlag = false;
  let literalFrom = Infinity;
  const usage = (message: string) => {
    const [command, action] = canonicalCommand(parsed.positional);
    return new Usage(message, command, action);
  };
  const number = (flag: string, raw: string): number => {
    const value = Number(raw);
    if (!Number.isFinite(value) || value < 0) throw usage(`${flag} needs a number, got ${raw}`);
    return value;
  };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index] ?? '';
    const next = (): string => {
      const value = argv[index + 1];
      if (value === undefined || value === '' || value.startsWith('--')) throw usage(`${arg} needs a value`);
      index += 1;
      return value;
    };
    const owner = OWNED.find(family => family.owns(parsed.positional));
    const [command, action] = parsed.positional;
    const desktopHelp = command === 'desktop' && action !== undefined && (arg === '--help' || arg === '-h')
      && !parsed.positional.includes('--') && (action !== 'run' || parsed.positional.length === 2);
    if (desktopHelp) { helpFlag = true; continue; }
    const text = !(command === 'desktop' && helpFlag) && owner?.text?.(parsed.positional) === true;
    // `--` ends Boite's flags: every word after it is the command's, `task add -- --json` and
    // `browser run -- batch.js --core` included. Inside a command's text it is that text,
    // and `secret run <ref> -- <command>` reads its own.
    if (arg === '--' && !text && owner?.terminator !== true) {
      literalFrom = parsed.positional.length;
      parsed.positional.push(...argv.slice(index + 1));
      break;
    }
    if (owner && (text || (!GLOBAL_FLAGS.includes(arg) && !(owner.help && (arg === '--help' || arg === '-h'))))) {
      parsed.positional.push(arg);
      continue;
    }
    const boolean = BOOLEAN_OPTIONS.find(key => arg === `--${key}`);
    const numeric = NUMBER_OPTIONS.find(key => arg === `--${key}`);
    if (boolean !== undefined) parsed[boolean] = true;
    else if (numeric !== undefined) parsed[numeric] = number(arg, next());
    else if (Object.hasOwn(TEXT_OPTIONS, arg)) parsed[TEXT_OPTIONS[arg as keyof typeof TEXT_OPTIONS]] = next();
    else if (arg === '--text' && parsed.positional[0] === 'answer') parsed.answerText = next();
    // The first word is still as typed here: `mochi`, or the older `bot` and `agent`.
    else if (arg === '--key' && MOCHI_WORDS.has(parsed.positional[0] ?? '')) parsed.key = next();
    // `mochi notice <text> --access <name>` reads its own option (agents/cli.ts).
    else if (arg === '--access' && MOCHI_WORDS.has(parsed.positional[0] ?? '') && parsed.positional[1] === 'notice') parsed.positional.push(arg, next());
    // `agents` is the older name of `threads`, normalised after parsing.
    else if (arg === '--tool' && (parsed.positional[0] === 'threads' || parsed.positional[0] === 'agents')) parsed.tool = next();
    else if (arg === '--limit') {
      const value = number(arg, next());
      const max = parsed.positional[0] === 'delegate' && parsed.positional[1] === 'result' ? 16_000 : 1000;
      if (!Number.isInteger(value) || value < 1 || value > max) throw usage(`--limit needs an integer from 1 to ${max}`);
      parsed.limit = value;
    }
    else if (arg === '--level') {
      const value = next();
      if (value !== 'debug' && value !== 'info' && value !== 'warn' && value !== 'error') throw usage('--level expects debug, info, warn or error');
      parsed.level = value;
    }
    else if (arg === '--channel') {
      const channel = next();
      if (channel !== 'stable' && channel !== 'dev') throw usage(`unknown channel ${channel}`);
      parsed.channel = channel;
    } else if (arg === '--help' || arg === '-h') helpFlag = true;
    else if (arg === '--output' && parsed.positional[0] === 'device' && parsed.positional[1] === 'screenshot') parsed.positional.push(arg, next());
    else if (arg === '--platform' && parsed.positional[0] === 'device' && parsed.positional[1] === 'open') parsed.positional.push(arg, next());
    else if (arg === '--shutdown' && parsed.positional[0] === 'device' && parsed.positional[1] === 'close') parsed.positional.push(arg);
    else if (arg === '--now' && parsed.positional[0] === 'thread' && (parsed.positional[1] === 'done' || parsed.positional[1] === 'model')) parsed.now = true;
    else if (arg === '--yes' && parsed.positional[0] === 'server' && parsed.positional[1] === 'channel') parsed.positional.push(arg);
    else if (arg === '--details' && ((parsed.positional[0] === 'workflow' && (parsed.positional[1] === 'show' || parsed.positional[1] === 'status'))
      || (parsed.positional[0] === 'delegate' && ['list', 'status'].includes(parsed.positional[1] ?? '')))) parsed.positional.push(arg);
    else if (Object.hasOwn(CONTEXT_FLAGS, arg)) parsed.context = { ...parsed.context, [CONTEXT_FLAGS[arg as keyof typeof CONTEXT_FLAGS]]: next() };
    // `thread show` prints a summary; agents asking it for the whole conversation want `threads read`.
    else if (arg === '--full' && parsed.positional[0] === 'thread' && parsed.positional[1] === 'show') throw new ShortUsage('thread show has no --full; read the whole conversation with boite threads read <thread>', 'thread', 'show');
    // `report` and `incidents` read their own options (cli.ts, incidentCommand).
    else if ((parsed.positional[0] === 'report' || parsed.positional[0] === 'incidents') && INCIDENT_FLAGS.has(arg)) parsed.positional.push(arg, next());
    else if (arg.startsWith('--')) throw usage(`unknown flag ${arg}`);
    else parsed.positional.push(arg);
  }
  parsed.positional = canonicalCommand(parsed.positional);
  const [command, action, last] = parsed.positional;
  const textHelp = freeTextHelp(parsed.positional, literalFrom);
  if (command === 'help' && literalFrom > 0) parsed.help = canonicalCommand(parsed.positional.slice(1, literalFrom));
  else if (textHelp) parsed.help = textHelp;
  else if (helpFlag) parsed.help = command === 'delegate' && action === 'spawn' ? ['delegate'] : parsed.positional.slice(0, literalFrom);
  else if (action === 'help' && parsed.positional.length === 2 && literalFrom > 1 && !isPluginCommandWord(command)) parsed.help = parsed.positional.slice(0, 1);
  else if (command === 'settings' && action === 'bot' && last === 'help' && parsed.positional.length === 3 && literalFrom > 2) parsed.help = ['settings', 'bot'];
  else if (command !== undefined && MOCHI_WORDS.has(command) && action === 'mail' && last === 'help' && parsed.positional.length === 3 && literalFrom > 2) parsed.help = [command, 'mail'];
  return parsed;
}

/** The actions of `workflow` whose next words are a plan, a template or steps. */
const WORKFLOW_TEXT: ReadonlySet<string> = new Set(['run', 'check', 'start', 'extend']);

/**
 * The help a command that takes free text gets when that text is a lone
 * `help`, or is missing from `delegate spawn`: a brief of "help" would start a
 * child or a thread working on the word. `--` keeps it literal
 * (`delegate spawn -- help`).
 */
function freeTextHelp(positional: string[], literalFrom: number): string[] | undefined {
  const [command, action, ...words] = positional;
  if (literalFrom <= 2) return undefined;
  const lone = (from: number) => words.length === from + 1 && words[from] === 'help' && literalFrom > from + 2;
  if (command === 'delegate' && action === 'spawn') return words.length === 0 || lone(0) ? ['delegate'] : undefined;
  if (command === 'delegate' && action === 'council') return lone(0) ? ['delegate', 'council'] : undefined;
  // `thread new help` and `thread new <project> help`.
  if (command === 'thread' && action === 'new') return lone(0) || lone(1) ? ['thread'] : undefined;
  if (command === 'workflow' && action !== undefined && WORKFLOW_TEXT.has(action)) return lone(0) ? ['workflow'] : undefined;
  return undefined;
}

/** The words a mochi's commands answer to: `mochi`, the one help shows, and the older `bot` and `agent`. */
const MOCHI_WORDS: ReadonlySet<string> = new Set(['mochi', 'bot', 'agent']);

/**
 * Every spelling as the one command the CLI runs. A person types
 * `boite mochi <x>` and `boite settings mochi`; the older `bot` and `agent`
 * mean the same, and `agents <x>` is `threads <x>`. Mochis' brains and the
 * user's notes still name the old ones; help shows only the new. The code
 * keeps `bot` as the command's name, so that is what all three become.
 * `workflow status` is `workflow show`, the verb agents guess most.
 */
export function canonicalCommand(positional: string[]): string[] {
  const [command, action] = positional;
  if (command !== undefined && MOCHI_WORDS.has(command)) return ['bot', ...positional.slice(1)];
  if (command === 'workflow' && action === 'status') return ['workflow', 'show', ...positional.slice(2)];
  if (command === 'agents') return ['threads', ...positional.slice(1)];
  if (command === 'settings' && action !== undefined && MOCHI_WORDS.has(action)) return ['settings', 'bot', ...positional.slice(2)];
  return positional;
}


export function requiredText(args: string[], start: number, message: string, trim = true): string {
  let text = args.slice(start).join(' ');
  if (trim) text = text.trim();
  if (text.length === 0) throw new Usage(message);
  return text;
}

/**
 * The `context` a spawn or a new thread sends, from `--context <preset>`,
 * `--keep`/`--drop <part,part>`, `--tools <Tool,Tool>` and `--rules <text>` or
 * `--rules-file <path>`; undefined when none was given. The core checks the values.
 */
export function contextRequest(parsed: Parsed, readFile: (path: string) => string): Record<string, unknown> | undefined {
  const flags = parsed.context;
  if (flags === undefined) return undefined;
  if (flags.rules !== undefined && flags.rulesFile !== undefined) throw new Usage('--rules and --rules-file exclude each other');
  const list = (value: string | undefined) => value === undefined ? undefined : value.split(',').map(item => item.trim()).filter(Boolean);
  const rules = flags.rulesFile === undefined ? flags.rules : readFile(flags.rulesFile);
  const request: Record<string, unknown> = {
    ...(flags.preset === undefined ? {} : { preset: flags.preset }),
    ...(flags.keep === undefined ? {} : { keep: list(flags.keep) }),
    ...(flags.drop === undefined ? {} : { drop: list(flags.drop) }),
    ...(flags.tools === undefined ? {} : { tools: list(flags.tools) }),
    ...(rules === undefined ? {} : { rules }),
  };
  return request;
}
