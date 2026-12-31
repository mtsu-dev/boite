/**
 * A conversation's desktop, where an agent runs GUI apps and drives them
 * through agent-desktop (docs/internals/desktop.md). On Linux it is an X server in memory
 * with a window manager and the accessibility bus; on Windows a hidden desktop
 * of the user's session that no screen shows; on macOS the apps run in the
 * background of the user's session and the agent reaches only those.
 */

import type { CodexComputerUsePlatform } from './codex-computer-use';

/**
 * `x11`: a private display; nothing reaches the user's screen.
 * `windows`: a hidden desktop; no window, keyboard or mouse of the user's.
 * `macos`: the user's session, background apps only, no focus, keys or cursor.
 * `session`: Windows with Codex Computer Use: the user's own desktop, where
 * the broker sends real input, so apps start there and not on a hidden one.
 */
export type VirtualDesktopKind = 'x11' | 'windows' | 'macos' | 'session';

/**
 * What drives the apps. `agent-desktop`: the accessibility tree through the
 * agent-desktop CLI, on the desktop above. `codex-computer-use`: OpenAI's
 * Codex Computer Use broker from the ChatGPT desktop app (Windows and macOS),
 * which the core runs; no model runs in it, the agent chooses every action.
 */
export type DesktopBackend = 'agent-desktop' | 'codex-computer-use';

/** Whether this machine has the official Codex Computer Use, and why not. */
export type CodexComputerUseSupport =
  | { available: true; platform: CodexComputerUsePlatform; version: string }
  | { available: false; reason: string };

/** Codex Computer Use as `desktop.status` reports it, present while the `codexComputerUse` setting is on. */
export interface CodexComputerUseStatus {
  support: CodexComputerUseSupport;
  /** The broker the core runs for this conversation, or null until its first command and after a stop. */
  broker: { startedAt: number; calls: number } | null;
}

/** A screenshot the broker returned, saved by the core as a file instead of text. */
export interface CodexComputerUseImage {
  /** Absolute path in the conversation's temporary folder. */
  path: string;
  mimeType: string;
  bytes: number;
}

/** What one broker tool answered, with its images written to files. */
export interface CodexComputerUseResult {
  tool: string;
  platform: CodexComputerUsePlatform;
  /** The broker refused or failed the action; `text` says why. */
  isError: boolean;
  /** The text blocks of the answer, joined by blank lines. */
  text: string;
  images: CodexComputerUseImage[];
  /** The broker's structured answer, each image in it replaced by `{ type: 'image', path }`. */
  structured?: unknown;
  /** The approval cards this call showed. */
  approvals: number;
}

/**
 * The Dexter pointer (`dexter-pointer` experiment) as `desktop.status`
 * reports it while the `dexterPointer` setting is on: whether `point` can run
 * here, and why not. Never the key, only whether one is saved.
 */
export interface DesktopPointerStatus {
  available: boolean;
  reason?: string;
  /** The server address for the owner only. Null for other callers or when unset. */
  url: string | null;
  keySaved: boolean;
}

/**
 * How a `point` ended. `complete` and `impossible`: the server said the
 * instruction is done or cannot be done. `released`: the first button release
 * ended it (`until: 'release'`). `timed out`: the timeout came first.
 * `stopped`: the desktop stopped, the turn ended or the core stopped.
 */
export type DesktopPointEnd = 'complete' | 'impossible' | 'released' | 'timed out' | 'stopped';

export interface DesktopPointResult {
  end: DesktopPointEnd;
  /** Model answers played. */
  steps: number;
  /** Frames sent to the server. */
  frames: number;
  /** From the instruction sent to the last button released. */
  seconds: number;
  /** The model the server names, when it names one. */
  model?: string;
}

/** Bounds of `desktop.point`. */
export const DESKTOP_POINT = { defaultTimeoutSeconds: 30, maxTimeoutSeconds: 120, maxInstructionChars: 500 } as const;

/** Whether this machine can start one, and why not, phrased for the person who would install the tools. */
export interface VirtualDesktopSupport {
  available: boolean;
  reason?: string;
  /** The programs not found, by the name a package manager knows them. */
  missing?: string[];
}

/** A program started on the desktop with `desktop.run`. */
export interface VirtualDesktopApp {
  pid: number;
  /** The command as given, joined with spaces, at most 200 characters. */
  command: string;
  startedAt: number;
  /** Null while it runs. */
  exitCode: number | null;
  /** Absolute path of the file holding its stdout and stderr, the first 1 MB of the run. */
  log: string;
}

export interface VirtualDesktopSession {
  kind: VirtualDesktopKind;
  /** The X display (`:3`), a hidden Windows desktop (`boite-<id>`), `session` for Codex Computer Use on Windows, or `background` on macOS. */
  display: string;
  width: number;
  height: number;
  startedAt: number;
  /**
   * What a program needs to reach the desktop. On Linux: DISPLAY, XAUTHORITY,
   * the D-Bus session, the accessibility switches, a private HOME with XDG
   * folders and silenced sound. Everywhere: agent-desktop's state folder and
   * the desktop's mark. Keys whose value is empty are to be removed from the
   * environment.
   */
  env: Record<string, string>;
  apps: VirtualDesktopApp[];
}

