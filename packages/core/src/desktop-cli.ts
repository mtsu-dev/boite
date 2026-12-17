/**
 * `boite desktop`: the conversation's desktop. The core starts the desktop and
 * the apps on it, which outlive the turn; every other word goes to
 * agent-desktop, run here on that desktop: with its environment on Linux,
 * through the launcher onto the hidden desktop on Windows, and on macOS only
 * against the apps the conversation started (desktop/scope.ts).
 * The agent-desktop is the pinned build the core installs (desktop.tool), or
 * one on the agent's PATH when that install is refused. With Codex Computer
 * Use as the backend (the owner's setting on, the ChatGPT app's broker on
 * this machine), the other words are its tools instead (desktop/computer-use-cli.ts).
 * See docs/internals/desktop.md.
 */
import { DESKTOP_POINT, RpcErrorCode, VIRTUAL_DESKTOP_SIZE, type RpcResult, type VirtualDesktopApp, type VirtualDesktopSession, type VirtualDesktopSupport } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import type { CliIo } from './cli.ts';
import { Usage } from './cli-args.ts';
import { DESKTOP_MARK, withDesktopEnv } from './desktop/env.ts';
import { computerUseCall, computerUseHelp, resultLines } from './desktop/computer-use-cli.ts';
import { desktopExecCommand } from './desktop/launcher.ts';
import { descendants, flagValue, flagWords, parsePs, macosTargetProblem, ownedListing, sharedSessionRefusal, type ListedWindow } from './desktop/scope.ts';

export const DESKTOP_HELP = `boite desktop <command> [args]   backend: agent-desktop
  status                         this conversation's desktop, its apps, and what
                                 the machine lacks to start one
  start [--size WxH]             start it (${VIRTUAL_DESKTOP_SIZE.defaultWidth}x${VIRTUAL_DESKTOP_SIZE.defaultHeight} by default); run starts it too
  run <program> [args...]        start a GUI app on it, in the current folder; it
                                 outlives the turn, its output goes to a log file
                                 (macOS: an app name such as TextEdit, or a .app)
  env                            Linux: export lines for one command of yours, in a
                                 subshell: (eval "$(boite desktop env)"; bun test)
  stop                           stop the desktop and every app on it
  point "<instruction>" [--timeout <s>] [--until done|release]
                                 Linux, with the owner's Dexter pointer on: a Dexter-1
                                 server moves the mouse until the instruction is done,
                                 for a target with no @ref or a ref action that failed
                                 ("Drag the Apple card to the Basket box"). Clicks,
                                 right-clicks, double-clicks and drags; not scrolling,
                                 which stays with agent-desktop scroll / scroll-to
  <agent-desktop command>        anything else runs agent-desktop on the desktop:
    list-apps                              the names --app takes, not always the program's
    snapshot --app <name> -i --compact     the accessibility tree with @refs
    click @ref | type @ref "text" | press ctrl+s | set-value @ref "v"
    type --headed @ref "text"              Linux: real keys, safe on this private display,
                                           for a web field with no text action of its own
    find --role button --name Save | wait --text Done
    screenshot --app <name> shot.png       then boite attach shot.png, from this folder
    skills get desktop                     agent-desktop's own guide, in boite desktop words
Linux: Xvfb in memory, openbox, its own D-Bus and accessibility bus; nothing
reaches the user's screen, keyboard or speakers. Windows: a hidden desktop of
the user's session, which no screen shows. macOS: the apps run in the
background among the user's own, and agent-desktop reaches only them. On
Windows and macOS input is semantic only: no --headed, press, type, focus,
clipboard or notifications, since those are the user's; use set-value and
click. Refs come from the last snapshot. Boite installs agent-desktop itself
the first time. Archiving the conversation stops the desktop.
With the owner's codexComputerUse setting on and the ChatGPT app's Codex
Computer Use on this Windows or macOS machine, that broker is the backend
instead: boite desktop status names it, boite desktop help lists its commands.`;

type DesktopStatus = RpcResult<'desktop.status'>;

