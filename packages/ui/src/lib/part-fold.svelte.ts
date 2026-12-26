import type { Message, MessagePart } from '@boite/contracts';

/** Parts read together: one that changes has the others of its block read again, never the whole message. */
const BLOCK_PARTS = 64;

/**
 * One thing the parts of a message add up to, the same for every row and card
 * that asks. A turn of 300 calls read them all at each part that came, once
 * for each row of the message on screen: only the last block is read now.
 */
export class PartFold<T> {
  readonly #messages = new WeakMap<Message, () => T>();

  constructor(
    private readonly none: T,
    private readonly add: (sum: T, part: MessagePart, index: number) => T,
    private readonly join: (sum: T, block: T) => T,
    private readonly same: (before: T, next: T) => boolean = Object.is,
  ) {}

  of(message: Message): T {
    const held = this.#messages.get(message);
    if (held) return held();
    // A derived value dies with the effect that runs as it is made: made once this one is done, it is nobody's.
    queueMicrotask(() => {
      const blocks: (() => T)[] = [];
      if (!this.#messages.has(message)) this.#messages.set(message, this.#hold(() => this.#total(message, blocks)));
    });
    return this.#read(message, 0, message.parts.length);
  }

  #read(message: Message, from: number, to: number): T {
    let sum = this.none;
    for (let at = from; at < to; at += 1) {
      const part = message.parts[at];
      if (part) sum = this.add(sum, part, at);
    }
    return sum;
  }

  #hold(read: () => T): () => T {
    let before: T | undefined;
    const value = $derived.by(() => {
      const next = read();
      return before = before !== undefined && this.same(before, next) ? before : next;
    });
    return () => value;
  }

  #total(message: Message, blocks: (() => T)[]): T {
    let sum = this.none;
    for (let at = 0, from = 0; from < message.parts.length; at += 1, from += BLOCK_PARTS) {
      const read = () => this.#read(message, from, from + BLOCK_PARTS);
      const held = blocks[at];
      // Svelte does not follow a derived value in the reaction that makes it: this once its parts are read here.
      if (!held) blocks[at] = this.#hold(read);
      sum = this.join(sum, held ? held() : read());
    }
    return sum;
  }
}

const either = (sum: boolean, block: boolean) => sum || block;
const latest = (sum: number, block: number) => Math.max(sum, block);

/** Whether a call of the message runs. */
export const runningCall = new PartFold<boolean>(false, (sum, part) => sum || part.type === 'tool' && part.status === 'running', either);
/** Where its last call or reasoning stands, -1 with none. */
export const lastStep = new PartFold<number>(-1, (sum, part, index) => part.type === 'tool' || part.type === 'thinking' ? index : sum, latest);
/** Where its last text stands, -1 with none. */
export const lastText = new PartFold<number>(-1, (sum, part, index) => part.type === 'text' ? index : sum, latest);
/** The model that answered in the place of one that refused, as its last notice says. */
export const fallbackModel = new PartFold<string | null>(null, (sum, part) => part.type === 'notice' && part.notice.kind === 'model_fallback' ? part.notice.to : sum, (sum, block) => block ?? sum);
