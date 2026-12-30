import { AGENT_PICTURE_MAX_BYTES, AGENT_SETTING_KEYS } from '../../contracts/src/agent-setting-requests.ts';
import { featureRuns } from '../../contracts/src/experiments.ts';
import { SETTINGS_PAGES } from '../../contracts/src/setting-requests.ts';
import { ShortUsage, Usage } from './cli-args.ts';
import { BUILTIN_COMMANDS, BOT_HELP, GUESSED_COMMANDS, CONTROL_HELP, PLUGIN_HELP } from './cli-commands.ts';
import type { CliIo } from './cli.ts';
import { CORE_VERSION, runVersion } from './version.ts';

const families = () => import('./cli-families.ts');

export const USAGE = `usage: boite <command> [args] [--json]

  mcp                            serve bounded thread-scoped tools over MCP stdio
  where                          this thread, project, cwd, branch
  thread model [provider/model] [--account <id>] [--effort <level>] [--thread <local-id>] [--now]
                                 read or request a change after this turn. Switching
                                 provider requires owner approval.
                                 --now stops your own subagent's turn and continues it switched
  thread move <project>          move after this turn (name, id or folder)
  thread propose-move <reason>   ask to move to another machine
  thread new <project> <brief>   start and get its first answer
                                 Terminal: --worktree, --title <title>, --core <url>.
                                 --machine <name> needs permission.
                                 Mochis: <machine>/<project> on a group machine that allows mochis.
                                 delegate models lists --model, --effort, --speed.
  projects                       registered projects
  projects add <folder>          add an existing folder (--name <name>).
                                 Agents can use --machine <name> and an absolute
                                 path there with that owner's permission. Mochis
                                 with addProjects can add a local folder as a
                                 project.
  projects categories            the Projects view's categories
  projects category add|rename|remove|order|set|clear  changes them
  projects archive|unarchive|remove <p>
                                 owner only; remove keeps the folder
  projects recoveries            files kept on worktree removal, owner only
  projects cleanup [apply]       list, then remove, settled worktrees and old
                                 scratch folders; owner only
${CONTROL_HELP}
  attach <file>                  publish a file in chat, up to 512 MB
  proof <output-line> <unchecked> [capture]
                                 publish the newest command output holding that line
  show <file>[:line]             open a file in the panel, at a line
  diff [file]                    open the changes, or one file's diff
  browse <url>                   open a url in a new tab of this conversation's browser
  browser help                   inspect, test and capture the built-in browser
  device help                    open an iOS Simulator or Android emulator in the
                                 user's Device panel, capture and drive it
  window help                    capture a desktop window (Unity, a game) as a PNG
                                 or a contact sheet, or show it in the Window panel
  desktop help                   a desktop for GUI apps, driven by agent-desktop or
                                 the ChatGPT app's Codex Computer Use
  pr list|refresh                this conversation's linked pull requests
  pr link|unlink <url>           attach or remove a PR link; does not change GitHub
  pr watch [<url|number>]        wake on checks, reviews, comments, conflicts
                                 or queue removal without merge. End the turn.
  pr unwatch [<url|number>]      stop one watch, or all of this thread's
  view <file.html>               draw HTML at ![title](file.html) in your answer
                                 (--title <text>). See view help for rules and
                                 style, view example for a full page
  view check <file.html>         check at desktop and phone widths without
                                 publishing; save PNGs in the cwd
                                 (--script <checks.js>, --scheme dark|light)
  preview <file.html>             open local HTML and its assets
  preview-close <file.html>       stop the local preview
  open trace|tasks|changes|files|workflow|design [dir|run-id|slug]
  design help                    edit artboards${featureRuns('panel-apps', runVersion()) ? '\n  app help                       HTML tabs in the panel (Nightly and Dev)' : ''}
  status                         git status in this folder
  server check|update|cancel      check or update this server, or cancel the
                                 pending update; no thread needed as owner
  server channel [stable|nightly] its channel; nightly needs --yes
  journal-check [table rowid]     bounded read-only journal diagnostics, owner only
  logs [--min-level warn] [--since 2h]
                                 Boite diagnostics. Use logs help for filters,
                                 logs problems for groups, logs export for a
                                 sanitized report.
  transcripts list|failures|read  compacted conversations, for audits
  issue draft|submit --title <t> --description <text>
                                 report a Boite bug on GitHub with that export;
                                 show the user the draft before submit
  ask <question> [option ...]    ask while you work (--multiple). The answer
                                 is a message. --open <url>: sign-in button.
                                 First line: the question. Under it:
                                 Markdown, steps as "1." lines
  ask list                      read this thread's pending questions
  ask <title> <line> ... --decide --not-done <text> [--review <what>]
                                 mochi only: a decision card with exactly what
                                 goes; only the user answers, Go or Not yet;
                                 Go is good once, for those lines. --review
                                 diff[:path], <file>[:line] or <url>
  secret list                    compatibility: reports that no keys are stored
  secret ask <NAME> --why <text> ask the user for a key on a card; prints
                                 saved secret:<ref>, declined, cancelled or timed_out
  secret write|run|pipe <ref>    use it without seeing it; boite secret help
  state [settings [page|key]|limits|machines|updates|inbox|tasks|version|route]
                                 what the user sees in Boite, read-only: settings
                                 with what each does, limits, machines, updates,
                                 the Activity inbox, the task manager
  settings [key|page]            Boite settings you may ask about: value, page,
                                 the name the user's app shows; first, the
                                 language the app speaks; experiments last
  settings request <key> <value> --why <text>
                                 a card with the switch or value itself, for
                                 the user to change in the chat; value is JSON
                                 or a bare word (experiment.<id> true|false);
                                 the outcome arrives as a message (applied,
                                 changed or refused); --machine <name> asks
                                 about another machine of the group
                                 (groupThreads, groupBots)
  settings open <page>[#<card>] --why <text>
                                 a card with a button to that Settings page,
                                 for what is not one value: a provider login,
                                 a pairing (pages: ${SETTINGS_PAGES.join(', ')})
  settings mochi [key]           a mochi's settings a card may change:
                                 ${AGENT_SETTING_KEYS.slice(0, 5).join(', ')},
                                 ${AGENT_SETTING_KEYS.slice(5, 9).join(', ')},
                                 ${AGENT_SETTING_KEYS.slice(9, 13).join(', ')},
                                 ${AGENT_SETTING_KEYS.slice(13).join(', ')}
                                 (--mochi <name>; yours in your own conversation)
  settings mochi request <key> <value> --why <text>
                                 a card asking the user to change one, for you
                                 or --mochi <name>: name Ada, status paused,
                                 model codex/gpt-6.3-astra (<provider>/<model>,
                                 any provider), instructions with
                                 --instructions-file <path>, avatar with
                                 --picture <image>; the outcome
                                 arrives as a message (applied, changed, refused)
  settings mochi picture <image>
                                 give a mochi a face at once, no card: yours, or
                                 --mochi <name>; a PNG, JPEG, WebP or GIF of at
                                 most ${AGENT_PICTURE_MAX_BYTES / 1024} KB, or a robot code, one or two
                                 characters, "" for the robot its id draws
  settings mochi create <name>   ask for the mochi the user asked for, on your
                                 own route or --model <provider/model>
                                 (--effort, --domain <text>,
                                 --instructions-file <path>): the owner reads
                                 a card, or the mochi is created at once where
                                 the setting agentBotCreation is free
${PLUGIN_HELP}
  task list                      the agent's task list
  task add <text>                add a task (id t1, t2, ...)
  task start|done|remove <id>    move or drop one task
  task clear                     drop every task
  todo list                      the project's todo list
  todo add <text>                add a card for the user
  todo claim <id>                mark a card finished, awaiting the user
  report <title>                 report an incident
  incidents [action]             list or update
  threads find <words>           locate threads by words of their chat, title,
                                 project, branch or model, also those done,
                                 archived or deleted
  threads read <thread>          its conversation (--last <n>, --before <ms>; --entry <id> --offset <n>: the rest of a cut entry; --entry <id> --tool <id> [--offset <n>]: your own thread's tool output)
  send <to> <text>               write to a thread or your parent, steer a subagent
                                 or answer a message id. --wait waits for a coordination
                                 reply only. Use delegate wait for a child's result.
  threads log <thread>           what you and that thread said to each other
  threads wait [thread]          the next message (--timeout <s>, default 90)
  threads inbox                  every exchange and its delivery state
                                 <thread>: <thread-id>, <machine>/<thread-id>
  threads contacts               other owners' Boites linked as contacts
  threads ask <text>             ask the Contacts mochi for a contact's thread
                                 (--contact <c>, --to <c>/<thread>, --new, --share);
                                 the answer names the thread to write to
  contacts [help]                the Contacts mochi's own commands
${BOT_HELP}
  --request-id <id>              reuse to retry send or delegate spawn
  delegate models                models, reasoning levels and speeds a subagent can use
                                 (--refresh: read again; --machine <name>: another
                                 machine's, for thread new or spawn --machine --model)
  delegate spawn <brief>         give a subagent a bounded job and get its result
                                 (--model <provider/model>, --effort <level>,
                                 --speed <tier>, --title <title>, --profile <id>,
                                 --worktree from your HEAD or the mochi's project).
                                 Use --context light|neutral, --keep|--drop <parts>,
                                 --tools <Tool,...>, --rules <text>|--rules-file <path>.
                                 Use --drop guides for self-contained briefs. Mochis use
                                 --project <p> to work in an active project. A mochi
                                 using --machine <name> must name the project there.
  delegate list [--details]      every subagent, workflow and council: state, model, time
  delegate council <request>     independent read-only answers with scores /10 in one message
                                 (--models <model>[:<effort>],... from delegate models,
                                 --effort <level> (xhigh) for other members,
                                 --request-file <path>, repeat --role <member>=<text>,
                                 --timeout <minutes> per round (30)).
  delegate council again <id> [<what changed>]
                                 one more round: the same members, efforts and roles,
                                 from zero (--send-changes sends them what changed,
                                 --request-file <path> replaces the request)
  delegate council table <id>    the "Council review" section with every round's scores
  delegate stop [thread-id]      stop one subagent or council (cnl_...), or all of them
  delegate resume [thread-id]    continue stopped subagents, or one, and the
                                 workflows a pause or a restart held
  delegate wait [thread-id]      block until children finish or one asks something
                                 (--timeout <s>, default 600, max 3600); only with
                                 nothing else to do
  delegate result <child> <turn> [offset] [--limit <characters>]
                                 read a bounded page of full assistant text
  delegate profiles              the owner's named routes
  workflow help                  the plan format, with an example
  workflow check|run <plan>      validate, or start, a JSON plan (file or inline)
  workflow list                  runs of this thread
  workflow show <run-id> [<step-or-execution>|--details]
                                 status by default, a selected result or the full run on request
  workflow extend <run-id> <steps>
  workflow edit|skip|continue <run-id> ...
  workflow pause|resume|stop <run-id>
  workflow retry <run-id> [step]
  workflow output <json>         a step's structured result, checked on the spot
  workflow templates             plans kept for this project
  workflow save <name> <plan|run-id>
  workflow start <template>      run a kept plan by name or id

  Outside a thread, threads, thread, questions, answer, permissions, allow,
  deny and projects need no --thread. Owners prompt any thread. Mochis
  send messages as themselves in active projects.

  --core <url>                   another core, with its token in BOITE_TOKEN
                                 (an owner token, or a paired device's session)
  --thread <id> --data-dir <dir> --channel <stable|dev>
                                 drive a thread from outside it, as the owner
  --                             ends Boite's flags: the words after it are the command's`;

