import { SCREEN_INPUTS_MAX, SCREEN_SCROLL_MAX, SCREEN_TEXT_MAX, type AgentScreenInput } from '@boite/contracts';

/**
 * The mouse and the keyboard of an agent's screen while the person has them (docs/internals/screens.md): what is
 * down, and what is on its way. Everything leaves in the order it was done, several calls at once so that a slow
 * link does not hold a key back; while they are out, only the latest move waits.
 */
export interface ScreenHand {
  /** Where the pointer is, and the buttons it holds as `PointerEvent.buttons` says them: what changed goes down or up there. */
  point(at: ScreenPoint, buttons: number): void;
  /** Turns of the wheel in notches, kept until they make whole ones. */
  scroll(at: ScreenPoint, dx: number, dy: number): void;
  key(name: string, down: boolean): void;
  text(value: string): void;
  /** Whether a button is down: the pointer is then followed outside the picture as well. */
  readonly pressed: boolean;
  /** Every key and button goes up. */
  lift(): void;
  /** Nothing more is sent. The core lets go of what was down. */
  stop(): void;
}
export interface ScreenPoint { x: number; y: number }

const FLYING_MAX = 4;
/** What the pointer does within a frame, or the wheel within two, leaves as one. */
const MOVE_MS = 16, WHEEL_MS = 40;
/** The bits of `PointerEvent.buttons` and the buttons of X11. */
const BUTTONS = [[1, 1], [4, 2], [2, 3]] as const;

export function screenHand(send: (inputs: AgentScreenInput[]) => Promise<unknown>, failed: (cause: unknown) => void): ScreenHand {
  let waiting: AgentScreenInput[] = [], flying = 0, stopped = false, buttons = 0, at: ScreenPoint = { x: 0, y: 0 };
  let moving: ReturnType<typeof setTimeout> | undefined, turning: ReturnType<typeof setTimeout> | undefined, turned = { dx: 0, dy: 0 };
  const keys = new Set<string>();

  function flush(): void {
    clearTimeout(moving);
    moving = undefined;
    while (!stopped && waiting.length && flying < FLYING_MAX) {
      const inputs = waiting.slice(0, SCREEN_INPUTS_MAX);
      waiting = waiting.slice(SCREEN_INPUTS_MAX);
      flying++;
      send(inputs).catch(cause => { if (!stopped) failed(cause); }).finally(() => { flying--; flush(); });
    }
  }
  function does(input: AgentScreenInput): void {
    if (stopped) return;
    if (input.kind === 'move') {
      if (waiting.at(-1)?.kind === 'move') waiting.pop();
      waiting.push(input);
      moving ??= setTimeout(flush, MOVE_MS);
    } else {
      waiting.push(input);
      flush();
    }
  }
  function key(name: string, down: boolean): void {
    if (down === keys.has(name)) return;
    if (down) keys.add(name); else keys.delete(name);
    does({ kind: 'key', key: name, down });
  }
  function point(to: ScreenPoint, held: number): void {
    const changed = BUTTONS.filter(([bit]) => (held ^ buttons) & bit);
    at = to;
    buttons = held;
    if (!changed.length) does({ kind: 'move', ...at });
    for (const [bit, button] of changed) does({ kind: 'button', button, down: (held & bit) !== 0, ...at });
  }
  return {
    point, key,
    scroll(to, dx, dy) {
      at = to;
      turned = { dx: turned.dx + dx, dy: turned.dy + dy };
      turning ??= setTimeout(() => {
        turning = undefined;
        const whole = (n: number) => Math.max(-SCREEN_SCROLL_MAX, Math.min(SCREEN_SCROLL_MAX, Math.trunc(n))) + 0;
        const by = { dx: whole(turned.dx), dy: whole(turned.dy) };
        turned = { dx: turned.dx % 1, dy: turned.dy % 1 };
        if (by.dx || by.dy) does({ kind: 'scroll', ...at, ...by });
      }, WHEEL_MS);
    },
    text(value) {
      // A tab in what was pasted would have the core refuse all of it.
      const letters = [...value.replace(/\p{Cc}/gu, '')];
      for (let from = 0; from < letters.length; from += SCREEN_TEXT_MAX / 2) does({ kind: 'text', text: letters.slice(from, from + SCREEN_TEXT_MAX / 2).join('') });
    },
    get pressed() { return buttons !== 0; },
    lift() {
      for (const name of [...keys]) key(name, false);
      if (buttons) point(at, 0);
    },
    stop() {
      stopped = true;
      waiting = [];
      clearTimeout(moving);
      clearTimeout(turning);
    },
  };
}
