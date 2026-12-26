import type { Attachment, PreviewReference } from './messages';
import type { Thread } from './threads';

/** What `threads.rewind` answers: the thread after the cut and the removed message, ready for the composer. */
export interface ThreadRewind {
  /** As `threads.get` would answer now: the last page of what is left. */
  thread: Thread;
  /** What the user typed, without the page context a preview reference added to it. */
  prompt: string;
  /** The images and files the removed message carried, as `turns.start` takes them. */
  attachments: Attachment[];
  /** The page elements the removed message referred to, empty when none. */
  previewReferences: PreviewReference[];
  /**
   * How the agent forgets the removed part. `native`: the driver resumes its
   * own transcript at the cut. `seeded`: the next turn starts a fresh session
   * carrying the kept history, as a change of account does.
   */
  session: 'native' | 'seeded';
  /**
   * File changes restored before the cut. Missing on older cores. `busy`:
   * another turn was working in the same folder, so the files were left as
   * they are and only the messages were rewound. `git`: present when a Git
   * operation (pull, merge, rebase, checkout, reset) moved HEAD during the
   * removed turns and changed files the rewind would otherwise restore; those
   * files are left as they are and `count` leaves them out.
   */
  files?: { status: 'restored' | 'unchanged' | 'unavailable'; count: number; reason?: string; busy?: true; git?: RewindGitFiles };
}

/** The most paths a rewind names in `RewindGitFiles.refusedPaths`. */
export const REWIND_GIT_PATHS = 20;

/**
 * Files a rewind kept because a Git operation of the removed turns changed
 * them. `kept`: only that operation changed the file, so its incoming content
 * stays. `refused`: the operation and another edit (a commit made in the turn,
 * an edit after it) both changed the file; restoring it would undo the
 * operation, so it is left as it is. So is a file written after the last turn
 * was over and before its files were saved. `refusedPaths` names the first
 * `REWIND_GIT_PATHS` of those, relative to the thread's folder.
 */
export interface RewindGitFiles { kept: number; refused: number; refusedPaths: string[] }

/**
 * What `threads.unrewind` answers: the thread with the messages a kept rewind
 * removed back in place. `files`: `restored` when the files that rewind put
 * back are as the removed turns left them again, with how many;
 * `unchanged` when that rewind restored none.
 */
export interface ThreadUnrewind {
  thread: Thread;
  files: { status: 'restored' | 'unchanged'; count: number };
}
