/**
 * `/undo`: the open thread's last exchange taken back in one step. The core
 * rewinds to before its prompt, as an edit of that prompt does, and restores
 * the files those turns changed; the prompt comes back in the box, so Send
 * runs it again and Escape or a new text leaves it.
 */
import type { Message } from '@boite/contracts';
import { returnPrompt } from './composer-queue';
import { strings } from './strings';
import type { Store } from './store.svelte';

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
  const rewound = await store.rewind(prompt.id, thread.id);
  if (!rewound) return false;
  store.composerStates[thread.id] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
  returnPrompt(store.composerStates[thread.id]!, rewound.prompt, rewound.attachments, rewound.previewReferences);
  return true;
}