/** The help of the backend the next command uses; agent-desktop's when the core cannot say. */
export async function desktopHelp(client: CoreClient, threadId: string): Promise<string> {
  try {
    const status = await client.call('desktop.status', { threadId });
    const support = status.computerUse?.support;
    if (status.backend === 'codex-computer-use' && support?.available) return computerUseHelp(support.platform);
  } catch {
    // An older core, or none: the agent-desktop help still holds.
  }
  return DESKTOP_HELP;
}

/** Which backend runs, and why Codex Computer Use does not while the setting is on. */
function backendLines(status: DesktopStatus): string[] {
  const computerUse = status.computerUse;
  if (status.backend === 'codex-computer-use' && computerUse?.support.available) {
    const broker = computerUse.broker;
    return [
      `backend: Codex Computer Use (${computerUse.support.platform === 'macos' ? 'macOS' : 'Windows'}, ${computerUse.support.version})`,
      broker ? `broker: running since ${new Date(broker.startedAt).toISOString()}, ${broker.calls} command${broker.calls === 1 ? '' : 's'}` : 'broker: starts with the first command',
    ];
  }
  return ['backend: agent-desktop', ...(computerUse && !computerUse.support.available ? [`Codex Computer Use unavailable: ${computerUse.support.reason}`] : [])];
}

/** The Dexter pointer while the owner's setting is on: where `point` goes, or why it cannot run. */
function pointerLines(status: DesktopStatus): string[] {
  const pointer = status.pointer;
  if (!pointer) return [];
  if (!pointer.available) return [`point unavailable: ${pointer.reason ?? 'no reason given'}`];
  return [`point: Dexter server${pointer.url ? ` ${pointer.url}` : ''}, ${pointer.keySaved ? 'key saved' : 'no key saved'}`];
}

/** agent-desktop commands that read no desktop. */
const OFFLINE = new Set(['skills', 'version', 'help', '--help', '-h', '--version', '-V']);

export interface DesktopCliResult {
  lines: string[];
  value: unknown;
  /** agent-desktop's own output and exit code, printed as it gave them. */
  output?: { stdout: string; stderr: string; exitCode: number };
}

function supportLines(support: VirtualDesktopSupport): string[] {
  return support.available ? [] : [`no virtual desktop on this machine: ${support.reason ?? 'no reason given'}`];
}

function appLine(app: VirtualDesktopApp): string {
  return `  pid ${app.pid}  ${app.exitCode === null ? 'running' : `exited ${app.exitCode}`}  ${app.command}\n    log: ${app.log}`;
}

/** A core from before Windows and macOS sends no kind: every desktop it runs is a Linux one. */
export function withKind<T extends VirtualDesktopSession | null>(session: T): T {
  return session && !session.kind ? { ...session, kind: 'x11' } : session;
}

function desktopLine(session: VirtualDesktopSession): string {
  if (session.kind === 'macos') return 'desktop: background of the user\'s session (macOS)';
  if (session.kind === 'session') return 'desktop: the user\'s own session (Windows, Codex Computer Use)';
  return `desktop: ${session.kind === 'windows' ? `hidden ${session.display}` : session.display} ${session.width}x${session.height}`;
}

function sessionLines(session: VirtualDesktopSession): string[] {
  return [desktopLine(session), ...(session.apps.length ? ['apps:', ...session.apps.map(appLine)] : ['apps: none'])];
}

