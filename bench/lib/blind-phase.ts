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
  /** The page asked the core for the conversation's messages. */
  opened: boolean;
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

/** Whether a frame the page sent asks for `threadId`'s messages (`threads.get`), as opening it does. */
export function frameOpens(payload: string, threadId: string): boolean {
  try {
    const message = JSON.parse(payload) as { method?: unknown; params?: { threadId?: unknown } };
    return message.method === 'threads.get' && message.params?.threadId === threadId;
  } catch {
    return false;
  }
}

/** Why a page measured blind did not reach `mode`, or null once it did: `cold` lists the conversation, `open` also asks for it. */
export function blindPhaseMissing(mode: 'cold' | 'open', seen: BlindPhase, entry: string): string | null {
  if (seen.documentStatus === null) return 'the app document never answered';
  if (seen.documentStatus >= 400) return `the app document answered ${seen.documentStatus}`;
  if (!seen.scripts.has(entry)) return `the entry script ${entry} was never fetched`;
  if (!seen.listed) return 'the core never sent the conversation list';
  if (mode === 'open' && !seen.opened) return 'the page never asked the core for the conversation (threads.get)';
  return null;
}
