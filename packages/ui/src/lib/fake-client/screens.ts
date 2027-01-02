import { screenInputError, SCREEN_INPUTS_MAX, type AgentScreen, type AgentScreenInput } from '@boite/contracts';
import { FAKE_STREAM, FAKE_STREAM_FRAMES } from './device-stream';
import { refusal } from './shared';
import type { FakeContext, FakeMethods } from './context';

type Methods = 'screens.list' | 'screens.stream' | 'screens.take' | 'screens.input' | 'screens.release';

/** A program the fake agent runs: `FakeClient.play` starts one. */
export interface FakePlay {
  readonly id: string;
  /** What reached it, in order. */
  readonly inputs: readonly AgentScreenInput[];
  /** The program is over, or `held` comes back to nobody as after minutes without an input. */
  end(): void;
  rest(): void;
  /** Its picture cannot be made any more, as `reason` says, until it is called with null, which tells the list again as BoiteOS does when it is back. */
  fail(reason: string | null): void;
}
interface Play { threadId: string; screen: AgentScreen; inputs: AgentScreenInput[]; startedAt: number; failed: string | null }

/** How often the fake film shows a picture. */
const FRAME_MS = 100;
/** The fake film's shape, several times larger: input is in the screen's pixels, not the film's. */
const SCREEN = { width: FAKE_STREAM.width * 10, height: FAKE_STREAM.height * 10 };

/** Mirrors crates/core/src/screens: who sees a screen, who has its hand, and a film that loops the Device panel's. */
export class FakeScreens {
  readonly #plays = new Map<string, Play>();
  #count = 0;
  constructor(private readonly ctx: FakeContext) {}

  play(threadId: string, title: string): FakePlay {
    const id = `t-${threadId}.play.${++this.#count}`, inputs: AgentScreenInput[] = [];
    const play: Play = { threadId, screen: { id, title, ...SCREEN, since: this.ctx.now() + this.#count }, inputs, startedAt: Date.now(), failed: null };
    this.#plays.set(id, play);
    this.#tell(threadId);
    return {
      id, inputs,
      end: () => { if (this.#plays.delete(id)) this.#tell(threadId); },
      rest: () => this.#let(play),
      fail: (reason) => { play.failed = reason; if (reason === null) this.#tell(threadId); },
    };
  }

  #of(threadId: string): AgentScreen[] {
    return [...this.#plays.values()].filter((play) => play.threadId === threadId).map((play) => ({ ...play.screen }));
  }
  #tell(threadId: string): void { this.ctx.emitToThread(threadId, 'screens.changed', { threadId, screens: this.#of(threadId) }); }
  #let(play: Play): void { if (play.screen.hand) { delete play.screen.hand; this.#tell(play.threadId); } }
  #check(threadId: string): void {
    if (this.ctx.thread(threadId).archived) throw refusal('the Screen panel needs an active conversation', { threadId });
    if (this.ctx.bus.principal !== 'owner' && !this.ctx.bus.subscribed.has(threadId)) throw refusal('subscribe to the conversation before using its Screen panel', { threadId });
  }
  #at(threadId: string, screenId: string): Play | undefined {
    this.#check(threadId);
    if (typeof screenId !== 'string' || !/^[A-Za-z0-9._:-]{1,120}$/.test(screenId)) throw refusal('screenId must be an id from screens.list', { screenId });
    const play = this.#plays.get(screenId);
    return play?.threadId === threadId ? play : undefined;
  }

  methods(): Pick<FakeMethods, Methods> {
    return {
      'screens.list': async ({ threadId }) => { this.#check(threadId); return { screens: this.#of(threadId) }; },
      'screens.stream': async ({ threadId, screenId, after }) => {
        const play = this.#at(threadId, screenId);
        if (!play) return { screenId, state: 'ended', chunks: [] };
        if (play.failed !== null) return { screenId, state: 'failed', reason: play.failed, chunks: [] };
        const id = `fake-${screenId}`, last = () => Math.floor((Date.now() - play.startedAt) / FRAME_MS) + 1;
        const from = after?.id === id ? after.seq + 1 : null;
        while (from !== null && last() < from) await new Promise((resolve) => setTimeout(resolve, FRAME_MS / 2));
        const now = last(), length = FAKE_STREAM_FRAMES.length, key = now - ((now - 1) % length);
        const chunks = [];
        for (let seq = from ?? key; seq <= now && chunks.length < 2 * length; seq++) {
          const index = (seq - 1) % length;
          chunks.push({ seq, key: index === 0, pts: seq * FRAME_MS * 1000, base64: FAKE_STREAM_FRAMES[index]! });
        }
        return { screenId, state: 'live', id, codec: FAKE_STREAM.codec, width: FAKE_STREAM.width, height: FAKE_STREAM.height, screen: SCREEN, chunks };
      },
      'screens.take': async ({ threadId, screenId }) => {
        const play = this.#at(threadId, screenId);
        if (!play || play.failed !== null) throw refusal('this screen shows nothing yet; its mouse and its keyboard are taken once it does', { screenId });
        const hand = `hand-${++this.#count}`;
        play.screen.hand = hand;
        this.#tell(threadId);
        return { hand };
      },
      'screens.input': async ({ threadId, screenId, hand, inputs }) => {
        const play = this.#at(threadId, screenId);
        if (!Array.isArray(inputs) || inputs.length < 1 || inputs.length > SCREEN_INPUTS_MAX) throw refusal(`inputs must be 1 to ${SCREEN_INPUTS_MAX} things that a mouse or a keyboard does`);
        const problem = inputs.map(screenInputError).find((one) => one !== null);
        if (problem) throw refusal(problem);
        if (!play || play.screen.hand !== hand) throw refusal('the mouse and the keyboard of this screen are not yours any more', { screenId });
        play.inputs.push(...inputs);
        return { ok: true as const };
      },
      'screens.release': async ({ threadId, screenId, hand }) => {
        const play = this.#at(threadId, screenId);
        if (play && play.screen.hand === hand) this.#let(play);
        return { ok: true as const };
      },
    };
  }
}
