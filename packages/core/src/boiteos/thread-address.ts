import type { BoiteosThread, Principal, ThreadId } from '@boite/contracts';

/**
 * On BoiteOS each agent thread has its own network, while this core and its
 * browser run on the host: `http://localhost:5173/` there is the host's port,
 * not the server the agent started. The host's proxy reaches a thread's port
 * as `http://<port>.<thread>.<project>.localhost:8070/`, so an http loopback
 * address opened in the browser of such a conversation becomes that one.
 */
const PROXY_PORT = 8070;

/** The names BoiteOS gives every process of an agent, as the CLI sends them. Nothing on another machine. */
export function boiteosParams(env: Record<string, string | undefined>): { boiteos?: BoiteosThread } {
  const thread = env.BOITEOS_THREAD, project = env.BOITEOS_PROJECT;
  return thread && project ? { boiteos: { thread, project } } : {};
}

const LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

/**
 * Both names as one DNS label each, lower-cased as the proxy reads them, or
 * null. An agent sent them: a dot, a slash, a port or an `@` in one would
 * choose another host.
 */
export function boiteosLabels(sent: unknown): BoiteosThread | null {
  const { thread, project } = (sent ?? {}) as { thread?: unknown; project?: unknown };
  if (typeof thread !== 'string' || typeof project !== 'string') return null;
  const labels = { thread: thread.toLowerCase(), project: project.toLowerCase() };
  return LABEL.test(labels.thread) && LABEL.test(labels.project) ? labels : null;
}

/** An http loopback address with a port. What follows the port is kept as written, so a malformed address is still refused as one. */
const LOOPBACK = /^http:\/\/(?:localhost|127\.0\.0\.1|\[::1\]):(\d{1,5})(?=[/?#]|$)/i;

/** `url` in the thread's network, or as it was. `ownPort` says which ports of this machine are the core's own pages. */
export function threadAddress(url: string, { thread, project }: BoiteosThread, ownPort: (port: number) => boolean): string {
  return url.replace(LOOPBACK, (found, digits: string) => {
    const port = Number(digits);
    return port < 1 || port > 65535 || ownPort(port) ? found : `http://${port}.${thread}.${project}.localhost:${PROXY_PORT}`;
  });
}

/** The BoiteOS thread of each conversation whose agent named one, kept until the conversation's browser is released. */
export class ThreadAddresses {
  readonly #threads = new Map<ThreadId, BoiteosThread>();
  readonly #ownPort: (port: number) => boolean;

  constructor(ownPort: (port: number) => boolean) {
    this.#ownPort = ownPort;
  }

  /** An agent's call without names changes nothing: not every call of the CLI carries them. Bad names drop the ones before. */
  learn(threadId: ThreadId, principal: Principal, sent: BoiteosThread | undefined): void {
    if (principal !== 'agent' || sent === undefined) return;
    const labels = boiteosLabels(sent);
    if (labels) this.#threads.set(threadId, labels);
    else this.#threads.delete(threadId);
  }

  /** An action, a viewer's input or a panel surface, with its `url` where the conversation's agent means it. */
  resolved<T extends { kind: string }>(threadId: ThreadId, target: T): T {
    const labels = this.#threads.get(threadId);
    const url = (target as { url?: unknown } | null | undefined)?.url;
    if (!labels || typeof url !== 'string' || !ADDRESSED.has(target.kind)) return target;
    return { ...target, url: threadAddress(url, labels, this.#ownPort) };
  }

  forget(threadId: ThreadId): void {
    this.#threads.delete(threadId);
  }
}

/** The kinds whose `url` is a page to open, or the one a `wait` looks for: the tab shows the rewritten address. */
const ADDRESSED = new Set(['open', 'navigate', 'browser', 'wait']);
