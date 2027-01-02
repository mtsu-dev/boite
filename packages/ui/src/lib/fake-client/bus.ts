/** The socket's side of the fake: its state, the event handlers, thread subscriptions and the calls it holds. */
import { RpcErrorCode, SUBSCRIBED_EVENTS, StreamGate, agentHearsEvent, eventThreadId, mayHearEvent, projectLiveMessage, projectLivePart, type MessagePart, type Principal, type RpcEventName, type RpcEvents, type StreamChannel, type ThreadId, type TransportOptions } from '@boite/contracts';
import { RpcFailure, droppedFailure, type ClientState, type EventHandler } from '../client';

const REQUEST_EVENTS: ReadonlySet<RpcEventName> = new Set<RpcEventName>(['permission.requested', 'permission.resolved', 'question.asked', 'question.answered']);

export class FakeBus {
  state: ClientState = 'idle';
  readonly handlers = new Map<string, Set<(payload: unknown) => void>>();
  /** The fake core's own listeners, which `observe` adds. */
  readonly observers = new Map<string, Set<(payload: unknown) => void>>();
  readonly stateHandlers = new Set<(state: ClientState) => void>();
  /** What the core has this socket subscribed to: what `emitToThread` reads. */
  readonly subscribed = new Set<ThreadId>();
  /** `WsClient.#subscribed`'s mirror: the ids the client itself puts back after a reconnect. */
  readonly clientSubscribed = new Set<ThreadId>();
  /** The stream channels the client last asked for each of them, which a reconnect asks again. */
  readonly clientChannels = new Map<ThreadId, StreamChannel[] | undefined>();
  /** What the core narrows this socket's live events to (`ServerConnection.streams`); a new socket starts from every channel. */
  streams = new StreamGate();
  /** What the last opened page left on the core: `ServerConnection.livePart` sends finished calls the same way. */
  transport: TransportOptions = {};
  focusedThreadId: ThreadId | null = null;
  protectedThreadIds = new Set<ThreadId>();
  protectAllThreads = false;
  protectionReported = false;
  /** The calls the socket is holding, so `drop()` can reject them from underneath. */
  readonly pending = new Set<{ reject: (error: RpcFailure) => void }>();

  /**
   * `agent` is the thread an agent's token names, how to read a thread's
   * project and which project todos that agent reads: what the core's
   * broadcast narrows an agent socket's events to. `partType` names the part a
   * delta lands on, which a socket's stream channels sort it by. `familyOf`
   * says who else watches what a thread asks, and `hides` which conversation
   * a paired device is not to know of.
   */
  constructor(public principal: Principal, private readonly agent: { threadId(): ThreadId | null; projectOf(threadId: ThreadId): string | null; partType?(threadId: ThreadId, messageId: string, partIndex: number): MessagePart['type'] | undefined; familyOf?(threadId: ThreadId): { parentThreadId: ThreadId | null; mochi: boolean }; hides?(threadId: ThreadId): boolean } = { threadId: () => null, projectOf: () => null }) {}

  onState(handler: (state: ClientState) => void): () => void {
    this.stateHandlers.add(handler);
    return () => this.stateHandlers.delete(handler);
  }

  on<E extends RpcEventName>(event: E, handler: EventHandler<E>): () => void {
    let set = this.handlers.get(event);
    if (!set) {
      set = new Set();
      this.handlers.set(event, set);
    }
    const erased = handler as (payload: unknown) => void;
    set.add(erased);
    return () => {
      set.delete(erased);
    };
  }

  /**
   * A listener of the fake core itself (`delegation.wait`, the browser's tabs):
   * it hears every event the core emits, whatever this socket may hear.
   */
  observe<E extends RpcEventName>(event: E, handler: EventHandler<E>): () => void {
    let set = this.observers.get(event);
    if (!set) {
      set = new Set();
      this.observers.set(event, set);
    }
    const erased = handler as (payload: unknown) => void;
    set.add(erased);
    return () => {
      set.delete(erased);
    };
  }

