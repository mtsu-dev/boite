import { attachmentError, machineMoveLocks, previewReferencesError, type Attachment, type Message, type PreviewReference } from '@boite/contracts';
import { emptyBox, returnPrompt, sentPrompt, type ComposerState } from './composer-queue';
import type { Store } from './store.svelte';
import { strings } from './strings';

/**
 * What a thread takes back. Edit and retry go through the core's rewind, fork
 * through its fork, and `edits` only on a thread at rest: a turn still running
 * is stopped first (Escape), and a prompt that waits in the queue, or is on its
 * way to the core, would run after the edit, on the rewound thread. A
 * persistent agent's thread rewinds like any other, but has no project to fork into.
 */
export function branching(store: Store, threadId: string): { forks: boolean; edits: boolean } {
  const thread = store.openThread;
  if (thread?.id !== threadId || machineMoveLocks(thread.machineMove) || (!thread.agentSessionId && thread.projectId === null)) return { forks: false, edits: false };
  const composer = store.composerStates[threadId];
  return { forks: !thread.agentSessionId, edits: !thread.archived && !store.busy && !composer?.queued.length && !composer?.sending };
}

/**
 * An edit goes on screen at once: the box empties, the edited message and what
 * follows it hide, and the replacement shows while the core rewinds the thread
 * and restores files. `local` is that replacement's row, for the send that
 * follows. A refusal brings the messages back and returns the text to the box,
 * still in edit mode, without queuing a duplicate: false.
 */
export async function rewindComposerEdit(
  store: Store, key: string, state: ComposerState, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[]
): Promise<false | { local: Message | null }> {
  const editing = state.editing;
  if (!editing) return { local: null };
  if (state.queued.length) { store.error = strings.composer.editingQueued; return false; }
  const thread = store.openThread;
  if (thread?.id !== key) return false;
  const provider = store.providerOf(thread.providerId);
  if (!provider) { store.reportError(strings.composer.editUnavailable); return false; }
  const invalid = attachmentError(attachments, provider)?.message ?? previewReferencesError(previewReferences, prompt);
  if (invalid) { store.reportError(invalid); return false; }
  const local = store.stageSend(key, prompt, attachments, previewReferences);
  emptyBox(state);
  state.editing = null;
  state.sending = true;
  try {
    // With images, the core checks the model the cut leaves reads them before it cuts anything.
    if (await store.rewind(editing, key, attachments.some(item => item.kind === 'image'))) return { local };
    if (local) store.unstageSend(local);
    returnPrompt(state, prompt, attachments, previewReferences);
    // Back in the box it is still an edit; behind text typed since, it waits in the queue as a plain prompt.
    if (state.text === prompt && state.attachments === attachments) state.editing = editing;
    return false;
  } finally {
    state.sending = false;
  }
}

/**
 * The last turn again from its own prompt: the answer leaves the screen and
 * the prompt shows as sent at once, then the core rewinds and the prompt goes
 * out. A send that fails after the rewind leaves the prompt in the box, or,
 * behind words typed meanwhile, held at the head of the queue.
 */
export async function retryTurn(store: Store, threadId: string, prompt: Message): Promise<void> {
  if (store.openThread?.id !== threadId || store.openThread.archived) return;
  const again = sentPrompt(prompt);
  const local = store.stageSend(threadId, again.text, again.attachments, again.previewReferences);
  const rewound = await store.rewind(prompt.id, threadId, again.attachments.some(item => item.kind === 'image'));
  const sent = rewound ? await store.send(rewound.prompt, threadId, rewound.attachments, rewound.previewReferences) : false;
  if (sent) return;
  if (local) store.unstageSend(local);
  if (!rewound) return;
  const state = store.composerStates[threadId];
  if (state?.text || state?.attachments.length || state?.previewReferences?.length) returnPrompt(state, rewound.prompt, rewound.attachments, rewound.previewReferences);
  else store.restoreDraft(threadId, rewound.prompt, rewound.attachments, rewound.previewReferences);
}
