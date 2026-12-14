import type { ThreadId } from '@boite/contracts';
import type { TabsJoining } from './joining.ts';
import type { Engine, Tab } from './types.ts';

/** How long a command waits for Chrome's inventory before using the windows it knows. */
const TARGETS_LIST_MS = 2000;

export interface PopupTarget {
  targetId: string;
  type: string;
  openerId?: string;
  url: string;
}

/** A new page the browser holds before its first request (`Target.attachedToTarget` with `waitingForDebugger`). */
export interface HeldPage { sessionId: string; targetInfo: PopupTarget }

interface PopupTabs {
  tabAt(engine: Engine, targetId: string): Tab | undefined;
  full(threadId: ThreadId): boolean;
  /** `ready` once the tab's own session says what the window is: the session that held it can end. */
  attach(engine: Engine, threadId: ThreadId, targetId: string, url: string, ready: () => void): Promise<Tab>;
}

/** Ends the session that held a page; what that session set ends with it. */
function detach(engine: Engine, sessionId: string): void {
  void engine.cdp.send('Target.detachFromTarget', { sessionId }).catch(() => {});
}

export class BrowserPopups {
  /** Windows already taken by the event or the inventory, until Chrome reports them gone. */
  #adopted = new WeakMap<Engine, Set<string>>();
  /** Targets destroyed during each outstanding inventory, including events in the same CDP read as its reply. */
  #inventories = new WeakMap<Engine, Set<Set<string>>>();
  /** The session that held each window being adopted, by target, until its tab's own session says the same. */
  #held = new WeakMap<Engine, Map<string, string>>();
  /** Windows adopted, or given up, before the browser reported holding them: they need nothing more from that session. */
  #released = new WeakMap<Engine, Set<string>>();

  constructor(private joining: TabsJoining, private tabs: PopupTabs) {}

  /** Adopts the windows an engine's pages open, and lets go the pages its own browser holds. */
  watch(engine: Engine): void {
    engine.cdp.on('Target.targetCreated', params => void this.adopt(engine, params.targetInfo as PopupTarget));
    // Only the core's own browser holds new pages (`Target.setAutoAttach` in `engines.ts`); a session the core opened is never waiting.
    if (!engine.hosted) engine.cdp.on('Target.attachedToTarget', (params, session) => {
      if (session === undefined && params.waitingForDebugger === true) this.hold(engine, params as unknown as HeldPage);
    });
  }

  /**
   * The core's own browser holds every new page before its first request
   * (`Target.setAutoAttach` in `engines.ts`). A window that a conversation's tab
   * opened gets its page's user agent and client hints on the session that
   * held it, and only then goes on: Chrome applies a session's commands in the
   * order they arrive, so its first request says what its page says. Before,
   * it went on while the core attached, under `--user-agent` alone, which
   * empties the detailed client hints. That session stays until the window's
   * adoption has set the same on the tab's own session (`#release`).
   *
   * Nothing waits for an answer: a script's `window.open` returns, and its
   * page runs, only once the window goes on, and a window a link opens in a
   * new process answers nothing before.
   */
  hold(engine: Engine, page: HeldPage): void {
    const { sessionId, targetInfo: info } = page;
    const identity = engine.identity;
    const awaited = !!identity && info.type === 'page' && !!info.openerId
      && (this.#adopted.get(engine)?.has(info.targetId) || !!this.tabs.tabAt(engine, info.openerId))
      && !this.#released.get(engine)?.delete(info.targetId);
    if (awaited) void engine.cdp.send('Emulation.setUserAgentOverride', { userAgent: identity.userAgent, userAgentMetadata: identity.metadata }, sessionId).catch(() => {});
    const going = engine.cdp.send('Runtime.runIfWaitingForDebugger', {}, sessionId).catch(() => {});
    if (!awaited) return void going.then(() => detach(engine, sessionId));
    const held = this.#held.get(engine) ?? new Map<string, string>();
    this.#held.set(engine, held);
    held.set(info.targetId, sessionId);
  }

  /** `remember` notes a window the browser has not reported holding yet, so that its hold sets nothing. */
  #release(engine: Engine, targetId: string, remember = true): void {
    const sessionId = this.#held.get(engine)?.get(targetId);
    if (sessionId === undefined) {
      if (remember && !engine.hosted) {
        const released = this.#released.get(engine) ?? new Set<string>();
        this.#released.set(engine, released);
        released.add(targetId);
      }
      return;
    }
    this.#held.get(engine)!.delete(targetId);
    detach(engine, sessionId);
  }

  /** A window joins its opener's conversation as a new tab, or is closed when it has no room. */
  async adopt(engine: Engine, info: PopupTarget): Promise<void> {
    if (info.type !== 'page' || !info.openerId) return;
    const opener = this.tabs.tabAt(engine, info.openerId);
    if (!opener) return this.#release(engine, info.targetId, false);
    const adopted = this.#adopted.get(engine) ?? new Set<string>();
    this.#adopted.set(engine, adopted);
    if (adopted.has(info.targetId) || this.tabs.tabAt(engine, info.targetId)) return;
    adopted.add(info.targetId);
    const { threadId } = opener;
    const shut = () => engine.cdp.send('Target.closeTarget', { targetId: info.targetId }).then(() => {}, () => {});
    // The session that held the window ends once the tab's own says the same, or once the window is given up.
    let ended = false;
    const end = () => { if (!ended) { ended = true; this.#release(engine, info.targetId); } };
    // Reserve in the event's own turn so a burst of windows sees each other.
    if (this.tabs.full(threadId)) { end(); return shut(); }
    const release = this.joining.reserve(threadId);
    return this.joining.window(threadId, async () => {
      // Attachment can fail if the conversation was archived while it ran.
      const tab = await this.tabs.attach(engine, threadId, info.targetId, info.url, end).catch(() => null).finally(() => { release(); end(); });
      // Kept from adoption, so windows stay together once the page that opened them closes.
      if (tab) tab.family = opener.family ?? opener.targetId;
      else await shut();
    });
  }

  destroyed(engine: Engine, targetId: string): void {
    for (const destroyed of this.#inventories.get(engine) ?? []) destroyed.add(targetId);
    this.#adopted.get(engine)?.delete(targetId);
    this.#released.get(engine)?.delete(targetId);
    this.#held.get(engine)?.delete(targetId);
  }

  /**
   * Adopt existing windows whose creation event has yet to arrive. A window a
   * sandbox refused holds nothing. Hosted webviews use the event alone.
   */
  async adoptListed(threadId: ThreadId, engines: ReadonlySet<Engine>): Promise<void> {
    await Promise.all([...engines].map(async engine => {
      const active = this.#inventories.get(engine) ?? new Set<Set<string>>();
      this.#inventories.set(engine, active);
      const destroyed = new Set<string>();
      active.add(destroyed);
      try {
        const listed = await engine.cdp.send<{ targetInfos?: PopupTarget[] }>('Target.getTargets', {}, undefined, TARGETS_LIST_MS).catch(() => null);
        for (const info of listed?.targetInfos ?? []) {
          if (!info.openerId || destroyed.has(info.targetId)) continue;
          if (this.tabs.tabAt(engine, info.openerId)?.threadId === threadId) void this.adopt(engine, info);
        }
      } finally {
        active.delete(destroyed);
        if (!active.size) this.#inventories.delete(engine);
      }
    }));
  }
}
