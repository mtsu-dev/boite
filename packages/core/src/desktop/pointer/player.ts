/*
 * Derived from Dexter by Steelman Labs (https://github.com/Steelman-Labs/dexter,
 * commit 959f53a5), licensed under the Apache License, Version 2.0
 * (http://www.apache.org/licenses/LICENSE-2.0); see THIRD_PARTY_NOTICES.md.
 * Modified for Boite.
 * Ported to TypeScript for Boite from Dexter's `vla_client` (screen.py:
 * MousePolicy, CursorExecutor, norm_to_screen; session.py: Step, StepPlayer,
 * LiveClock, presses_twice). Changes: one play at a time with no replay, the
 * mouse output is async, and the end rules are named `release` and `done`.
 */
import type { Actions, Rect, Row, ServerConfig } from './protocol.ts';

export interface ScreenPoint { x: number; y: number }

export interface MouseCommand {
  position: ScreenPoint;
  leftDown: boolean;
  rightDown: boolean;
  /** Wheel notches, positive up, as macOS line scrolls the model learned on. */
  scrollTicks: number;
}

export interface MouseOutput {
  apply(command: MouseCommand): Promise<void>;
}

/** `release`: the first button release ends the play. `done`: the server's step status does. */
export type EndRule = 'release' | 'done';

const DOUBLE_PRESS = 2;

export function normToScreen(x: number, y: number, rect: Rect): ScreenPoint {
  const sx = Math.round(rect.x + Math.min(Math.max(x, 0), 1) * rect.w);
  const sy = Math.round(rect.y + Math.min(Math.max(y, 0), 1) * rect.h);
  return { x: Math.min(sx, rect.x + rect.w - 1), y: Math.min(sy, rect.y + rect.h - 1) };
}

export function screenToNorm(point: ScreenPoint, rect: Rect): [number, number] {
  return [Math.max(0, Math.min(1, (point.x - rect.x) / rect.w)), Math.max(0, Math.min(1, (point.y - rect.y) / rect.h))];
}

/** Two presses of one button within a step: the next request waits for the whole step (a double-click). */
export function pressesTwice(rows: readonly Row[], threshold = 0.5): boolean {
  for (const column of [2, 3]) {
    let presses = 0, before = false;
    for (const row of rows) {
      const down = row[column]! >= threshold;
      if (down && !before) presses++;
      before = down;
    }
    if (presses >= DOUBLE_PRESS) return true;
  }
  return false;
}

interface Step { start: number; source: Actions }
const stepEnd = (step: Step) => step.start + step.source.rows.length;
function nextRequest(step: Step): number {
  if (pressesTwice(step.source.rows)) return stepEnd(step);
  const offset = step.source.firstFrameId - step.source.readFrameId;
  return step.start + Math.max(1, step.source.rows.length - offset);
}

class MousePolicy {
  leftDown = false;
  rightDown = false;
  #scrollAccumulator = 0;
  #unreportedScroll = 0;

  constructor(private readonly play: ServerConfig['play']) {}