/** POSIX shell words, as `eval` reads them back. */
const quote = (value: string) => /^[\w.:/=@,+-]+$/.test(value) ? value : `'${value.replaceAll("'", `'\\''`)}'`;

/** Where agent-desktop is on the agent's PATH, or null. */
export function findAgentDesktop(env: CliIo['env']): string | null {
  return Bun.which('agent-desktop', { PATH: env['PATH'] ?? env['Path'] ?? '' });
}

/**
 * The pinned agent-desktop Boite installs. One on PATH only when the core could
 * not install it, or is too old to know desktop.tool; never past a refusal, such
 * as the machine policy turning the desktop off.
 */
async function agentDesktopBinary(io: CliIo, client: CoreClient, threadId: string): Promise<string> {
  try {
    return (await client.call('desktop.tool', { threadId })).path;
  } catch (error) {
    const code = (error as { rpc?: { code?: number } }).rpc?.code;
    const own = code === RpcErrorCode.Unavailable || code === RpcErrorCode.MethodNotFound ? findAgentDesktop(io.env) : null;
    if (own) return own;
    throw error;
  }
}

/**
 * agent-desktop's guides and help name its own command; here the same words
 * go through `boite desktop`, which aims them at this conversation's desktop.
 * Only a command form is rewritten: in code or `$(...)`, at an indented line
 * start (a JSON-escaped `\n` included) or after `Usage: `.
 */
export function inBoiteWords(text: string): string {
  // Not `mcp` or `sandbox`: boite desktop refuses them, so the guide keeps naming agent-desktop's own.
  return text.replace(/(`|\$\(|(?:^|\\n)[ \t]*|Usage: )agent-desktop (?!(?:mcp|sandbox)\b)(?=[\w@<[-])/gm, '$1boite desktop ');
}

function size(rest: string[]): { width?: number; height?: number } {
  const at = rest.indexOf('--size');
  if (at === -1) return {};
  const match = /^(\d+)x(\d+)$/.exec(rest[at + 1] ?? '');
  if (!match) throw new Usage('desktop start --size takes WIDTHxHEIGHT, such as 1280x800');
  rest.splice(at, 2);
  return { width: Number(match[1]), height: Number(match[2]) };
}

function done(rest: string[]): void {
  if (rest.length > 0) throw new Usage(`desktop does not take ${rest[0]}\n${DESKTOP_HELP}`);
}

/** agent-desktop's own bound on a `--stdin` text (`src/cli_args/stdin.rs`). */
const STDIN_LIMIT = 128 * 1024;

