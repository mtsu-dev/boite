import { projectMessage, type Message, type TransportOptions } from '@boite/contracts';
import { PartFold } from '../part-fold.svelte';
import { READING_CACHE_BYTES, READING_CACHE_MESSAGES, messageChars, partChars } from '../reading-cache';

const BLOCK_MESSAGES = 64;
type Weight = () => number;
interface Compacted { messages: Message[]; bytes: number }
interface Block { chars: Weight; compact: () => Compacted }

const sum = (total: number, chars: number) => total + chars;
const weight = new PartFold<number>(0, (total, part) => total + partChars(part), sum);

/** Weights follow the reactive messages in this mounted timeline, including edits to a held part. */
export class LiveWeights {
  #pages = new WeakMap<readonly Message[], Block[]>();
  #activeBlocks = $derived.by(() => {
    const page = this.activePage();
    if (!page || page.length > READING_CACHE_MESSAGES) return null;
    let blocks = this.#pages.get(page);
    if (!blocks) this.#pages.set(page, blocks = []);
    const count = Math.ceil(page.length / BLOCK_MESSAGES);
    blocks.length = Math.min(blocks.length, count);
    while (blocks.length < count) blocks.push(this.#blockWeight(page, blocks.length * BLOCK_MESSAGES));
    return blocks.slice();
  });
  #bytes = $derived.by(() => {
    const blocks = this.#activeBlocks;
    if (!blocks) return READING_CACHE_BYTES + 1;
    let chars = 0;
    for (const block of blocks) chars += block.chars();
    return chars * 2;
  });
  #compacted = $derived.by((): Compacted | undefined => {
    const blocks = this.#activeBlocks;
    if (!blocks || this.#bytes <= READING_CACHE_BYTES) return;
    const messages: Message[] = [];
    let bytes = 0;
    for (const block of blocks) {
      const light = block.compact();
      bytes += light.bytes;
      if (bytes > READING_CACHE_BYTES) return;
      messages.push(...light.messages);
    }
    return { messages, bytes };
  });

  constructor(private readonly activePage: () => readonly Message[] | undefined, private readonly transport: () => TransportOptions) {}

  get bytes(): number { return this.#bytes; }
  get compacted(): Compacted | undefined { return this.#compacted; }

  /** Keep the active page measured while the reader is still on it. */
  watch(): () => void {
    const stop = $effect.root(() => {
      $effect.pre(() => { void this.#bytes; void this.#compacted; });
    });
    return () => { stop(); this.reset(); };
  }

  reset(): void {
    this.#pages = new WeakMap();
  }

  message(message: Message): number {
    return weight.of(message);
  }

  #blockWeight(page: readonly Message[], first: number): Block {
    const messages = $derived.by(() => {
      const held: Message[] = [];
      for (let at = first; at < first + BLOCK_MESSAGES; at++) {
        const message = page[at];
        if (!message) break;
        held.push(message);
      }
      return held;
    });
    const chars = $derived(messages.map(message => weight.of(message)).reduce(sum, 0));
    const compacted = $derived.by((): Compacted => {
      const options = this.transport();
      let chars = 0;
      const light = messages.map(message => {
        const projected = projectMessage(message, options);
        chars += projected === message ? weight.of(message) : messageChars(projected);
        return projected;
      });
      return { messages: light, bytes: chars * 2 };
    });
    return { chars: () => chars, compact: () => compacted };
  }
}
