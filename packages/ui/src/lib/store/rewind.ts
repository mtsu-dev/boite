import type { MessageId, ThreadId, ThreadRewind, ThreadUnrewind } from '@boite/contracts';
import { fill, strings } from '../strings';
import type { StoreContext } from './context';
import { rewindNotice, rewoundFilesError, rewoundFilesNotice } from './rewound-files.svelte';

export type RewoundMessage = Omit<ThreadRewind, 'thread'>;

/**
 * `messageId` and everything after it leave the thread, on the core and on
 * screen, and what it held comes back. `images` and `keep`: see
 * `Threads.rewind`. Answers null on a refusal, which is shown.
 */
export async function rewindThread(ctx: StoreContext, messageId: MessageId, threadId: ThreadId, images: boolean, keep: boolean): Promise<RewoundMessage | null> {
  const client = ctx.client;
  const clientGeneration = ctx.clientGeneration;
  if (!client) return null;
  const threads = ctx.threads;
  threads.rewinding[threadId] = messageId;
  try {
    const { thread, ...rewound } = await client.call('threads.rewind', { threadId, messageId, ...(images ? { images } : {}), ...(keep ? { keep } : {}) });
    if (!ctx.currentClient(client, clientGeneration)) return null;
    threads.applyRewound(thread);
    const filesError = rewoundFilesError(rewound.files);
    if (filesError) ctx.store.error = filesError;
    const filesNotice = rewoundFilesNotice(rewound.files);
    if (filesNotice) rewindNotice.show(filesNotice); else rewindNotice.dismiss();
    return rewound;
  } catch (error) {
    if (ctx.currentClient(client, clientGeneration)) ctx.fail(error);
    return null;
  } finally {
    // Refused, the hidden messages come back; taken, the thread no longer holds them.
    if (threads.rewinding[threadId] === messageId) delete threads.rewinding[threadId];
  }
}

/**
 * Put back what a rewind with `keep` removed, `messageId` on, with the files
 * as those turns left them, over every copy this client holds. Answers null
 * on a refusal, which is shown.
 */
export async function unrewindThread(ctx: StoreContext, messageId: MessageId, threadId: ThreadId): Promise<ThreadUnrewind | null> {
  const client = ctx.client;
  const clientGeneration = ctx.clientGeneration;
  if (!client) return null;
  try {
    const back = await client.call('threads.unrewind', { threadId, messageId });
    if (!ctx.currentClient(client, clientGeneration)) return null;
    ctx.threads.applyRewound(back.thread);
    const count = back.files.status === 'restored' ? back.files.count : 0;
    if (count) rewindNotice.show({ kind: 'restored', title: strings.composer.filesPutBackTitle, text: count === 1 ? strings.composer.filesPutBackOne : fill(strings.composer.filesPutBackMany, { count: String(count) }) });
    else rewindNotice.dismiss();
    return back;
  } catch (error) {
    if (ctx.currentClient(client, clientGeneration)) ctx.fail(error);
    return null;
  }
}