async function agentDesktop(binary: string, args: string[], io: CliIo, env: Record<string, string> | null, session: VirtualDesktopSession | null = null): Promise<DesktopCliResult> {
  const command = [binary, ...args];
  // `--stdin` keeps a text out of the command line and agent-desktop's output: hand it the caller's pipe.
  const piped = env !== null && flagWords(args).includes('--stdin');
  if (piped && (!io.stdin || io.stdinIsTerminal)) throw new Error(`${args[0]} --stdin reads text piped or redirected from a file, which this caller does not provide`);
  const text = piped ? new TextEncoder().encode(await io.stdin!(STDIN_LIMIT)) : null;
  if (text && text.byteLength > STDIN_LIMIT) throw new Error(`${args[0]} --stdin takes at most ${STDIN_LIMIT} bytes; ${text.byteLength} were piped`);
  const child = Bun.spawn({
    cmd: session?.kind === 'windows' ? desktopExecCommand(`WinSta0\\${session.display}`, command) : command,
    cwd: io.cwd,
    env: env ? withDesktopEnv(io.env, env) : io.env,
    windowsHide: true,
    stdin: text ?? 'ignore',
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const [raw, rawErr, exitCode] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  // Guides and help only: an app's own text in a snapshot stays as the app wrote it.
  const words = env === null;
  const stdout = words ? inBoiteWords(raw) : raw;
  const stderr = words ? inBoiteWords(rawErr) : rawErr;
  return { lines: [stdout.trimEnd()], value: { stdout, stderr, exitCode }, output: { stdout, stderr, exitCode } };
}

/** macOS: the pids of the desktop's running apps and every process under them. */
function macosOwned(session: VirtualDesktopSession): Set<number> {
  const roots = session.apps.filter(app => app.exitCode === null).map(app => app.pid);
  const ps = Bun.spawnSync({ cmd: ['ps', '-axo', 'pid=,ppid='], stdout: 'pipe', stderr: 'ignore' });
  return descendants(roots, parsePs(ps.stdout.toString()));
}

/**
 * macOS: agent-desktop against the user's session, checked first to aim at
 * the conversation's apps, its app and window lists cut to them.
 */
async function macosAgentDesktop(binary: string, args: string[], io: CliIo, session: VirtualDesktopSession): Promise<DesktopCliResult> {
  const owned = macosOwned(session);
  let windows: ListedWindow[] = [];
  if (args[0] === 'close-app' || flagValue(args, '--app') !== null || flagValue(args, '--window-id') !== null) {
    const listed = await agentDesktop(binary, ['list-windows'], io, session.env, session);
    try { windows = (JSON.parse(listed.output!.stdout) as { data?: ListedWindow[] }).data ?? []; } catch { windows = []; }
  }
  const problem = macosTargetProblem(args, windows, owned);
  if (problem) throw new Error(problem);
  const result = await agentDesktop(binary, args, io, session.env, session);
  if (args[0] !== 'list-apps' && args[0] !== 'list-windows') return result;
  const stdout = ownedListing(result.output!.stdout, owned);
  return { ...result, lines: [stdout.trimEnd()], value: { ...(result.value as object), stdout }, output: { ...result.output!, stdout } };
}

export async function desktopCommand(args: string[], io: CliIo, client: CoreClient, threadId: string): Promise<DesktopCliResult> {
  const [command = 'status', ...rest] = args;
  switch (command) {
    case 'help': {
      const help = await desktopHelp(client, threadId);
      return { lines: [help], value: { help } };
    }
    case 'status': {
      done(rest);
      const read = await client.call('desktop.status', { threadId });
      const status = { ...read, session: withKind(read.session), backend: read.backend ?? 'agent-desktop' };
      const codex = status.backend === 'codex-computer-use';
      return { lines: [...backendLines(status), ...pointerLines(status), ...(codex ? [] : supportLines(status.support)), ...(status.session ? sessionLines(status.session) : ['desktop: not started'])], value: status };
    }
    case 'start': {
      const wanted = size(rest);
      done(rest);
      const session = withKind((await client.call('desktop.start', { threadId, ...wanted })).session);
      return { lines: sessionLines(session), value: { session } };
    }
    case 'run': {
      const words = rest[0] === '--' ? rest.slice(1) : rest;
      if (words.length === 0) throw new Usage('desktop run needs a program, such as: boite desktop run gnome-calculator');
      const { app, session: sent } = await client.call('desktop.run', { threadId, command: words, cwd: io.cwd });
      const session = withKind(sent);
      const state = app.exitCode === null ? `running as pid ${app.pid} on ${session.display}` : `exited at once with code ${app.exitCode}; its output is in ${app.log}`;
      return { lines: [`${app.command}: ${state}`, ...(app.exitCode === null ? [`log: ${app.log}`] : [])], value: { app, session } };
    }
    case 'env': {
      done(rest);
      const session = withKind((await client.call('desktop.status', { threadId })).session);
      if (!session) throw new Error('no desktop yet: boite desktop start');
      if (session.kind !== 'x11') throw new Error('env is for a Linux desktop: an environment puts no window on this one; start the program with boite desktop run');
      // Without the mark: a shell that exports it would have its own commands, `boite desktop stop` included, killed by the stop.
      const env = Object.fromEntries(Object.entries(session.env).filter(([key]) => key !== DESKTOP_MARK));
      const lines = Object.entries(env).map(([key, value]) => value === '' ? `unset ${key}` : `export ${key}=${quote(value)}`);
      return { lines, value: { env } };
    }
    case 'point':
      return pointCommand(rest, client, threadId);
    case 'stop': {
      done(rest);
      const { stopped } = await client.call('desktop.stop', { threadId });
      return { lines: [stopped ? 'desktop stopped' : 'no desktop was running'], value: { stopped } };
    }
    default: {
      // Words after `--` are text (`type @ref -- --help`), never a request for help.
      const flags = rest.includes('--') ? rest.slice(0, rest.indexOf('--')) : rest;
      if (OFFLINE.has(command) || flags.includes('--help') || flags.includes('-h')) return agentDesktop(await agentDesktopBinary(io, client, threadId), args, io, null);
      const status = await client.call('desktop.status', { threadId });
      const codex = status.computerUse?.support;
      if (status.backend === 'codex-computer-use' && codex?.available) return computerUseCommand(command, rest, codex.platform, client, threadId);
      const { session: sent, support } = status;
      const session = withKind(sent);
      // The policy can turn the desktop off while one runs: nothing more acts on it, only stop.
      if (!support.available) throw new Error(supportLines(support)[0]!);
      if (!session) throw new Error('no desktop yet: boite desktop run <app> starts one with the app');
      const refusal = sharedSessionRefusal(session.kind, args);
      if (refusal) throw new Error(refusal);
      const binary = await agentDesktopBinary(io, client, threadId);
      if (session.kind === 'macos') return macosAgentDesktop(binary, args, io, session);
      return agentDesktop(binary, args, io, session.env, session);
    }
  }
}

/** One Codex Computer Use command: text and image paths, the exit code 1 when the broker refused the action. */
async function computerUseCommand(command: string, rest: string[], platform: 'macos' | 'windows', client: CoreClient, threadId: string): Promise<DesktopCliResult> {
  const call = computerUseCall(command, rest, platform);
  const result = await client.call('desktop.computerUse', { threadId, tool: call.tool, arguments: call.arguments });
  const lines = resultLines(result);
  if (call.json) {
    const stdout = `${JSON.stringify(result)}\n`;
    return { lines: [stdout.trimEnd()], value: result, output: { stdout, stderr: '', exitCode: result.isError ? 1 : 0 } };
  }
  if (!result.isError) return { lines, value: result };
  return { lines, value: result, output: { stdout: '', stderr: `${lines.join('\n') || `${call.tool} failed`}\n`, exitCode: 1 } };
}

/** `point "<instruction>" [--timeout <s>] [--until done|release]`: exit code 1 unless the instruction ended done. */
async function pointCommand(rest: string[], client: CoreClient, threadId: string): Promise<DesktopCliResult> {
  const words: string[] = [];
  let timeoutSeconds: number | undefined, until: 'done' | 'release' | undefined;
  for (let at = 0; at < rest.length; at++) {
    const word = rest[at]!;
    if (word === '--timeout') {
      const value = Number(rest[++at]);
      if (!Number.isFinite(value) || value < 1 || value > DESKTOP_POINT.maxTimeoutSeconds) throw new Usage(`desktop point --timeout takes 1 to ${DESKTOP_POINT.maxTimeoutSeconds} seconds`);
      timeoutSeconds = value;
    } else if (word === '--until') {
      const value = rest[++at];
      if (value !== 'done' && value !== 'release') throw new Usage('desktop point --until takes done (the server says the instruction is done) or release (the first button release)');
      until = value;
    } else if (word === '--') {
      words.push(...rest.slice(at + 1));
      break;
    } else words.push(word);
  }
  const instruction = words.filter(Boolean).join(' ').trim();
  if (!instruction) throw new Usage('desktop point needs an instruction, such as: boite desktop point "Click the Save button"');
  const result = await client.call('desktop.point', { threadId, instruction, ...(timeoutSeconds === undefined ? {} : { timeoutSeconds }), ...(until ? { until } : {}) });
  const line = `${result.end} in ${result.seconds.toFixed(2)} s, ${result.steps} model step${result.steps === 1 ? '' : 's'}, ${result.frames} frame${result.frames === 1 ? '' : 's'}${result.model ? ` (${result.model})` : ''}`;
  const ok = result.end === 'complete' || result.end === 'released';
  if (ok) return { lines: [line], value: result };
  const hint = result.end === 'impossible' ? 'the model found no way to do it here' : result.end === 'timed out' ? 'check the screen with boite desktop screenshot before trying again' : 'the turn ended or the desktop stopped';
  return { lines: [line], value: result, output: { stdout: `${line}\n`, stderr: `${hint}\n`, exitCode: 1 } };
}