  setState(state: ClientState): void {
    if (state !== 'ready') {
      this.focusedThreadId = null;
      this.protectedThreadIds.clear();
      this.protectAllThreads = false;
      this.protectionReported = false;
    }
    if (this.state === state) return;
    this.state = state;
    for (const handler of this.stateHandlers) handler(state);
  }

  /** The core's `hearers`: a request goes where its conversation or the parent of it is open, a mochi's question everywhere. */
  private watchesRequestsOf(threadId: ThreadId, event: RpcEventName): boolean {
    const family = this.agent.familyOf?.(threadId);
    return this.subscribed.has(threadId) || (!!family?.parentThreadId && this.subscribed.has(family.parentThreadId)) || (!!family?.mochi && event.startsWith('question.'));
  }

  /** What reaches the app's handlers once the core has emitted an event. */
  deliver<E extends RpcEventName>(event: E, payload: RpcEvents[E]): void {
    for (const handler of [...(this.observers.get(event) ?? [])]) handler(payload);
    // A socket that is down carries nothing. Everything the core emitted
    // during the gap is lost, which is what `reload()` exists to repair.
    if (this.state !== 'ready') return;
    // Provider output and other live diagnostics belong only to the owner.
    if (event === 'core.log' && this.principal !== 'owner') return;
    // The core's `mayReceiveEvent`: a paired device hears only the device events, an agent only its own.
    if (!mayHearEvent(event, this.principal)) return;
    const agentThreadId = this.agent.threadId();
    if (this.principal === 'agent' && !agentHearsEvent(event, payload, agentThreadId, this.agent.projectOf)) return;
    const about = event === 'thread.created' || event === 'thread.updated' ? (payload as RpcEvents['thread.updated']).id : eventThreadId(payload);
    if (this.agent.hides?.(about ?? '')) return;
    const templateChange = event === 'workflows.changed' && (payload as RpcEvents['workflows.changed']).templatesProjectId !== undefined;
    if (SUBSCRIBED_EVENTS.has(event) && !templateChange && !this.subscribed.has(eventThreadId(payload) ?? '')) return;
    if (REQUEST_EVENTS.has(event) && !this.watchesRequestsOf(eventThreadId(payload) ?? '', event)) return;
    if (event === 'message.part' || event === 'message.delta') {
      const threadId = eventThreadId(payload) ?? '';
      const gated = this.streams.filter(event, payload, (messageId, partIndex) => this.agent.partType?.(threadId, messageId, partIndex));
      if (gated === null) return;
      payload = gated;
    }
    if (event === 'message.started') {
      payload = projectLiveMessage(payload as RpcEvents['message.started'], this.transport) as RpcEvents[E];
    } else if (event === 'message.part') {
      const live = payload as RpcEvents['message.part'];
      const part = projectLivePart(live.part, this.transport, 'assistant', live.messageId, live.partIndex);
      if (part !== live.part) payload = { ...live, part } as RpcEvents[E];
    }
    const set = this.handlers.get(event);
    if (!set) return;
    for (const handler of [...set]) handler(payload);
  }

  /**
   * One call the socket holds. A reply that lands after `drop()` broke the
   * promise is thrown away rather than settling it twice, which is what
   * `WsClient` gets for free by clearing `#pending` before it rejects.
   */
  hold<T>(answer: Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const entry = { reject };
      this.pending.add(entry);
      answer.then(
        (value) => {
          if (this.pending.delete(entry)) resolve(value);
        },
        (error: unknown) => {
          if (this.pending.delete(entry)) reject(error);
        }
      );
    });
  }

  dropPending(message: string, dropped = false): void {
    const pending = [...this.pending];
    this.pending.clear();
    for (const entry of pending) {
      entry.reject(dropped ? droppedFailure(message) : new RpcFailure({ code: RpcErrorCode.Internal, message }));
    }
  }
}
