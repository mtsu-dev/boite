import type { ThreadRewind } from '@boite/contracts';
import { fill } from '../i18n.svelte';
import { strings } from '../strings';

/** What a rewind did to the files: restored, or some left as they are on purpose. */
export type RewindNoticeText = { kind: 'restored' | 'git'; title: string; text: string };

/** The notice a rewind shows of its files, until dismissed or replaced by the next one. */
class RewindNotice {
  current = $state<RewindNoticeText | null>(null);

  show(notice: RewindNoticeText): void {
    this.current = notice;
  }

  dismiss(): void {
    this.current = null;
  }
}

export const rewindNotice = new RewindNotice();

/** How many refused files a rewind's message names before counting the rest. */
const REFUSED_SHOWN = 3;

/**
 * What a rewind that could not touch the files says: none restored. Null when
 * the files were rewound.
 */
export function rewoundFilesError(files: ThreadRewind['files']): string | null {
  if (files?.status === 'unavailable') return files.busy ? strings.composer.filesBusy : strings.composer.filesUnavailable;
  return null;
}

/**
 * What a rewind says of files that a Git operation of the removed turns and
 * another edit both changed, left as they are on purpose, the first of them
 * named. Files only Git changed stay without a word: keeping them is what a
 * rewind does. Otherwise, how many files it put back. Null when there is
 * nothing to say.
 */
export function rewoundFilesNotice(files: ThreadRewind['files']): RewindNoticeText | null {
  const git = files?.git;
  if (!git?.refused) {
    if (files?.status !== 'restored' || files.count < 1) return null;
    const text = files.count === 1 ? strings.composer.filesRestoredOne : fill(strings.composer.filesRestoredMany, { count: String(files.count) });
    return { kind: 'restored', title: strings.composer.filesRestoredTitle, text };
  }
  const shown = git.refusedPaths.slice(0, REFUSED_SHOWN);
  const more = git.refused - shown.length;
  const paths = more > 0 ? `${shown.join(', ')} ${fill(strings.composer.filesGitMore, { count: String(more) })}` : shown.join(', ');
  const text = fill(git.refused === 1 ? strings.composer.filesGitRefusedOne : strings.composer.filesGitRefusedMany, { count: String(git.refused), paths });
  return { kind: 'git', title: strings.composer.filesGitTitle, text };
}
