import { MESSAGE_SEARCH_QUERY_LIMIT, type Message, type MessageId } from '@boite/contracts';
import { findHits, type FindHit } from './find';
import { AROUND, positionsOf } from './history-gaps';
import type { Store } from './store.svelte';

/** Typing goes on for about this long between two letters: a query is asked once it rests. */
const REST_MS = 150;
/** How often the page of a match is asked before a person has to ask again. */
const TRIES = 2;
/** Past this many matches outside the window the rest is not read: a letter alone would bring the whole conversation here. */
export const AWAY_MAX = 2_000;

/**
 * The matches of a conversation in the messages its window does not hold: a
 * long one opens on its last page, and a search of that page alone answered
 * "No match" for a word said earlier. The core gives the messages that hold
 * the words (`messages.find`) and this counts the matches in them with the
 * same `findHits` as in the ones on screen. A core without it, or a window
 * that holds the whole conversation, leaves only the held messages.
 */
export class WholeFind {
  /** The core still reads the conversation: no match yet is not no match. */
  searching = $state(false);
  /** The reading stopped at `AWAY_MAX`: there may be more matches above. */
  capped = $state(false);
  /** The window lacks a part of the conversation: its matches are asked of the core. */
  readonly partial = $derived.by(() => { const store = this.store(); return !!store && !holdsAll(store, this.threadId(), this.messages()); });
  /** The page a match is being read with. */
  reading: Promise<void> | undefined;
  /** Each message with its matches, counted once as its page lands. */
  #found = $state.raw<{ message: Message; at: number; hits: FindHit[] }[]>([]);
  #run = 0;
  #tried: { id: MessageId; times: number } | undefined;
  #positions = $derived.by(() => positionsOf(this.store(), this.threadId(), this.messages()));
  /**
   * What the window lacks. A message it reads meanwhile is counted there, and
   * one a rewind took away is no match any more: the window holds another at
   * its place, or ends above it.
   */
  #away = $derived.by(() => {
    const store = this.store(), held = this.#positions;
    const known = store?.messagePlacement(this.threadId(), this.messages()).first != null;
    const places = new Set(known ? held.values() : []);
    const end = known && store?.messagesAfter === null ? [...places].at(-1)! : Infinity;
    return this.#found.filter(({ message, at }) => !held.has(message.id) && !places.has(at) && at < end);
  });
  #awayHits = $derived(this.#away.flatMap(({ hits }) => hits));
  #awayById = $derived(new Map(this.#away.map(({ message, at }) => [message.id, { message, at }])));

  constructor(private readonly store: () => Store | undefined, private readonly threadId: () => string, private readonly messages: () => readonly Message[]) {}

  /** Starts over for `query`. Gives what stops it. */
  ask(query: string): () => void {
    const run = ++this.#run;
    const stop = () => { if (run === this.#run) { this.#run++; this.searching = false; } };
    this.#found = [];
    this.#tried = undefined;
    this.capped = false;
    const store = this.store(), threadId = this.threadId();
    this.searching = !!query.trim() && store?.connection === 'ready' && store.core?.features?.messageFind === true && this.partial;
    if (!this.searching) return stop;
    const timer = setTimeout(() => void this.#read(store!, threadId, query, () => run === this.#run), REST_MS);
    return () => { clearTimeout(timer); stop(); };
  }

  async #read(store: Store, threadId: string, query: string, current: () => boolean): Promise<void> {
    const client = store.client;
    // The core finds the messages that hold the words: the start of a pasted page finds those that hold all of it.
    const words = query.trim().slice(0, MESSAGE_SEARCH_QUERY_LIMIT).replace(/[\ud800-\udbff]$/, '');
    try {
      let before: MessageId | undefined;
      do {
        const page = await client!.call('messages.find', { threadId, query: words, ...(before === undefined ? {} : { before }) });
        if (!current()) return;
        const read = page.messages.map((message, index) => ({ message, at: page.offsets[index]!, hits: findHits([message], query) }));
        this.#found = [...read.filter(({ hits }) => hits.length), ...this.#found];
        before = page.before ?? undefined;
        if (before !== undefined && this.#awayHits.length >= AWAY_MAX) { this.capped = true; return; }
      } while (before !== undefined);
    } catch (error) {
      if (current() && client?.state === 'ready') store.reportError(error, 'minor');
    } finally {
      if (current()) this.searching = false;
    }
  }

  /** `held`, the matches of the window, with those of the rest of the conversation where they stand in it. */
  with(held: FindHit[]): FindHit[] {
    if (!this.#awayHits.length) return held;
    const at = (hit: FindHit): number => this.#awayById.get(hit.messageId)?.at ?? this.#positions.get(hit.messageId) ?? Infinity;
    return [...this.#awayHits, ...held].sort((a, b) => at(a) - at(b));
  }

  /** The message of a match outside the window. */
  message(id: MessageId): Message | undefined { return this.#awayById.get(id)?.message; }

  /**
   * Brings the message of a match into the window: a page that failed is asked
   * once more, then by the next match or `again`, not in a loop. One page is
   * read at a time, so the caller comes back when it ends.
   */
  reach(id: MessageId): void {
    const store = this.store(), at = this.#awayById.get(id)?.at;
    if (!store || at === undefined || store.loadingRange || store.loadingNewer) return;
    if (this.#tried?.id !== id) this.#tried = { id, times: 0 };
    if (this.#tried.times === TRIES) return;
    this.#tried.times += 1;
    this.reading = this.#bring(store, id, at);
  }

  async #bring(store: Store, id: MessageId, at: number): Promise<void> {
    const run = this.#run;
    // Pages are laid in above the last message held: below a window cut short, the last page comes first.
    if (at > Math.max(...this.#positions.values())) { await store.loadLatest(); await store.rangeSettled(); }
    // Closed or asked something else meanwhile, or that page had it.
    if (run === this.#run && this.#awayById.has(id)) await store.loadRange(at, AROUND);
  }

  /** The same match asked for by hand: its page is read again. */
  again(id: MessageId): void {
    this.#tried = undefined;
    this.reach(id);
  }

  /** A match of the window is the current one: the next outside it may be asked. */
  arrived(): void { this.#tried = undefined; }
}

function holdsAll(store: Store, threadId: string, messages: readonly Message[]): boolean {
  // Pages are laid into the open conversation alone.
  if (store.openThread?.id !== threadId) return true;
  return store.messagesBefore === null && store.messagesAfter === null && store.messagePlacement(threadId, messages).gaps.size === 0;
}