export const DEFAULT_HELP = new Set(['app', 'bot', 'contacts', 'design', 'secret', 'view', 'window', 'workflow']);
const FAMILY_HELP = {
  browser: 'BROWSER_HELP', contacts: 'CONTACTS_HELP', logs: 'LOGS_HELP',
  transcripts: 'TRANSCRIPTS_HELP',
  secret: 'SECRET_HELP', view: 'VIEW_HELP', window: 'WINDOW_HELP', workflow: 'WORKFLOW_HELP',
} as const;

/** `boite help visuals`: a subject, not a command. The guide names it (`CHAT_VISUALS`); the Rust program prints the same text (`help/visuals.txt`). */
const VISUALS_HELP = `Visuals that the chat draws from your answer, with no command. Use them when asked
for a visual or when a picture explains better than text.

\`\`\`mermaid             flowchart, sequenceDiagram, xychart-beta with "quoted" labels, pie,
                       gantt, timeline, quadrantChart, sankey-beta, mindmap
TeX                    \`$$\` or backslash-parens, never single \`$\`
\`\`\`view                an interactive or animated page of HTML, SVG, CSS and script
                       (offline, app theme, no fixed color)

Lists, one item per line (prefer them to a view):
\`\`\`steps, \`\`\`options   \`title | detail\`
\`\`\`bars, \`\`\`stats      \`label | value | note\`
A leading \`* \` highlights one. Bars need numbers in units that compare (\`800 ms\`
and \`4.2 s\`). A block that does not fit stays code.

A larger page, or one kept as a file: boite view help.`;

