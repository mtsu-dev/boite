import type { ClientState } from '../client';
import { CUT_UNSAID_MS } from '../ws-client-cut';

/**
 * What the page draws of a connection. A link that drops and comes back within `CUT_UNSAID_MS` changes nothing on
 * screen: rows, marks and words read this. What is sent or kept reads the connection itself, and a call made meanwhile
 * waits for the link (`UnsaidCut`).
 */
export class ShownConnection {
  #current = $state<ClientState>('idle');
  #cut: ReturnType<typeof setTimeout> | null = null;

  get current(): ClientState { return this.#current; }

  hear(state: ClientState): void {
    if (state === 'connecting' && this.#current === 'ready') {
      this.#cut ??= setTimeout(() => this.#show(state), CUT_UNSAID_MS);
      return;
    }
    this.#show(state);
  }

  #show(state: ClientState): void {
    if (this.#cut !== null) clearTimeout(this.#cut);
    this.#cut = null;
    this.#current = state;
  }
}
