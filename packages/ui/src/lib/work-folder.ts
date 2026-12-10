import { WORK_FOLDER_COUNT_MAX, type WorkFolderCount } from '@boite/contracts';
import { bytes, count } from './format';
import { fill, strings } from './strings';

/**
 * A work folder's counts in words, for the move window and the merge screen:
 * "1,851 files" and "470 MB"; past what one look reads, floors.
 */
export function workFolderWords(work: WorkFolderCount): { files: string; size: string } {
  const words = strings.agents.workFolder;
  if (work.more) return { files: fill(words.more, { count: count(WORK_FOLDER_COUNT_MAX) }), size: fill(words.atLeast, { size: bytes(work.bytes) }) };
  return { files: fill(work.files === 1 ? words.filesOne : words.filesMany, { count: count(work.files) }), size: bytes(work.bytes) };
}