const commandName = (command?: string): string => command === 'bot' ? 'mochi' : command ?? '';

/** Read the same command entries as the full manual, without its other families. */
/** The synopses of a command: a grouped name such as allow|deny is shown as the one asked for, and a prose
 * paragraph (from a capitalized line until the next synopsis with a description or a section break) is never one. */
function usageEntries(command: string, action?: string): string[] {
  let prose = false;
  return USAGE.split(/\n(?= {2}\S)/).flatMap(entry => {
    if (/^ {2}[A-Z]/.test(entry)) prose = true;
    else if (/^ {2}\S.*?\S {2,}\S/.test(entry)) prose = false;
    const inProse = prose;
    if (/\n\s*\n|\n\S/.test(entry)) prose = false;
    const [first, second] = entry.trim().split(/\s+/);
    if (inProse || !first?.split('|').includes(command) || (action !== undefined && !second?.split('|').includes(action))) return [];
    return ['boite ' + command + entry.trim().slice(first.length)];
  });
}

export async function cliHelp([command, action]: string[], version = CORE_VERSION): Promise<string> {
  if (command === undefined) return USAGE;
  if (command === 'visuals') return VISUALS_HELP;
  if (Object.hasOwn(GUESSED_COMMANDS, command)) throw new ShortUsage(`unknown command ${command}: it is ${GUESSED_COMMANDS[command]}`);
  if (!BUILTIN_COMMANDS.has(command)) throw new Usage(`unknown command ${command}`);
  if (command === 'device') return (await families()).deviceHelp(version);
  if (Object.hasOwn(FAMILY_HELP, command)) return (await families())[FAMILY_HELP[command as keyof typeof FAMILY_HELP]];
  if (command === 'report' || command === 'incidents') return (await import('./incidents-cli.ts')).INCIDENTS_HELP;
  if (command === 'desktop') return (await import('./desktop-cli.ts')).DESKTOP_HELP;
  if (command === 'design') return (await (await families()).designCli()).DESIGN_HELP;
  if (command === 'app') return (await (await families()).panelAppsCli()).APP_HELP;
  const name = commandName(command);
  if (name === 'mochi' && action === 'mail') return (await families()).MAIL_HELP;
  const entries = usageEntries(name, commandName(action) || undefined);
  return (entries.length ? entries : usageEntries(name)).join('\n\n') || 'usage: boite <command> [args] [--json]';
}

/** The one synopsis for a usage error: its action's, else the command's own form without an action (`ask <question>`,
 * `where`). A command made only of actions, asked with none or an unknown one, gets its help, never another action's line. */
function usageSynopsis(name: string, action?: string): string {
  const synopsis = (entry: string) => entry.split('\n')[0]!.split(/ {2,}/)[0]!;
  const named = action === undefined ? [] : usageEntries(name, commandName(action)).map(synopsis);
  const bare = usageEntries(name).map(synopsis).filter(line => !/^\S+ \S+ [^\s<[-]/.test(line));
  return named[0] ?? bare[0] ?? `boite ${name} <action> [args] [--json]`;
}

export function cliUsageError(io: CliIo, error: Usage, command = error.command, action = error.action): 2 {
  const name = commandName(command);
  const hint = name && BUILTIN_COMMANDS.has(name) ? `usage: ${usageSynopsis(name, action)}\nSee boite ${name} help.\n` : 'usage: boite <command> [args] [--json]\nSee boite help.\n';
  const message = error.message.split('\n')[0];
  io.err((message ? message + '\n' : '') + (error instanceof ShortUsage ? '' : hint));
  return 2;
}
