/**
 * What a page measured blind showed of its phase. Chrome on Android loses the
 * page's script context after its first frames, so `ui-script-memory.ts` reads
 * the phase from DevTools events instead: the app document's status, the
 * scripts fetched and the frames on the core's socket.
 */
export interface BlindPhase {
  /** Status of the app's document, null until it answered. */
  documentStatus: number | null;
  /** Bundle paths the page and its workers fetched. */
  scripts: ReadonlySet<string>;
  /** A frame from the core named the conversation: the list the sidebar shows. */
  listed: boolean;
  /** How the core answered the page's opening of the conversation, null until it did. */
  openAnswer: 'ok' | 'error' | null;
}

/** Throws when `Page.navigate` answered with an error, whose page would be measured instead of the app. */
export function navigated(answer: Record<string, unknown>, url: string): void {
  if (typeof answer['errorText'] === 'string' && answer['errorText'] !== '') throw new Error(`${url}: ${answer['errorText']}`);
}

/** The module script the bundle's `index.html` starts, as a path under the bundle. */
export function entryScript(html: string): string {
  const src = /<script\b[^>]*\btype="module"[^>]*\bsrc="([^"]+)"/.exec(html)?.[1];
  if (!src) throw new Error('index.html starts no module script');
  return src.replace(/^\.?\//, '');
}

/** A frame's JSON, or undefined when it holds none. */
function parsed(payload: string): Record<string, unknown> | undefined {
  try {
    const value: unknown = JSON.parse(payload);
    return typeof value === 'object' && value !== null ? value as Record<string, unknown> : undefined;
  } catch {
    return undefined;
  }
}

/**
 * The RPC id of a frame the page sent to open `threadId`: `threads.get` with
 * `open`, which subscribes the page to it. The idle preload sends `threads.get`
 * without `open`, so a page that only read it in the background does not count.
 */
export function openRequest(payload: string, threadId: string): number | string | null {
  const message = parsed(payload);
  const params = message?.['params'] as { threadId?: unknown; open?: unknown } | undefined;
  const id = message?.['id'];
  if (message?.['method'] !== 'threads.get' || params?.threadId !== threadId || params.open === undefined) return null;
  return typeof id === 'number' || typeof id === 'string' ? id : null;
}

/**
 * How a frame from the core answers RPC `id`, or null when it answers another.
 * A long result leaves in slices behind an `\u001e{"id",...}` header; the core
 * slices only results, so such a header means the core answered.
 */
export function answerOf(payload: string, id: number | string): 'ok' | 'error' | null {
  if (payload.startsWith('\u001e')) return parsed(payload.slice(1, payload.indexOf('\n')))?.['id'] === id ? 'ok' : null;
  const message = parsed(payload);
  if (message?.['id'] !== id || 'method' in message) return null;
  return 'error' in message ? 'error' : 'result' in message ? 'ok' : null;
}

/** Why a page measured blind did not reach `mode`, or null once it did: `cold` lists the conversation, `open` also opened it and got its page. */
export function blindPhaseMissing(mode: 'cold' | 'open', seen: BlindPhase, entry: string): string | null {
  if (seen.documentStatus === null) return 'the app document never answered';
  if (seen.documentStatus >= 400) return `the app document answered ${seen.documentStatus}`;
  if (!seen.scripts.has(entry)) return `the entry script ${entry} was never fetched`;
  if (!seen.listed) return 'the core never sent the conversation list';
  if (mode === 'open' && seen.openAnswer === 'error') return 'the core refused to open the conversation';
  if (mode === 'open' && seen.openAnswer !== 'ok') return 'the page never opened the conversation (threads.get with open), or the core never answered';
  return null;
}
