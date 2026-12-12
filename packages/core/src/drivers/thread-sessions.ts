import type { ThreadId } from '@boite/contracts';

interface ViewedSession {
  busy(): boolean;
  setViewed(viewed: boolean): void;
  /** Its process exited on its own and the report of what it left is still being read: settles once that report ran. */
  exiting?(): Promise<void> | null;
}

/** Tracks live sessions and views, which can arrive before a session opens. */
export class ThreadSessions<Session extends ViewedSession> {
  readonly current = new Map<ThreadId, Session>();
  readonly viewed = new Set<ThreadId>();
  /** Sessions replaced while their dead process still drains, until each reported its loss. */
  readonly #retiring = new Map<ThreadId, Promise<void>>();

  readonly setViewed = (threadId: ThreadId, active: boolean): void => {
    if (active) this.viewed.add(threadId);
    else this.viewed.delete(threadId);
    this.current.get(threadId)?.setViewed(active);
  };

  ended(threadId: ThreadId, session: Session): void {
    if (this.current.get(threadId) === session) this.current.delete(threadId);
  }

  /**
   * A replacement for a session that cannot serve the thread. One whose process
   * exited on its own reports what that process lost first, within its bounded
   * drain, then closes: closing it at once would end that report unsent.
   */
  retire(threadId: ThreadId, session: Session, close: () => unknown): Promise<void> {
    this.ended(threadId, session);
    // A report that threw still ended the wait.
    const exiting = session.exiting?.()?.catch(() => undefined) ?? null;
    if (exiting === null) return Promise.resolve(close()).then(() => undefined);
    this.#retiring.set(threadId, exiting);
    void exiting.then(() => { if (this.#retiring.get(threadId) === exiting) this.#retiring.delete(threadId); });
    return exiting.then(close).then(() => undefined);
  }

  /** The loss report a dead process of the thread still owes, which the thread's next prompt carries. */
  exiting(threadId: ThreadId): Promise<void> | undefined {
    return this.current.get(threadId)?.exiting?.()?.catch(() => undefined) ?? this.#retiring.get(threadId);
  }

  takeIdle(threadId: ThreadId): Session | undefined {
    const session = this.current.get(threadId);
    if (session === undefined || session.busy()) return undefined;
    this.current.delete(threadId);
    return session;
  }

  takeAll(): Session[] {
    const open = [...this.current.values()];
    this.current.clear();
    this.viewed.clear();
    return open;
  }
}
