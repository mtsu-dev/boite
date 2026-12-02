/**
 * Whether a connection read the lists and the open thread again since the
 * link last came up (`Connection.caughtUp`): until then what the app shows may
 * predate a gap, as a turn that ended offline still running. The screen hold
 * waits on it (`lib/keep-screen-on.svelte.ts`).
 *
 * A thread list that failed keeps it false until a retry reads one, since the
 * rows count the delegated agents at work. An open conversation not read again,
 * a reopen that failed or a machine out of sight that reopens nothing, keeps it
 * false until a conversation is read (`opened`).
 */
export class CaughtUp {
  current = $state(false);
  /** The reload of this connection landed its essential reads. */
  #landed = false;
  /** The thread list was read on this connection. */
  #listed = false;
  /** The reload found a conversation open, which must be read again before it speaks for now. */
  #needsRead = false;
  /** A conversation was read on this connection (`Threads.open`). */
  #readOne = false;

  /** The connection ended or changed client: nothing read before speaks for now. */
  reset(): void {
    this.#landed = this.#listed = this.#needsRead = this.#readOne = false;
    this.current = false;
  }

  /** The reload's essential reads landed, with a conversation open or not. */
  landed(conversationOpen: boolean): void {
    this.#landed = true;
    this.#needsRead = conversationOpen;
    this.#settle();
  }

  listed(): void {
    this.#listed = true;
    this.#settle();
  }

  opened(): void {
    this.#readOne = true;
    this.#settle();
  }

  #settle(): void {
    this.current = this.#landed && this.#listed && (!this.#needsRead || this.#readOne);
  }
}
