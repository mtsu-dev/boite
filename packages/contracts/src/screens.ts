import type { MobileDeviceStreamChunk } from './mobile-devices';

/**
 * The screen an agent has a program on, a game most often, on a machine whose system gives it one
 * (docs/internals/screens.md). A conversation has none, one, or several at once; each run of a program is
 * another screen with another id.
 */
export interface AgentScreen {
  id: string;
  /** The command that runs there. */
  title: string;
  /** The screen's pixels: the space input coordinates use. */
  width: number;
  height: number;
  since: number;
  /** Who has the mouse and the keyboard: what `screens.take` answered them. Absent while everybody only watches. */
  hand?: string;
}

/**
 * The screen as H.264, or as JPEGs for a client that plays no film. `ended`: the program is over, and its screen
 * with it. `failed`: there is no picture, with `reason`; asking again later tries again.
 */
export interface AgentScreenStream {
  screenId: string;
  state: 'starting' | 'live' | 'ended' | 'failed';
  reason?: string;
  /** Names one run of the encoder: another id means start again from `chunks[0]`, which is then a key frame. */
  id?: string;
  /** The WebCodecs codec string (`avc1.42c01f`), or `jpeg` when each chunk is a whole picture by itself. */
  codec?: string;
  /** The film's pixels, which can be fewer than the screen's. */
  width?: number;
  height?: number;
  screen?: { width: number; height: number };
  /** Live only: what came after `after`, or from the last key frame. Empty when nothing new came within the wait. */
  chunks: MobileDeviceStreamChunk[];
}

/** What a mouse or a keyboard does, in pixels of the screen. */
export type AgentScreenInput =
  | { kind: 'move'; x: number; y: number }
  /** 1 is the left button, 2 the middle one, 3 the right one. */
  | { kind: 'button'; button: 1 | 2 | 3; down: boolean; x: number; y: number }
  /** Whole wheel notches: positive `dy` shows what is below. */
  | { kind: 'scroll'; x: number; y: number; dx: number; dy: number }
  /** A key goes down or up by its X11 name (`w`, `Shift_L`, `space`) or as one character. */
  | { kind: 'key'; key: string; down: boolean }
  | { kind: 'text'; text: string };

export const SCREEN_TEXT_MAX = 500;
/** Notches of one scroll input on each axis. */
export const SCREEN_SCROLL_MAX = 16;
/** Inputs of one call. */
export const SCREEN_INPUTS_MAX = 64;

export interface ScreensRpcMethods {
  'screens.list': { params: { threadId: string }; result: { screens: AgentScreen[] } };
  /**
   * Long-polled: the core answers once chunks after `after` exist or about a second has passed. Nothing is
   * captured before the first call nor a few seconds after the last one, and everybody who watches shares one film.
   */
  'screens.stream': {
    params: { threadId: string; screenId: string; pictures?: boolean; after?: { id: string; seq: number } };
    result: AgentScreenStream;
  };
  /** Takes the mouse and the keyboard, from whoever had them. They go back with the connection, or once the caller watches no more. */
  'screens.take': { params: { threadId: string; screenId: string }; result: { hand: string } };
  'screens.input': { params: { threadId: string; screenId: string; hand: string; inputs: AgentScreenInput[] }; result: { ok: true } };
  /** Every key and button still down goes up. */
  'screens.release': { params: { threadId: string; screenId: string; hand: string }; result: { ok: true } };
}

export interface ScreensRpcEvents {
  /** For the clients subscribed to the conversation: its screens now. */
  'screens.changed': { threadId: string; screens: AgentScreen[] };
}

const pixel = (n: unknown) => typeof n === 'number' && Number.isInteger(n) && n >= 0 && n <= 16384;
const notches = (n: unknown) => typeof n === 'number' && Number.isInteger(n) && Math.abs(n) <= SCREEN_SCROLL_MAX;

/** What is wrong with an input, without a word of what was typed. */
export function screenInputError(input: AgentScreenInput): string | null {
  if (!input || typeof input !== 'object') return 'screen input must be an object';
  switch (input.kind) {
    case 'move': return pixel(input.x) && pixel(input.y) ? null : 'move needs x and y in screen pixels, integers from 0 to 16384';
    case 'button': return [1, 2, 3].includes(input.button) && typeof input.down === 'boolean' && pixel(input.x) && pixel(input.y)
      ? null : 'button needs a button from 1 to 3 and x and y in screen pixels';
    case 'scroll': return pixel(input.x) && pixel(input.y) && notches(input.dx) && notches(input.dy)
      ? null : `scroll needs x and y in screen pixels and dx and dy in whole notches, from -${SCREEN_SCROLL_MAX} to ${SCREEN_SCROLL_MAX}`;
    case 'key': return typeof input.key === 'string' && typeof input.down === 'boolean' && (/^[A-Za-z0-9_]{1,32}$/.test(input.key) || /^\P{Cc}$/u.test(input.key))
      ? null : 'key needs the X11 name of a key or one character';
    case 'text': return typeof input.text === 'string' && input.text.length > 0 && input.text.length <= SCREEN_TEXT_MAX && !/\p{Cc}/u.test(input.text)
      ? null : `text must be 1 to ${SCREEN_TEXT_MAX} characters with no control characters`;
    default: return 'unsupported screen input';
  }
}
