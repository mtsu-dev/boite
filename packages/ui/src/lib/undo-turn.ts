/**
 * `/undo`: the open thread's last exchange taken back in one step. The core
 * rewinds to before its prompt, as an edit of that prompt does, and restores
 * the files those turns changed; the prompt comes back in the box, so Send
 * runs it again and Escape or a new text leaves it. The core keeps what it
 * removed until the thread's next turn: the toast's Undo and `/redo` put the
 * same answer and files back.
 */
import { SvelteMap } from 'svelte/reactivity';
import type { Attachment, Message, MessageId, ThreadId } from '@boite/contracts';
import { returnPrompt } from './composer-queue';
import { strings } from './strings';
import type { Store } from './store.svelte';
import { undo } from './undo.svelte';

/** An undo `/redo` can take back: the message it removed, the last one it left, and what it returned to the box. */
interface Undone { messageId: MessageId; lastKept: MessageId | null; prompt: string; attachments: Attachment[] }

/** Per store, since thread ids collide across machines. */
const undoneByStore = new WeakMap<Store, SvelteMap<ThreadId, Undone>>();

function undoneOf(store: Store): SvelteMap<ThreadId, Undone> {
  let undone = undoneByStore.get(store);
  if (!undone) undoneByStore.set(store, undone = new SvelteMap());
  return undone;
}

/** The prompt `/undo` would take back: the thread's last one, while nothing runs or waits to go out. */
export function undoablePrompt(store: Store): Message | null {
  const thread = store.openThread;
  if (!thread || thread.archived || store.busy || (store.composerStates[thread.id]?.queued.length ?? 0) > 0) return null;
  // As for an edit, a thread with no agent session and no project has nothing the core can rewind.
  if (!thread.agentSessionId && thread.projectId === null) return null;
  return thread.messages.findLast(message => message.role === 'user') ?? null;
}

export async function undoLastTurn(store: Store): Promise<boolean> {
  const thread = store.openThread;
  const prompt = undoablePrompt(store);
  if (!thread || !prompt) { store.reportError(strings.composer.undoNothing, 'minor'); return false; }
  const rewound = await store.rewind(prompt.id, thread.id, false, true);
  if (!rewound) return false;
  store.composerStates[thread.id] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
  returnPrompt(store.composerStates[thread.id]!, rewound.prompt, rewound.attachments, rewound.previewReferences);
  undoneOf(store).set(thread.id, { messageId: prompt.id, lastKept: (store.openThread?.id === thread.id ? store.openThread : thread).messages.at(-1)?.id ?? null, prompt: rewound.prompt, attachments: rewound.attachments });
  undo.offer(strings.composer.undone, () => putBackTurn(store, thread.id), { label: strings.composer.putBack });
  return true;
}

/** The undo `/redo` would take back: in the open thread, while nothing runs and nothing was sent since; elsewhere the core checks. */
export function redoableUndo(store: Store, threadId: ThreadId | undefined = store.openThread?.id): Undone | null {
  const undone = threadId === undefined ? undefined : undoneOf(store).get(threadId);
  const open = store.openThread;
  if (!undone || !open || open.id !== threadId) return undone ?? null;
  if (open.archived || store.busy) return null;
  // The open page holds the newest messages: one past the cut is the next send, which ends the way back.
  return (open.messages.at(-1)?.id ?? null) === undone.lastKept ? undone : null;
}

/** Whether the box, or a queued entry, still holds what `/undo` returned to it. */
function returned(text: string, attachments: readonly Attachment[], undone: Undone): boolean {
  return text === undone.prompt && attachments.length === undone.attachments.length
    && attachments.every((attachment, at) => attachment.name === undone.attachments[at]!.name && attachment.data === undone.attachments[at]!.data);
}

/** `/redo` and the toast's Undo: the exchange `/undo` took back returns, and its message leaves the box if still there. */
export async function putBackTurn(store: Store, threadId: ThreadId | undefined = store.openThread?.id): Promise<boolean> {
  const undone = threadId === undefined ? null : redoableUndo(store, threadId);
  if (!threadId || !undone) { store.reportError(strings.composer.redoNothing, 'minor'); return false; }
  if (!await store.unrewind(undone.messageId, threadId)) return false;
  undoneOf(store).delete(threadId);
  undo.dismiss();
  const state = store.composerStates[threadId];
  if (state && returned(state.text, state.attachments, undone)) {
    state.text = '';
    state.attachments = [];
    state.previewReferences = [];
  } else if (state) {
    const queued = state.queued.findIndex(entry => returned(entry.text, entry.attachments, undone));
    if (queued >= 0) state.queued.splice(queued, 1);
  }
  return true;
}
