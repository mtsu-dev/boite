import type { MessageId, ThreadId, ThreadUnrewind } from '@boite/contracts';
import { fill, strings } from '../strings';
import type { StoreContext } from './context';
import { rewindNotice } from './rewound-files.svelte';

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