export const VIRTUAL_DESKTOP_SIZE = { min: 320, max: 3840, defaultWidth: 1280, defaultHeight: 800 } as const;
/** `desktop.run` limits: words of one command and characters of one word. */
export const VIRTUAL_DESKTOP_COMMAND = { words: 256, chars: 32_768 } as const;
/** Apps a desktop remembers; the oldest that exited goes first. */
export const VIRTUAL_DESKTOP_APPS_MAX = 32;

export interface DesktopRpcMethods {
  /** What this conversation's desktop runs, or null, and whether the machine can start one. */
  'desktop.status': {
    params: { threadId: string };
    result: {
      support: VirtualDesktopSupport;
      session: VirtualDesktopSession | null;
      /** What the next command drives the apps with. Missing from older cores: agent-desktop. */
      backend?: DesktopBackend;
      /** Present while the `codexComputerUse` setting is on: why it is not the backend, or the broker it runs. */
      computerUse?: CodexComputerUseStatus;
      /** Present while the `dexterPointer` setting is on. */
      pointer?: DesktopPointerStatus;
    };
  };
  /** Starts the conversation's desktop, or returns the one it has. */
  'desktop.start': { params: { threadId: string; width?: number; height?: number }; result: { session: VirtualDesktopSession } };
  /**
   * Starts `command` on the desktop, starting the desktop first if needed, in
   * `cwd` (absolute). It outlives the turn and stops with the desktop.
   */
  'desktop.run': { params: { threadId: string; command: string[]; cwd: string }; result: { app: VirtualDesktopApp; session: VirtualDesktopSession } };
  /** Stops the desktop and everything started on it. */
  'desktop.stop': { params: { threadId: string }; result: { stopped: boolean } };
  /**
   * The agent-desktop binary the CLI runs, which Boite downloads (a pinned
   * release, checked by digest) the first time a conversation needs it.
   * Refused under the `agentDesktop` policy or without the desktop's
   * programs; unavailable when the download or the install failed.
   */
  'desktop.tool': { params: { threadId: string }; result: { path: string; version: string } };
  /**
   * One tool of the Codex Computer Use broker for the conversation, which the
   * core starts on the first call and keeps until the desktop stops. Refused
   * unless `desktop.status` names `codex-computer-use` as the backend. A
   * request of the broker to use an app becomes the conversation's permission
   * card; declined, or still open when the turn ends, the call fails.
   */
  'desktop.computerUse': { params: { threadId: string; tool: string; arguments: Record<string, unknown> }; result: CodexComputerUseResult };
  /**
   * Plays one plain instruction with the mouse on the conversation's Linux
   * desktop: the core streams its frames to the Dexter server of the
   * `dexterPointerUrl` setting and plays the pointer rows it answers until the
   * server says the instruction is done, the first release with
   * `until: 'release'`, or the timeout. Every button is released at the end.
   * Refused unless `desktop.status` reports `pointer.available`.
   */
  'desktop.point': {
    params: { threadId: string; instruction: string; timeoutSeconds?: number; until?: 'done' | 'release' };
    result: DesktopPointResult;
  };
  /**
   * The owner saves (a string) or removes (null) the Dexter server key,
   * kept in an owner-only file of the data folder, never in the settings.
   * A key never leaves a private network in plain. Answers whether one is saved;
   * without `key`, only answers.
   */
  'desktop.pointerKey': { params: { key?: string | null }; result: { keySaved: boolean } };
}

/** The one problem with a desktop size, or null. */
export function virtualDesktopSizeError(width: unknown, height: unknown): string | null {
  const ok = (value: unknown) => value === undefined || (Number.isInteger(value) && (value as number) >= VIRTUAL_DESKTOP_SIZE.min && (value as number) <= VIRTUAL_DESKTOP_SIZE.max);
  return ok(width) && ok(height) ? null : `width and height must be whole pixels from ${VIRTUAL_DESKTOP_SIZE.min} to ${VIRTUAL_DESKTOP_SIZE.max}`;
}

/** The one problem with a command to run, or null. */
export function virtualDesktopCommandError(command: unknown): string | null {
  if (!Array.isArray(command) || command.length === 0 || command.length > VIRTUAL_DESKTOP_COMMAND.words) return `command must be 1 to ${VIRTUAL_DESKTOP_COMMAND.words} words`;
  if (!command.every(word => typeof word === 'string' && word.length <= VIRTUAL_DESKTOP_COMMAND.chars && !word.includes('\0'))) return `each word of command must be text of at most ${VIRTUAL_DESKTOP_COMMAND.chars} characters with no NUL`;
  return (command[0] as string).length > 0 ? null : 'command must start with a program';
}
