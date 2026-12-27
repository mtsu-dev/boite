import { readyAgain, RpcFailure, wasUnanswered, type Client } from '../client';
import type { Message, PreviewReference, RpcParams, Thread } from '@boite/contracts';
import { sentPrompt, SENDING_PREFIX } from '../composer-queue';

/** create subscribed before hydration; events can be newer than get's snapshot. */
export function mergeCreationSnapshot(snapshot: Thread, live: Thread): void {
  const messages = new Map(snapshot.messages.map(message => [message.id, message]));
  for (const message of live.messages) messages.set(message.id, message);
  snapshot.messages = [...messages.values()];
  const turns = new Map(snapshot.turns.map(turn => [turn.id, turn]));
  for (const turn of live.turns) turns.set(turn.id, turn);
  snapshot.turns = [...turns.values()];
  if (live.commands.length) snapshot.commands = live.commands;
}

/**
 * The first prompt goes with its conversation, so that it waits for one trip
 * and not for two. The box asks for its turn right after, under the same
 * request. Files that did not go up yet go once, with that.
 */
export function firstPrompt(local: Message | undefined, prompt: string, files: Pick<RpcParams<'turns.start'>, 'attachments' | 'attachmentIds'>, previewReferences: PreviewReference[]): Pick<RpcParams<'threads.create'>, 'first' | 'clientRequestId'> {
  if (!local || sentPrompt(local).text !== prompt || (files.attachments?.length && !files.attachmentIds?.every(Boolean))) return {};
  const clientRequestId = local.id.slice(SENDING_PREFIX.length);
  return { clientRequestId, first: { prompt, clientRequestId, ...(files.attachments?.length ? files : {}), ...(previewReferences.length ? { previewReferences } : {}) } };
}

/** A stale compatible lease falls back to ordinary creation on the same client. A lost answer is asked for again: the core knows what it made. */
export function createWithPreparation(client: Client, input: RpcParams<'threads.create'>, current: () => boolean) {
  return client.call('threads.create', input).catch(async (error: unknown) => {
    if (input.clientRequestId && wasUnanswered(error) && current() && await readyAgain(client) && current()) return client.call('threads.create', input);
    const reason = error instanceof RpcFailure ? (error.data as { reason?: string } | undefined)?.reason : undefined;
    if (!input.preparationId || !reason?.startsWith('draft-preparation-') || !current()) throw error;
    await client.call('drafts.release', { preparationId: input.preparationId }).catch(() => undefined);
    if (!current()) throw error;
    const { preparationId: _preparationId, ...ordinary } = input;
    return client.call('threads.create', ordinary);
  });
}