  #read(intent: Intent) {
    const scrolls = Math.abs(intent.scroll) >= this.play.scrollThreshold;
    return { left: intent.left > this.play.buttonThreshold, right: intent.right > this.play.buttonThreshold, scroll: scrolls ? intent.scroll : 0 };
  }

  decide(intent: Intent, target: Rect): { command: MouseCommand; released: boolean } {
    const wanted = this.#read(intent);
    const released = (this.leftDown && !wanted.left) || (this.rightDown && !wanted.right);
    this.leftDown = wanted.left;
    this.rightDown = wanted.right;
    this.#scrollAccumulator += wanted.scroll * this.play.scrollGain;
    const scrollTicks = Math.trunc(this.#scrollAccumulator);
    this.#scrollAccumulator -= scrollTicks;
    if (Math.abs(wanted.scroll) > Math.abs(this.#unreportedScroll)) this.#unreportedScroll = wanted.scroll;
    return { command: { position: normToScreen(intent.x, intent.y, target), leftDown: wanted.left, rightDown: wanted.right, scrollTicks }, released };
  }

  hasInput(intent: Intent): boolean {
    const wanted = this.#read(intent);
    return this.leftDown || this.rightDown || wanted.left || wanted.right || wanted.scroll !== 0;
  }

  takeScroll(): number {
    const scroll = this.#unreportedScroll;
    this.#unreportedScroll = 0;
    return scroll;
  }
}

interface Intent { x: number; y: number; left: number; right: number; scroll: number }

/** Plays the rows of the steps the server answers, one per control tick, and says when to ask for the next. */
export class StepPlayer {
  readonly #policy: MousePolicy;
  readonly #deadzone: number;
  readonly #stride: number;
  #held: [number, number] | null = null;
  #steps: Step[] = [];
  #lastRequest: number | null = null;
  #requestBefore: number | null = null;
  #awaiting = false;
  #requestAfter = 0;
  #lastObserved = -1;
  #lastTicked = -1;
  #commanded: ScreenPoint | null = null;
  released = false;
  inputSent = false;

  constructor(config: ServerConfig, private readonly rect: Rect, private readonly mouse: MouseOutput, private readonly endRule: EndRule) {
    this.#policy = new MousePolicy(config.play);
    this.#deadzone = config.play.cursorDeadzone;
    this.#stride = config.imageSchedule.requestStride;
  }

  /** Takes a step at `frame`; returns the frame after its last row. */
  takeStep(message: Actions, frame: number): number {
    const start = Math.max(frame, ...this.#steps.map(stepEnd));
    const step = { start, source: message };
    this.#steps = [...this.#steps.filter(kept => stepEnd(kept) > frame), step];
    this.#awaiting = false;
    this.#requestAfter = nextRequest(step);
    return stepEnd(step);
  }

  async tick(frame: number): Promise<void> {
    if (frame <= this.#lastTicked) throw new Error(`frame ${frame} is not after the last ticked frame ${this.#lastTicked}`);
    const missed = this.#lastTicked + 1;
    this.#lastTicked = frame;
    for (let at = missed; at < frame; at++) {
      const intent = this.#plan(at);
      if (intent && this.#policy.hasInput(intent)) await this.#execute(intent);
      if (this.released) return;
    }
    const intent = this.#plan(frame);
    if (intent) await this.#execute(intent);
  }

  #plan(frame: number): Intent | null {
    const step = this.#steps.find(item => item.start <= frame && frame < stepEnd(item));
    if (!step) return null;
    const [x, y, left, right, scroll] = step.source.rows[frame - step.start]!;
    const planned: [number, number] = [x, y];
    const held = this.#held;
    const keep = this.#deadzone > 0 && held !== null && (planned[0] - held[0]) ** 2 + (planned[1] - held[1]) ** 2 < this.#deadzone ** 2;
    this.#held = keep ? held : planned;
    return { x: this.#held[0], y: this.#held[1], left, right, scroll };
  }

  async #execute(intent: Intent): Promise<void> {
    const decision = this.#policy.decide(intent, this.rect);
    let command = decision.command;
    if (decision.released) {
      if (!this.#commanded) throw new Error('a release that ends the action needs a press posted before it');
      command = { ...command, position: this.#commanded };
      this.released = this.endRule === 'release';
    }
    await this.mouse.apply(command);
    this.#commanded = command.position;
    this.inputSent ||= command.leftDown || command.rightDown || command.scrollTicks !== 0;
  }

  /** The state row of an observation at `frame`, and whether it asks the model for a step. */
  observe(frame: number, position: ScreenPoint): { state: number[]; request: boolean } {
    if (frame <= this.#lastObserved) throw new Error(`frame ${frame} is not after the last observed frame ${this.#lastObserved}`);
    this.#lastObserved = frame;
    const request = this.#lastRequest === null || (!this.#awaiting && frame >= this.#requestAfter && frame - this.#lastRequest >= this.#stride);
    if (request) {
      this.#requestBefore = this.#lastRequest;
      this.#lastRequest = frame;
      this.#awaiting = true;
    }
    const [x, y] = screenToNorm(position, this.rect);
    return { state: [x, y, this.#policy.leftDown ? 1 : 0, this.#policy.rightDown ? 1 : 0, this.#policy.takeScroll()], request };
  }

  requestDropped(): void {
    this.#lastRequest = this.#requestBefore;
    this.#awaiting = false;
  }
}

/** Control ticks since the play began, at the server's rate. */
export class LiveClock {
  #start = performance.now();
  constructor(private readonly hz: number) {}
  reset(): void { this.#start = performance.now(); }
  seconds(): number { return (performance.now() - this.#start) / 1000; }
  frame(): number { return Math.floor(this.seconds() * this.hz); }
  msUntil(frame: number): number { return Math.max(0, (frame / this.hz - this.seconds()) * 1000); }
}
